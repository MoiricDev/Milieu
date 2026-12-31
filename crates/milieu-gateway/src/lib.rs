#![forbid(unsafe_code)]

//! Loopback-only HTTP/1.1 + SSE gateway, single-use pairing control plane,
//! and Workbench PWA adapter speaking `hexcore-protocol` v1 over UDS.

mod auth;
mod auth_store;
mod control;
mod daemon;
mod diff_deck;
mod fs_safe;
mod http;
mod pair_routes;
mod policy;
mod qr;
mod routes;
mod server;
mod session_meta;
mod session_routes;
mod sse;
mod telemetry;
mod visual_routes;
mod web;
mod web_inspector;
mod web_memory;
mod web_meta;
mod web_pair;
pub mod web_perf;
mod web_perf_render;
mod web_perf_seed;
mod web_records;
mod web_sections;
mod web_session_classify;
mod web_sessions;
mod web_settings;
mod web_title_clean;
mod web_visual;
mod web_warrant;
mod well_known;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_mock;

use std::fmt;
use std::net::SocketAddr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use control::{list_devices_via_control, mint_pair_via_control, revoke_device_via_control};
pub use qr::render_terminal_qr;
pub use server::{GatewayHandle, spawn_gateway};
pub use telemetry::resolve_spindle_socket;
pub use web::render_workspace_html;

/// Maximum Unix socket path length in bytes (`sockaddr_un::sun_path`).
pub const MAX_SUN_PATH_BYTES: usize = 108;

/// Configuration for [`spawn_gateway`].
#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub bind_addr: String,
    pub daemon_socket_path: PathBuf,
    pub control_socket_path: PathBuf,
    pub state_dir: PathBuf,
    pub allow_hosts: Vec<String>,
    pub public_origin: Option<String>,
    pub spindle_socket_path: Option<PathBuf>,
    pub max_connections: usize,
    pub io_timeout: Duration,
    pub ticket_ttl: Duration,
}

impl GatewayConfig {
    /// Builds a [`GatewayConfig`] with secure loopback defaults (`127.0.0.1:7420`,
    /// `32` max connections, `10s` I/O timeout, `120s` single-use ticket TTL).
    #[must_use]
    pub fn new(
        daemon_socket_path: PathBuf,
        control_socket_path: PathBuf,
        state_dir: PathBuf,
    ) -> Self {
        Self {
            bind_addr: String::from("127.0.0.1:7420"),
            daemon_socket_path,
            control_socket_path,
            state_dir,
            allow_hosts: Vec::new(),
            public_origin: None,
            spindle_socket_path: None,
            max_connections: 32,
            io_timeout: Duration::from_secs(10),
            ticket_ttl: Duration::from_secs(120),
        }
    }
}

/// Errors returned by gateway configuration, transport, or control operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    NonLoopbackBind { addr: String, reason: String },
    SocketPathTooLong { path: PathBuf, len: usize },
    MissingRuntimeDir { var_hint: String },
    MissingStateDir,
    InvalidConfig(String),
    DaemonConnect(String),
    Control(String),
    Io(String),
}

impl fmt::Display for GatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonLoopbackBind { addr, reason } => {
                write!(f, "refusing non-loopback bind `{addr}`: {reason}")
            }
            Self::SocketPathTooLong { path, len } => {
                write!(
                    f,
                    "Unix socket path `{}` ({len} bytes) exceeds sun_path limit (< {MAX_SUN_PATH_BYTES})",
                    path.display()
                )
            }
            Self::MissingRuntimeDir { var_hint } => {
                write!(
                    f,
                    "runtime directory variable `{var_hint}` is unset or empty"
                )
            }
            Self::MissingStateDir => {
                write!(
                    f,
                    "cannot resolve state directory (MILIEU_STATE_DIR, XDG_STATE_HOME, or HOME)"
                )
            }
            Self::InvalidConfig(msg) => write!(f, "invalid gateway config: {msg}"),
            Self::DaemonConnect(msg) => write!(f, "daemon connection failed: {msg}"),
            Self::Control(msg) => write!(f, "gateway control error: {msg}"),
            Self::Io(msg) => write!(f, "gateway I/O error: {msg}"),
        }
    }
}

