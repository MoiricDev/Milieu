//! Unix-safe symlink confinement, `O_NOFOLLOW | O_NONBLOCK`, exclusive `flock`, and atomic publish helpers.

use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use nix::errno::Errno;
use nix::fcntl::{Flock, FlockArg, OFlag, open};
use nix::sys::stat::Mode;
use nix::unistd::Uid;

use super::error::VcrError;

/// Creates and verifies the store root directory (`0o700`, no symlinks).
pub(crate) fn ensure_safe_store_dir(dir: &Path) -> Result<PathBuf, VcrError> {
    if dir.as_os_str().is_empty() {
        return Err(VcrError::MissingDir);
    }
    for comp in dir.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(VcrError::UnsafePath(dir.to_path_buf()));
        }
    }

    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(VcrError::UnsafePath(dir.to_path_buf()));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| VcrError::Write {
                    path: dir.to_path_buf(),
                    detail: e.to_string(),
                })?;
            fs::set_permissions(dir, Permissions::from_mode(0o700)).map_err(|e| {
                VcrError::Write {
                    path: dir.to_path_buf(),
                    detail: e.to_string(),
                }
            })?;
        }
        Err(err) => {
            return Err(VcrError::Read {
                path: dir.to_path_buf(),
                detail: err.to_string(),
            });
        }
    }

    verify_dir_no_symlink(dir)?;
    Ok(dir.to_path_buf())
}

pub(crate) fn verify_dir_no_symlink(dir: &Path) -> Result<(), VcrError> {
    let meta = fs::symlink_metadata(dir).map_err(|err| {
        if err.kind() == ErrorKind::NotFound {
            VcrError::UnsafePath(dir.to_path_buf())
        } else {
            VcrError::Read {
                path: dir.to_path_buf(),
                detail: err.to_string(),
            }
        }
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(VcrError::UnsafePath(dir.to_path_buf()));
    }
    if meta.uid() != Uid::effective().as_raw() {
        return Err(VcrError::UnsafePath(dir.to_path_buf()));
    }
    let fd = open(
        dir,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| map_open_errno(dir, errno, false))?;
    drop(fd);
    Ok(())
}

/// Opens an existing regular file safely (`O_NOFOLLOW | O_NONBLOCK`, `is_file()` verified).
/// Returns `Ok(None)` strictly on `NotFound` / `ENOENT`.
pub(crate) fn open_regular_readonly(path: &Path) -> Result<Option<File>, VcrError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(VcrError::UnsafePath(path.to_path_buf()));
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(VcrError::Read {
                path: path.to_path_buf(),
                detail: err.to_string(),
            });
        }
    }

    let fd = match open(
        path,
        OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(Errno::ENOENT) => return Ok(None),
        Err(errno) => return Err(map_open_errno(path, errno, false)),
    };

    let file = File::from(fd);
    let meta = file.metadata().map_err(|err| VcrError::Read {
        path: path.to_path_buf(),
        detail: err.to_string(),
    })?;
    if !meta.file_type().is_file() {
        return Err(VcrError::UnsafePath(path.to_path_buf()));
    }
    Ok(Some(file))
}

/// Acquires an exclusive advisory `flock` on `<dir>/<key>.bundle.lock` (`0o600`, `O_NOFOLLOW`).
pub(crate) fn lock_bundle_exclusive(lock_path: &Path) -> Result<Flock<File>, VcrError> {
    if let Ok(meta) = fs::symlink_metadata(lock_path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(VcrError::UnsafePath(lock_path.to_path_buf()));
    }
    let mode = Mode::from_bits_truncate(0o600);
    let fd = open(
        lock_path,
        OFlag::O_CREAT | OFlag::O_RDWR | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        mode,
    )
    .map_err(|errno| map_open_errno(lock_path, errno, true))?;
    let file = File::from(fd);
    let meta = file.metadata().map_err(|err| VcrError::Write {
        path: lock_path.to_path_buf(),
        detail: err.to_string(),
    })?;
    if !meta.file_type().is_file() {
        return Err(VcrError::UnsafePath(lock_path.to_path_buf()));
    }
    file.set_permissions(Permissions::from_mode(0o600))
        .map_err(|err| VcrError::Write {
            path: lock_path.to_path_buf(),
            detail: err.to_string(),
        })?;
    Flock::lock(file, FlockArg::LockExclusive).map_err(|(_file, errno)| VcrError::Write {
        path: lock_path.to_path_buf(),
        detail: errno.to_string(),
    })
}

/// Writes `bytes` to a brand-new `O_EXCL` staging file (`0o600`) and calls `sync_all()`.
pub(crate) fn write_staged_file(stage_path: &Path, bytes: &[u8]) -> Result<(), VcrError> {
    let mode = Mode::from_bits_truncate(0o600);
    let fd = open(
        stage_path,
        OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_WRONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        mode,
    )
    .map_err(|errno| map_open_errno(stage_path, errno, true))?;
    let mut file = File::from(fd);
    file.set_permissions(Permissions::from_mode(0o600))
        .map_err(|err| VcrError::Write {
            path: stage_path.to_path_buf(),
            detail: err.to_string(),
        })?;
    file.write_all(bytes).map_err(|err| VcrError::Write {
        path: stage_path.to_path_buf(),
        detail: err.to_string(),
    })?;
    file.sync_all().map_err(|err| VcrError::Write {
        path: stage_path.to_path_buf(),
        detail: err.to_string(),
    })?;
    Ok(())
}

pub(crate) fn sync_dir(dir: &Path) -> Result<(), VcrError> {
    let fd = open(
        dir,
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| map_open_errno(dir, errno, true))?;
    let dir_file = File::from(fd);
    dir_file.sync_all().map_err(|err| VcrError::Write {
        path: dir.to_path_buf(),
        detail: err.to_string(),
    })
}

pub(crate) fn unlink_if_present(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(_err) => {}
    }
}

fn map_open_errno(path: &Path, errno: Errno, for_write: bool) -> VcrError {
    if matches!(
        errno,
        Errno::ELOOP | Errno::ENOTDIR | Errno::EISDIR | Errno::ENXIO
    ) {
        return VcrError::UnsafePath(path.to_path_buf());
    }
    if for_write {
        VcrError::Write {
            path: path.to_path_buf(),
            detail: errno.to_string(),
        }
    } else {
        VcrError::Read {
            path: path.to_path_buf(),
            detail: errno.to_string(),
        }
    }
}
