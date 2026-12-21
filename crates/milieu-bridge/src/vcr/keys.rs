//! Validated logical cassette keys, side-artifact kinds, and bounded read helpers.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::error::VcrError;

/// Hard size ceiling for JSON cassette files (`1 MiB`).
pub const MAX_CASSETTE_BYTES: u64 = 1_048_576;

/// Byte ceiling enforced on file reads (`metadata.len()` + `limit + 1` read probe).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteLimit(pub u64);

impl ByteLimit {
    pub(crate) fn read_bounded(self, file: &mut File, path: &Path) -> Result<Vec<u8>, VcrError> {
        let meta = file.metadata().map_err(|err| VcrError::Read {
            path: path.to_path_buf(),
            detail: err.to_string(),
        })?;
        if meta.len() > self.0 {
            return Err(VcrError::TooLarge {
                path: path.to_path_buf(),
                bytes: meta.len(),
                limit: self.0,
            });
        }

        let probe_limit = self.0.saturating_add(1);
        let mut buf = Vec::new();
        file.take(probe_limit)
            .read_to_end(&mut buf)
            .map_err(|err| VcrError::Read {
                path: path.to_path_buf(),
                detail: err.to_string(),
            })?;
        let read_len = buf.len() as u64;
        if read_len > self.0 {
            return Err(VcrError::TooLarge {
                path: path.to_path_buf(),
                bytes: read_len,
                limit: self.0,
            });
        }
        Ok(buf)
    }
}

/// Validated logical cassette identifier (`[A-Za-z0-9_-]+`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CassetteKey(String);

impl CassetteKey {
    /// Parses a non-empty ASCII `[A-Za-z0-9_-]+` cassette key.
    pub fn parse(raw: &str) -> Result<Self, VcrError> {
        if raw.is_empty()
            || !raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(VcrError::InvalidKey(raw.to_owned()));
        }
        Ok(Self(raw.to_owned()))
    }

    /// Returns the validated key string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Validated side-artifact kind identifier (`[A-Za-z0-9-]+`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactKind(String);

impl ArtifactKind {
    /// Parses a non-empty ASCII `[A-Za-z0-9-]+` artifact kind.
    pub fn parse(raw: &str) -> Result<Self, VcrError> {
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(VcrError::InvalidArtifactKind(raw.to_owned()));
        }
        Ok(Self(raw.to_owned()))
    }

    /// Returns the validated artifact kind string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
