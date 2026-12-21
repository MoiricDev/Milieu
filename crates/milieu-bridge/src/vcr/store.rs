//! Deterministic, symlink-safe, bounded cassette & side-artifact store (`VcrStore`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::error::VcrError;
use super::fs_guard::{
    ensure_safe_store_dir, lock_bundle_exclusive, open_regular_readonly, sync_dir,
    unlink_if_present, verify_dir_no_symlink, write_staged_file,
};
use super::keys::{ArtifactKind, ByteLimit, CassetteKey, MAX_CASSETTE_BYTES};

/// Symlink-safe, bounded-I/O fixture cassette store.
#[derive(Debug, Clone)]
pub struct VcrStore {
    dir: PathBuf,
}

impl VcrStore {
    /// Opens or creates a VCR fixture directory (`0o700`, symlink-free).
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, VcrError> {
        let verified = ensure_safe_store_dir(dir.as_ref())?;
        Ok(Self { dir: verified })
    }

    /// Reads and deserializes `<dir>/<key>.json`. Returns `Ok(None)` strictly on `NotFound`.
    pub fn get<T: DeserializeOwned>(&self, key: &CassetteKey) -> Result<Option<T>, VcrError> {
        verify_dir_no_symlink(&self.dir)?;
        let path = self.cassette_path(key);
        let Some(mut file) = open_regular_readonly(&path)? else {
            return Ok(None);
        };
        let bytes = ByteLimit(MAX_CASSETTE_BYTES).read_bounded(&mut file, &path)?;
        serde_json::from_slice::<T>(&bytes)
            .map(Some)
            .map_err(|err| VcrError::Codec(format!("invalid JSON in `{}`: {err}", path.display())))
    }

    /// Atomically records `<dir>/<key>.json` under an exclusive per-key lock without overwriting.
    pub fn put<T: Serialize>(&self, key: &CassetteKey, value: &T) -> Result<(), VcrError> {
        self.put_inner(key, None, value)
    }

    /// Atomically records `<dir>/<key>.json` and `<dir>/<key>.<kind>` without overwriting.
    pub fn put_with_side<T: Serialize>(
        &self,
        key: &CassetteKey,
        kind: &ArtifactKind,
        value: &T,
        side: &[u8],
        max_side_bytes: u64,
    ) -> Result<(), VcrError> {
        let side_target = self.side_path(key, kind);
        let side_len = side.len() as u64;
        if side_len > max_side_bytes {
            return Err(VcrError::TooLarge {
                path: side_target,
                bytes: side_len,
                limit: max_side_bytes,
            });
        }
        self.put_inner(key, Some((kind, side)), value)
    }

    /// Reads `<dir>/<key>.<kind>` bounded by `max_side_bytes`. Returns `Ok(None)` on `NotFound`.
    pub fn read_side(
        &self,
        key: &CassetteKey,
        kind: &ArtifactKind,
        max_side_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VcrError> {
        verify_dir_no_symlink(&self.dir)?;
        let path = self.side_path(key, kind);
        let Some(mut file) = open_regular_readonly(&path)? else {
            return Ok(None);
        };
        let bytes = ByteLimit(max_side_bytes).read_bounded(&mut file, &path)?;
        Ok(Some(bytes))
    }

    fn put_inner<T: Serialize>(
        &self,
        key: &CassetteKey,
        side: Option<(&ArtifactKind, &[u8])>,
        value: &T,
    ) -> Result<(), VcrError> {
        verify_dir_no_symlink(&self.dir)?;
        let cassette_target = self.cassette_path(key);
        let json_bytes = serde_json::to_vec_pretty(value)
            .map_err(|err| VcrError::Codec(format!("failed to serialize cassette: {err}")))?;
        let json_len = json_bytes.len() as u64;
        if json_len > MAX_CASSETTE_BYTES {
            return Err(VcrError::TooLarge {
                path: cassette_target,
                bytes: json_len,
                limit: MAX_CASSETTE_BYTES,
            });
        }

        let lock_path = self.lock_path(key);
        let flock = lock_bundle_exclusive(&lock_path)?;

        match fs::symlink_metadata(&cassette_target) {
            Ok(meta) => {
                drop(flock);
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    return Err(VcrError::UnsafePath(cassette_target));
                }
                return Err(VcrError::AlreadyExists(cassette_target));
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                drop(flock);
                return Err(VcrError::Read {
                    path: cassette_target,
                    detail: err.to_string(),
                });
            }
        }

        let pid = std::process::id();
        let cassette_stage = self.dir.join(format!(".{}.json.stage.{pid}", key.as_str()));

        let publish_res = if let Some((kind, side_bytes)) = side {
            let side_target = self.side_path(key, kind);
            let side_stage =
                self.dir
                    .join(format!(".{}.{}.stage.{pid}", key.as_str(), kind.as_str()));
            publish_with_side(
                &cassette_stage,
                &cassette_target,
                &json_bytes,
                &side_stage,
                &side_target,
                side_bytes,
            )
        } else {
            publish_cassette_only(&cassette_stage, &cassette_target, &json_bytes)
        };

        if publish_res.is_ok() {
            sync_dir(&self.dir)?;
        }
        drop(flock);
        publish_res
    }

