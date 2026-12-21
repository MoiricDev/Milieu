//! Error types for `milieu-bridge`.

use core::fmt;
use std::path::PathBuf;

/// Maximum `sockaddr_un::sun_path` buffer size in bytes on Linux.
pub const MAX_SUN_PATH_BYTES: usize = 108;

/// Errors returned by UDS transport, XDG state persistence, and bridge protocol operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    MissingRuntimeDir,
    SocketPathTooLong { path: PathBuf, len: usize },
    Io(String),
    Protocol(String),
    InactiveWorkItem { active_work_item_id: u128 },
    DigestMismatch { expected: String, actual: String },
    InvalidSessionScope { tool_name: String },
    NoParkedTurn,
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRuntimeDir => f.write_str(
                "XDG_RUNTIME_DIR is unset or empty; cannot resolve default HexCore socket path",
            ),
            Self::SocketPathTooLong { path, len } => write!(
                f,
                "Unix socket path `{}` is {len} bytes (must be < {MAX_SUN_PATH_BYTES} bytes)",
                path.display()
            ),
            Self::Io(detail) => write!(f, "bridge I/O error: {detail}"),
            Self::Protocol(detail) => write!(f, "bridge protocol error: {detail}"),
            Self::InactiveWorkItem {
                active_work_item_id,
            } => write!(
                f,
                "work item is inactive; active daemon work item is {active_work_item_id}"
            ),
            Self::DigestMismatch { expected, actual } => write!(
                f,
                "approval digest mismatch: expected `{expected}`, recomputed `{actual}`"
            ),
            Self::InvalidSessionScope { tool_name } => write!(
                f,
                "tool `{tool_name}` does not support session-wide approval scope"
            ),
            Self::NoParkedTurn => f.write_str("no active parked approval in current work item"),
        }
    }
}

impl std::error::Error for BridgeError {}
