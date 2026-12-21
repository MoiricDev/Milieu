//! Socket path validation and `0700` directory hardening helpers.

use std::fs::{self, DirBuilder, Permissions};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;
use nix::unistd::Uid;

use crate::error::{BridgeError, MAX_SUN_PATH_BYTES};

/// Resolves `$XDG_RUNTIME_DIR/hexcore/daemon.sock` without falling back to `/tmp`.
pub fn default_daemon_socket_path() -> Result<PathBuf, BridgeError> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or(BridgeError::MissingRuntimeDir)?;
    if runtime_dir.as_bytes().is_empty() {
        return Err(BridgeError::MissingRuntimeDir);
    }
    if let Some(text) = runtime_dir.to_str()
        && text.trim().is_empty()
    {
        return Err(BridgeError::MissingRuntimeDir);
    }
    let path = PathBuf::from(runtime_dir).join("hexcore/daemon.sock");
    validate_sun_path(&path)?;
    Ok(path)
}

/// Validates that `path` fits inside `sockaddr_un::sun_path` (`< 108` bytes).
pub fn validate_sun_path(path: &Path) -> Result<(), BridgeError> {
    let len = path.as_os_str().as_bytes().len();
    if len == 0 {
        return Err(BridgeError::Io(String::from(
            "Unix socket path must not be empty",
        )));
    }
    if len >= MAX_SUN_PATH_BYTES {
        return Err(BridgeError::SocketPathTooLong {
            path: path.to_path_buf(),
            len,
        });
    }
    Ok(())
}

pub(crate) fn ensure_dir_0700(dir: &Path) -> Result<(), BridgeError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(BridgeError::Io(format!(
                    "unsafe directory `{}`",
                    dir.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| {
                    BridgeError::Io(format!("failed to create `{}`: {e}", dir.display()))
                })?;
        }
        Err(err) => {
            return Err(BridgeError::Io(format!(
                "failed to stat `{}`: {err}",
                dir.display()
            )));
        }
    }
    let meta = fs::symlink_metadata(dir)
        .map_err(|err| BridgeError::Io(format!("failed to stat `{}`: {err}", dir.display())))?;
    let euid = Uid::effective().as_raw();
    if meta.uid() != euid {
        return Err(BridgeError::Io(format!(
            "directory `{}` is not owned by effective uid {euid}",
            dir.display()
        )));
    }
    fs::set_permissions(dir, Permissions::from_mode(0o700)).map_err(|err| {
        BridgeError::Io(format!("failed to chmod 0700 `{}`: {err}", dir.display()))
    })?;
    let fd = open(
        dir,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| BridgeError::Io(format!("unsafe dir `{}`: {errno}", dir.display())))?;
    drop(fd);
    Ok(())
}
