//! Socket path validation and `0600` Tau UDS listener binding.

use std::fs::{self, DirBuilder, Permissions};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;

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

/// Binds a local `0600` Unix domain socket listener for Tau JSON-lines clients.
pub fn bind_tau_listener(path: &Path) -> Result<UnixListener, BridgeError> {
    validate_sun_path(path)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_dir_0700(parent)?;
    }

    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_socket() {
                fs::remove_file(path).map_err(|err| {
                    BridgeError::Io(format!(
                        "failed to unlink stale socket `{}`: {err}",
                        path.display()
                    ))
                })?;
            } else {
                return Err(BridgeError::Io(format!(
                    "refusing to overwrite non-socket path `{}`",
                    path.display()
                )));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(BridgeError::Io(format!(
                "failed to stat `{}`: {err}",
                path.display()
            )));
        }
    }

    let listener = UnixListener::bind(path)
        .map_err(|err| BridgeError::Io(format!("failed to bind `{}`: {err}", path.display())))?;
    fs::set_permissions(path, Permissions::from_mode(0o600)).map_err(|err| {
        BridgeError::Io(format!(
            "failed to chmod 0600 on `{}`: {err}",
            path.display()
        ))
    })?;
    Ok(listener)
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
