//! Atomic `$XDG_STATE_HOME/milieu/` persistence for non-authoritative cursor & draft state.

use std::fs::{self, File, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nix::errno::Errno;
use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;
use serde::{Deserialize, Serialize};

use crate::error::BridgeError;
use crate::path::ensure_dir_0700;

const MAX_STATE_FILE_BYTES: u64 = 1_048_576;
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Non-authoritative client resume cursor stored under `$XDG_STATE_HOME/milieu/cursor.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorState {
    pub work_item_id: u128,
    pub stream_epoch: String,
    pub after_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DraftFile {
    work_item_id: u128,
    text: String,
}

/// Atomic `$XDG_STATE_HOME/milieu/` persistence for non-authoritative cursor & draft state.
#[derive(Debug, Clone)]
pub struct XdgStateStore {
    dir: PathBuf,
}

impl XdgStateStore {
    /// Opens `$XDG_STATE_HOME/milieu` (or `$HOME/.local/state/milieu`).
    pub fn open_default() -> Result<Self, BridgeError> {
        let dir = if let Some(xdg) = std::env::var_os("XDG_STATE_HOME")
            && !xdg.as_bytes().is_empty()
        {
            PathBuf::from(xdg).join("milieu")
        } else if let Some(home) = std::env::var_os("HOME")
            && !home.as_bytes().is_empty()
        {
            PathBuf::from(home).join(".local/state/milieu")
        } else {
            return Err(BridgeError::Io(String::from(
                "neither XDG_STATE_HOME nor HOME is set for milieu state directory",
            )));
        };
        Self::open_dir(dir)
    }

    /// Opens or creates an explicit state directory with `0o700` permissions.
    pub fn open_dir(dir: PathBuf) -> Result<Self, BridgeError> {
        ensure_dir_0700(&dir)?;
        Ok(Self { dir })
    }

    /// Atomically persists the resume cursor (`0o600` temp + `sync_all` + `rename` + dir `fsync`).
    pub fn save_cursor(&self, cursor: &CursorState) -> Result<(), BridgeError> {
        let payload = serde_json::to_vec_pretty(cursor)
            .map_err(|err| BridgeError::Io(format!("failed to serialize cursor state: {err}")))?;
        atomic_write_0600(&self.dir, &self.dir.join("cursor.json"), &payload)
    }

    /// Loads the persisted resume cursor if present.
    pub fn load_cursor(&self) -> Result<Option<CursorState>, BridgeError> {
        let path = self.dir.join("cursor.json");
        let Some(bytes) = read_bounded_regular(&path, MAX_STATE_FILE_BYTES)? else {
            return Ok(None);
        };
        let cursor = serde_json::from_slice::<CursorState>(&bytes).map_err(|err| {
            BridgeError::Io(format!(
                "invalid cursor JSON in `{}`: {err}",
                path.display()
            ))
        })?;
        Ok(Some(cursor))
    }

    /// Atomically persists an unsent composer draft for `work_item_id`.
    pub fn save_draft(&self, work_item_id: u128, text: &str) -> Result<(), BridgeError> {
        let draft = DraftFile {
            work_item_id,
            text: text.to_owned(),
        };
        let payload = serde_json::to_vec_pretty(&draft)
            .map_err(|err| BridgeError::Io(format!("failed to serialize draft state: {err}")))?;
        let target = self.dir.join(format!("draft_{work_item_id}.json"));
        atomic_write_0600(&self.dir, &target, &payload)
    }

    /// Loads a persisted unsent composer draft for `work_item_id`.
    pub fn load_draft(&self, work_item_id: u128) -> Result<Option<String>, BridgeError> {
        let path = self.dir.join(format!("draft_{work_item_id}.json"));
        let Some(bytes) = read_bounded_regular(&path, MAX_STATE_FILE_BYTES)? else {
            return Ok(None);
        };
        let draft = serde_json::from_slice::<DraftFile>(&bytes).map_err(|err| {
            BridgeError::Io(format!("invalid draft JSON in `{}`: {err}", path.display()))
        })?;
        Ok(Some(draft.text))
    }
}

fn atomic_write_0600(dir: &Path, target: &Path, bytes: &[u8]) -> Result<(), BridgeError> {
    ensure_dir_0700(dir)?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| BridgeError::Io(format!("invalid target path `{}`", target.display())))?;
    let tmp_path = dir.join(format!(".{file_name}.tmp.{pid}.{seq}"));

    let mode = Mode::from_bits_truncate(0o600);
    let fd = open(
        &tmp_path,
        OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_WRONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        mode,
    )
    .map_err(|errno| {
        BridgeError::Io(format!(
            "failed to create `{}`: {errno}",
            tmp_path.display()
        ))
    })?;

    let mut file = File::from(fd);
    let write_res = (|| -> Result<(), BridgeError> {
        file.set_permissions(Permissions::from_mode(0o600))
            .map_err(|e| BridgeError::Io(format!("chmod `{}`: {e}", tmp_path.display())))?;
        file.write_all(bytes)
            .map_err(|e| BridgeError::Io(format!("write `{}`: {e}", tmp_path.display())))?;
        file.sync_all()
            .map_err(|e| BridgeError::Io(format!("sync `{}`: {e}", tmp_path.display())))?;
        Ok(())
    })();

    drop(file);
    if let Err(err) = write_res {
        cleanup_tmp(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target) {
        cleanup_tmp(&tmp_path);
        return Err(BridgeError::Io(format!(
            "rename `{}` -> `{}` failed: {err}",
            tmp_path.display(),
            target.display()
        )));
    }

    let dir_fd = open(
        dir,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| BridgeError::Io(format!("open dir `{}`: {errno}", dir.display())))?;
    let dir_file = File::from(dir_fd);
    dir_file
        .sync_all()
        .map_err(|e| BridgeError::Io(format!("fsync dir `{}`: {e}", dir.display())))
}

fn read_bounded_regular(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, BridgeError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(BridgeError::Io(format!(
                    "unsafe state file `{}`",
                    path.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(BridgeError::Io(format!("stat `{}`: {err}", path.display())));
        }
    }

    let fd = match open(
        path,
        OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(Errno::ENOENT) => return Ok(None),
        Err(errno) => {
            return Err(BridgeError::Io(format!(
                "open `{}`: {errno}",
                path.display()
            )));
        }
    };
    let file = File::from(fd);
    let meta = file
        .metadata()
        .map_err(|e| BridgeError::Io(format!("metadata `{}`: {e}", path.display())))?;
    if !meta.file_type().is_file() {
        return Err(BridgeError::Io(format!(
            "non-regular state file `{}`",
            path.display()
        )));
    }
    if meta.len() > limit {
        return Err(BridgeError::Io(format!(
            "state file `{}` ({} bytes) exceeds limit {limit}",
            path.display(),
            meta.len()
        )));
    }
    let mut buf = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| BridgeError::Io(format!("read `{}`: {e}", path.display())))?;
    if buf.len() as u64 > limit {
        return Err(BridgeError::Io(format!(
            "state file `{}` exceeds limit {limit}",
            path.display()
        )));
    }
    Ok(Some(buf))
}

fn cleanup_tmp(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(_err) => {}
    }
}