impl std::error::Error for GatewayError {}

/// Single-use pairing ticket metadata minted over the local control socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairTicketInfo {
    pub ticket: String,
    #[serde(default)]
    pub pair_code: String,
    pub pair_url: String,
    pub expires_in_secs: u64,
}

/// Paired HTTP browser session summary returned by [`list_devices_via_control`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSummary {
    pub subject: String,
    pub label: String,
    pub expires_epoch_s: u64,
}

/// Validates that `raw` parses strictly as an IP:port [`SocketAddr`] on loopback (`127.0.0.0/8` or `::1`).
pub fn validate_loopback_bind(raw: &str) -> Result<SocketAddr, GatewayError> {
    let trimmed = raw.trim();
    let addr = trimmed
        .parse::<SocketAddr>()
        .map_err(|e| GatewayError::NonLoopbackBind {
            addr: raw.to_owned(),
            reason: format!("must be a literal <ip>:<port> socket address: {e}"),
        })?;
    if !addr.ip().is_loopback() {
        return Err(GatewayError::NonLoopbackBind {
            addr: raw.to_owned(),
            reason: String::from("IP address is not loopback"),
        });
    }
    Ok(addr)
}

/// Validates that `path` fits inside `sockaddr_un::sun_path` (`< 108` bytes).
pub fn validate_sun_path(path: &Path) -> Result<(), GatewayError> {
    let len = path.as_os_str().as_bytes().len();
    if len == 0 {
        return Err(GatewayError::InvalidConfig(String::from(
            "Unix socket path must not be empty",
        )));
    }
    if len >= MAX_SUN_PATH_BYTES {
        return Err(GatewayError::SocketPathTooLong {
            path: path.to_path_buf(),
            len,
        });
    }
    Ok(())
}

/// Resolves `$XDG_RUNTIME_DIR/hexcore/daemon.sock` without `/tmp` fallback.
pub fn default_daemon_socket_path(xdg_runtime_dir: Option<&Path>) -> Result<PathBuf, GatewayError> {
    let dir = require_non_empty_dir(xdg_runtime_dir, "XDG_RUNTIME_DIR")?;
    let path = dir.join("hexcore/daemon.sock");
    validate_sun_path(&path)?;
    Ok(path)
}

/// Resolves `$XDG_RUNTIME_DIR/milieu/gateway.sock` without `/tmp` fallback.
pub fn default_gateway_control_socket_path(
    xdg_runtime_dir: Option<&Path>,
) -> Result<PathBuf, GatewayError> {
    let dir = require_non_empty_dir(xdg_runtime_dir, "XDG_RUNTIME_DIR")?;
    let path = dir.join("milieu/gateway.sock");
    validate_sun_path(&path)?;
    Ok(path)
}

/// Resolves `$MILIEU_STATE_DIR` -> `$XDG_STATE_HOME/milieu` -> `$HOME/.local/state/milieu`.
pub fn resolve_gateway_state_dir(
    milieu_state_dir: Option<&Path>,
    xdg_state_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, GatewayError> {
    if let Some(dir) = non_empty_path(milieu_state_dir) {
        return Ok(dir.to_path_buf());
    }
    if let Some(xdg) = non_empty_path(xdg_state_home) {
        return Ok(xdg.join("milieu"));
    }
    if let Some(h) = non_empty_path(home) {
        return Ok(h.join(".local/state/milieu"));
    }
    Err(GatewayError::MissingStateDir)
}

fn require_non_empty_dir<'a>(
    path: Option<&'a Path>,
    var_hint: &str,
) -> Result<&'a Path, GatewayError> {
    non_empty_path(path).ok_or_else(|| GatewayError::MissingRuntimeDir {
        var_hint: String::from(var_hint),
    })
}

fn non_empty_path(path: Option<&Path>) -> Option<&Path> {
    let p = path?;
    if p.as_os_str().is_empty() {
        return None;
    }
    if let Some(s) = p.to_str()
        && s.trim().is_empty()
    {
        return None;
    }
    Some(p)
}