    fn cassette_path(&self, key: &CassetteKey) -> PathBuf {
        self.dir.join(format!("{}.json", key.as_str()))
    }

    fn side_path(&self, key: &CassetteKey, kind: &ArtifactKind) -> PathBuf {
        self.dir.join(format!("{}.{}", key.as_str(), kind.as_str()))
    }

    fn lock_path(&self, key: &CassetteKey) -> PathBuf {
        self.dir.join(format!("{}.bundle.lock", key.as_str()))
    }
}

fn publish_cassette_only(
    cassette_stage: &Path,
    cassette_target: &Path,
    json_bytes: &[u8],
) -> Result<(), VcrError> {
    if let Err(err) = write_staged_file(cassette_stage, json_bytes) {
        unlink_if_present(cassette_stage);
        return Err(err);
    }
    let link_res = fs::hard_link(cassette_stage, cassette_target);
    unlink_if_present(cassette_stage);
    link_res.map_err(|err| map_publish_err(cassette_target, err))
}

fn publish_with_side(
    cassette_stage: &Path,
    cassette_target: &Path,
    json_bytes: &[u8],
    side_stage: &Path,
    side_target: &Path,
    side_bytes: &[u8],
) -> Result<(), VcrError> {
    if let Ok(meta) = fs::symlink_metadata(side_target)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(VcrError::UnsafePath(side_target.to_path_buf()));
    }

    if let Err(err) = write_staged_file(side_stage, side_bytes) {
        unlink_if_present(side_stage);
        return Err(err);
    }
    if let Err(err) = write_staged_file(cassette_stage, json_bytes) {
        unlink_if_present(cassette_stage);
        unlink_if_present(side_stage);
        return Err(err);
    }

    let side_linked_by_us = match fs::hard_link(side_stage, side_target) {
        Ok(()) => {
            unlink_if_present(side_stage);
            true
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            unlink_if_present(side_stage);
            false
        }
        Err(err) => {
            unlink_if_present(side_stage);
            unlink_if_present(cassette_stage);
            return Err(map_publish_err(side_target, err));
        }
    };

    let cassette_res = fs::hard_link(cassette_stage, cassette_target);
    unlink_if_present(cassette_stage);
    if let Err(err) = cassette_res {
        if side_linked_by_us {
            unlink_if_present(side_target);
        }
        return Err(map_publish_err(cassette_target, err));
    }
    Ok(())
}

fn map_publish_err(target: &Path, err: std::io::Error) -> VcrError {
    if err.kind() == ErrorKind::AlreadyExists {
        VcrError::AlreadyExists(target.to_path_buf())
    } else {
        VcrError::Write {
            path: target.to_path_buf(),
            detail: err.to_string(),
        }
    }
}
