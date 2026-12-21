//! Safe filesystem confinement (`0o700` dirs, `0o600` atomic writes, `flock`, `SO_PEERCRED`).

use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use nix::errno::Errno;
use nix::fcntl::{Flock, FlockArg, OFlag, open};
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::sys::stat::Mode;
use nix::unistd::Uid;

use crate::{GatewayError, validate_sun_path};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn ensure_dir_0700(dir: &Path) -> Result<(), GatewayError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(GatewayError::Io(format!(
                    "unsafe non-directory path `{}`",
                    dir.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| GatewayError::Io(format!("create `{}`: {e}", dir.display())))?;
        }
        Err(err) => {
            return Err(GatewayError::Io(format!("stat `{}`: {err}", dir.display())));
        }
    }

    let meta = fs::symlink_metadata(dir)
        .map_err(|e| GatewayError::Io(format!("stat `{}`: {e}", dir.display())))?;
    let euid = Uid::effective().as_raw();
    if meta.uid() != euid {
        return Err(GatewayError::Io(format!(
            "directory `{}` is not owned by effective uid {euid}",
            dir.display()
        )));
    }
    fs::set_permissions(dir, Permissions::from_mode(0o700))
        .map_err(|e| GatewayError::Io(format!("chmod 0700 `{}`: {e}", dir.display())))?;
    let fd = open(
        dir,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| GatewayError::Io(format!("open dir `{}`: {errno}", dir.display())))?;
    drop(fd);
    Ok(())
}

pub(crate) fn atomic_write_0600(
    dir: &Path,
    target: &Path,
    bytes: &[u8],
) -> Result<(), GatewayError> {
    ensure_dir_0700(dir)?;
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| GatewayError::Io(format!("invalid target path `{}`", target.display())))?;
    let tmp_path = dir.join(format!(".{file_name}.tmp.{pid}.{seq}"));

    let mode = Mode::from_bits_truncate(0o600);
    let fd = open(
        &tmp_path,
        OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_WRONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        mode,
    )
    .map_err(|errno| GatewayError::Io(format!("create `{}`: {errno}", tmp_path.display())))?;

    let mut file = File::from(fd);
    let write_res = (|| -> Result<(), GatewayError> {
        file.set_permissions(Permissions::from_mode(0o600))
            .map_err(|e| GatewayError::Io(format!("chmod `{}`: {e}", tmp_path.display())))?;
        file.write_all(bytes)
            .map_err(|e| GatewayError::Io(format!("write `{}`: {e}", tmp_path.display())))?;
        file.sync_all()
            .map_err(|e| GatewayError::Io(format!("sync `{}`: {e}", tmp_path.display())))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write_res {
        cleanup_tmp(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target) {
        cleanup_tmp(&tmp_path);
        return Err(GatewayError::Io(format!(
            "rename `{}` -> `{}`: {err}",
            tmp_path.display(),
            target.display()
        )));
    }
    let dir_fd = open(
        dir,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| GatewayError::Io(format!("open dir `{}`: {errno}", dir.display())))?;
    let dir_file = File::from(dir_fd);
    dir_file
        .sync_all()
        .map_err(|e| GatewayError::Io(format!("fsync dir `{}`: {e}", dir.display())))
}

pub(crate) fn read_bounded_regular(
    path: &Path,
    limit: u64,
) -> Result<Option<Vec<u8>>, GatewayError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(GatewayError::Io(format!(
                    "unsafe state file `{}`",
                    path.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(GatewayError::Io(format!(
                "stat `{}`: {err}",
                path.display()
            )));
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
            return Err(GatewayError::Io(format!(
                "open `{}`: {errno}",
                path.display()
            )));
        }
    };
    let file = File::from(fd);
    let meta = file
        .metadata()
        .map_err(|e| GatewayError::Io(format!("metadata `{}`: {e}", path.display())))?;
    if !meta.file_type().is_file() {
        return Err(GatewayError::Io(format!(
            "non-regular state file `{}`",
            path.display()
        )));
    }
    if meta.len() > limit {
        return Err(GatewayError::Io(format!(
            "state file `{}` ({} bytes) exceeds limit {limit}",
            path.display(),
            meta.len()
        )));
    }
    let mut buf = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| GatewayError::Io(format!("read `{}`: {e}", path.display())))?;
    if buf.len() as u64 > limit {
        return Err(GatewayError::Io(format!(
            "state file `{}` exceeds limit {limit}",
            path.display()
        )));
    }
    Ok(Some(buf))
}

pub(crate) fn prepare_private_uds_listener(
    sock_path: &Path,
) -> Result<(UnixListener, Flock<File>), GatewayError> {
    validate_sun_path(sock_path)?;
    let parent = sock_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            GatewayError::InvalidConfig(format!(
                "control socket `{}` must have a parent directory",
                sock_path.display()
            ))
        })?;
    ensure_dir_0700(parent)?;

    let lock_path = parent.join("gateway.lock");
    if let Ok(meta) = fs::symlink_metadata(&lock_path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(GatewayError::Control(format!(
            "unsafe lock file `{}`",
            lock_path.display()
        )));
    }
    let lock_fd = open(
        &lock_path,
        OFlag::O_CREAT | OFlag::O_RDWR | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::from_bits_truncate(0o600),
    )
    .map_err(|errno| GatewayError::Control(format!("open `{}`: {errno}", lock_path.display())))?;
    let lock_file = File::from(lock_fd);
    lock_file
        .set_permissions(Permissions::from_mode(0o600))
        .map_err(|e| GatewayError::Control(format!("chmod `{}`: {e}", lock_path.display())))?;
    let lock_guard =
        Flock::lock(lock_file, FlockArg::LockExclusiveNonblock).map_err(|(_f, errno)| {
            GatewayError::Control(format!(
                "gateway already running (flock `{}`: {errno})",
                lock_path.display()
            ))
        })?;

    match fs::symlink_metadata(sock_path) {
        Ok(meta) => {
            if meta.file_type().is_socket() {
                fs::remove_file(sock_path).map_err(|e| {
                    GatewayError::Control(format!(
                        "unlink stale socket `{}`: {e}",
                        sock_path.display()
                    ))
                })?;
            } else {
                return Err(GatewayError::Control(format!(
                    "refusing to overwrite non-socket `{}`",
                    sock_path.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(GatewayError::Control(format!(
                "stat `{}`: {err}",
                sock_path.display()
            )));
        }
    }

    let listener = UnixListener::bind(sock_path)
        .map_err(|e| GatewayError::Control(format!("bind `{}`: {e}", sock_path.display())))?;
    fs::set_permissions(sock_path, Permissions::from_mode(0o600))
        .map_err(|e| GatewayError::Control(format!("chmod 0600 `{}`: {e}", sock_path.display())))?;
    listener.set_nonblocking(true).map_err(|e| {
        GatewayError::Control(format!("nonblocking `{}`: {e}", sock_path.display()))
    })?;
    Ok((listener, lock_guard))
}

pub(crate) fn verify_same_euid(stream: &UnixStream) -> Result<(), GatewayError> {
    let creds = getsockopt(stream, PeerCredentials)
        .map_err(|errno| GatewayError::Control(format!("SO_PEERCRED failed: {errno}")))?;
    let euid = Uid::effective().as_raw();
    if creds.uid() != euid {
        return Err(GatewayError::Control(format!(
            "peer uid {} does not match effective uid {euid}",
            creds.uid()
        )));
    }
    Ok(())
}

fn cleanup_tmp(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(_err) => {}
    }
}
