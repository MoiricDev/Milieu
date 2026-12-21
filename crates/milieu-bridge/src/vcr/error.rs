//! VCR error variants and secret-redacted mismatch helper.

use core::fmt;
use std::path::PathBuf;

use hexcore_protocol::sha256_hex;

use super::keys::CassetteKey;

/// Errors returned by `milieu_bridge::vcr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VcrError {
    InvalidEnv,
    InvalidMode(String),
    MissingDir,
    InvalidKey(String),
    InvalidArtifactKind(String),
    UnsafePath(PathBuf),
    TooLarge {
        path: PathBuf,
        bytes: u64,
        limit: u64,
    },
    AlreadyExists(PathBuf),
    RequestMismatch {
        key: String,
        summary: String,
    },
    Read {
        path: PathBuf,
        detail: String,
    },
    Write {
        path: PathBuf,
        detail: String,
    },
    Codec(String),
}

impl fmt::Display for VcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEnv => f.write_str("VCR environment variable contains non-Unicode data"),
            Self::InvalidMode(mode) => write!(f, "invalid MILIEU_VCR mode `{mode}`"),
            Self::MissingDir => f.write_str(
                "MILIEU_VCR_DIR must be set to a non-empty directory when VCR is enabled",
            ),
            Self::InvalidKey(key) => write!(f, "invalid VCR cassette key `{key}`"),
            Self::InvalidArtifactKind(kind) => {
                write!(f, "invalid VCR side-artifact kind `{kind}`")
            }
            Self::UnsafePath(path) => {
                write!(
                    f,
                    "unsafe VCR path (symlink or non-regular file): {}",
                    path.display()
                )
            }
            Self::TooLarge { path, bytes, limit } => write!(
                f,
                "VCR payload `{}` ({bytes} bytes) exceeds limit {limit} bytes",
                path.display()
            ),
            Self::AlreadyExists(path) => {
                write!(f, "VCR cassette already exists: {}", path.display())
            }
            Self::RequestMismatch { key, summary } => {
                write!(f, "VCR request mismatch for `{key}`: {summary}")
            }
            Self::Read { path, detail } => {
                write!(f, "VCR read failed for `{}`: {detail}", path.display())
            }
            Self::Write { path, detail } => {
                write!(f, "VCR write failed for `{}`: {detail}", path.display())
            }
            Self::Codec(detail) => write!(f, "VCR codec error: {detail}"),
        }
    }
}

impl std::error::Error for VcrError {}

/// Builds a secret-redacted [`VcrError::RequestMismatch`] without leaking raw payload bytes.
#[must_use]
pub fn request_mismatch(key: &CassetteKey, expected: &[u8], actual: &[u8]) -> VcrError {
    let expected_hash = sha256_hex(expected);
    let actual_hash = sha256_hex(actual);
    let exp_prefix = expected_hash.get(..12).unwrap_or(&expected_hash);
    let act_prefix = actual_hash.get(..12).unwrap_or(&actual_hash);
    VcrError::RequestMismatch {
        key: key.as_str().to_owned(),
        summary: format!(
            "<redacted payload> (expected {} bytes [sha256:{exp_prefix}], got {} bytes [sha256:{act_prefix}])",
            expected.len(),
            actual.len()
        ),
    }
}
