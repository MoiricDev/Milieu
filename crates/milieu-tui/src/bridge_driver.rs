//! In-process `milieu-bridge` driver over `UnixStream::pair()` and clean XDG path helpers.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use hexcore_protocol::ApprovalScope;
use milieu_bridge::{BridgeConfig, BridgeError, HexCoreBridge, validate_sun_path};
use serde_json::Value;

use crate::approval::ApprovalDecision;
use crate::runs::WorkItemView;
use crate::ui_state::MilieuApp;

/// Owns the in-process `milieu-bridge` `smol` driver thread and closes cleanly on drop
/// without cancelling active HexCore turns.
pub struct InProcessBridgeHandle {
    pub(crate) ui_stream: Option<UnixStream>,
    pub(crate) daemon_socket_path: PathBuf,
    worker: Option<JoinHandle<()>>,
}

impl Drop for InProcessBridgeHandle {
    fn drop(&mut self) {
        if let Some(stream) = self.ui_stream.take()
            && stream.shutdown(std::net::Shutdown::Both).is_err()
        {}
        if let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {}
    }
}

/// Resolves the daemon UDS path without `/tmp` fallback (`--socket` or `$XDG_RUNTIME_DIR/hexcore/daemon.sock`).
pub fn resolve_daemon_socket_path(
    cli_socket: Option<&Path>,
    xdg_runtime_dir: Option<&Path>,
) -> Result<PathBuf, BridgeError> {
    if let Some(path) = cli_socket {
        validate_sun_path(path)?;
        return Ok(path.to_path_buf());
    }
    let Some(runtime_dir) = xdg_runtime_dir else {
        return Err(BridgeError::MissingRuntimeDir);
    };
    if runtime_dir.as_os_str().is_empty() {
        return Err(BridgeError::MissingRuntimeDir);
    }
    if let Some(text) = runtime_dir.to_str()
        && text.trim().is_empty()
    {
        return Err(BridgeError::MissingRuntimeDir);
    }
    let path = runtime_dir.join("hexcore/daemon.sock");
    validate_sun_path(&path)?;
    Ok(path)
}

/// Resolves Milieu's config directory (`$XDG_CONFIG_HOME/milieu` or `$HOME/.config/milieu`) with zero `/tmp` fallback.
pub fn resolve_config_dir(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(cfg) = xdg_config_home
        && !cfg.as_os_str().is_empty()
        && cfg.to_str().is_none_or(|s| !s.trim().is_empty())
    {
        return Ok(cfg.join("milieu"));
    }
    if let Some(h) = home
        && !h.as_os_str().is_empty()
        && h.to_str().is_none_or(|s| !s.trim().is_empty())
    {
        return Ok(h.join(".config").join("milieu"));
    }
    Err(String::from(
        "XDG_CONFIG_HOME and HOME are unset; cannot resolve milieu config directory",
    ))
}

/// Allocates a `UnixStream::pair()` and spawns an in-process `milieu-bridge` `smol` driver thread.
pub fn spawn_in_process_bridge(cfg: BridgeConfig) -> Result<InProcessBridgeHandle, BridgeError> {
    let daemon_socket_path = cfg.socket_path.clone();
    let mut bridge = smol::block_on(HexCoreBridge::connect(cfg))?;
    let (ui_stream, bridge_stream) =
        UnixStream::pair().map_err(|err| BridgeError::Io(format!("UnixStream::pair: {err}")))?;

    let worker = thread::Builder::new()
        .name(String::from("milieu-inproc-bridge"))
        .spawn(move || {
            let run_res =
                smol::block_on(async move { bridge.serve_tau_stream(bridge_stream).await });
            if let Err(err) = run_res {
                eprintln!("milieu in-process bridge exited: {err}");
            }
        })
        .map_err(|err| BridgeError::Io(format!("spawn bridge thread failed: {err}")))?;

    Ok(InProcessBridgeHandle {
        ui_stream: Some(ui_stream),
        daemon_socket_path,
        worker: Some(worker),
    })
}

impl MilieuApp {
    /// Attaches an [`InProcessBridgeHandle`] over its `UnixStream::pair()` client socket.
    pub fn attach_bridge(
        &mut self,
        mut handle: InProcessBridgeHandle,
    ) -> Result<(), std::io::Error> {
        let stream = handle.ui_stream.take().ok_or_else(|| {
            std::io::Error::new(ErrorKind::InvalidInput, "bridge handle already attached")
        })?;
        stream.set_nonblocking(true)?;
        self.daemon_socket_path = Some(handle.daemon_socket_path.clone());
        self.bridge_stream = Some(stream);
        self.bridge_handle = Some(handle);
        self.outbound_tau_lines.push(String::from(
            r#"{"type":"subscribe","session_id":"active"}"#,
        ));
        Ok(())
    }

    /// Flushes outbound Tau lines and processes all currently readable inbound Tau frames.
    pub fn pump_bridge_once(&mut self) -> Result<usize, String> {
        self.flush_outbound_bridge()?;

        let mut raw_bytes = Vec::new();
        let mut eof = false;
        if let Some(stream) = &mut self.bridge_stream {
            let mut buf = [0u8; 8192];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => raw_bytes.extend_from_slice(&buf[..n]),
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(err) => return Err(format!("bridge socket read failed: {err}")),
                }
            }
        }

        let mut applied = 0usize;
        if !raw_bytes.is_empty() {
            let lines = self
                .bridge_reader
                .push_chunk(&raw_bytes)
                .map_err(|e| e.to_string())?;
            for line in lines {
                if line.trim().is_empty() {
                    continue;
                }
                self.apply_tau_line(&line)?;
                applied += 1;
            }
        }
        if eof {
            let tail = self.bridge_reader.finish().map_err(|e| e.to_string())?;
            if let Some(line) = tail
                && !line.trim().is_empty()
            {
                self.apply_tau_line(&line)?;
                applied += 1;
            }
        }
        Ok(applied)
    }

    fn flush_outbound_bridge(&mut self) -> Result<(), String> {
        if self.outbound_tau_lines.is_empty() {
            return Ok(());
        }
        let Some(stream) = &mut self.bridge_stream else {
            return Ok(());
        };
        let pending = std::mem::take(&mut self.outbound_tau_lines);
        for line in pending {
            let mut framed = String::with_capacity(line.len() + 1);
            framed.push_str(&line);
            framed.push('\n');
            stream
                .write_all(framed.as_bytes())
                .map_err(|e| format!("bridge socket write failed: {e}"))?;
        }
        stream
            .flush()
            .map_err(|e| format!("bridge socket flush failed: {e}"))?;
        Ok(())
    }
}

/// Submits a pending [`ApprovalDecision`] directly to the daemon over UDS.
pub(crate) fn submit_approval_to_daemon(
    socket_path: &Path,
    decision: &ApprovalDecision,
) -> Result<(), (String, String)> {
    let cfg = BridgeConfig {
        socket_path: socket_path.to_path_buf(),
        state_dir: None,
        client_kind: String::from("milieu-tui-approval"),
    };
    smol::block_on(async move {
        let mut bridge = HexCoreBridge::connect(cfg)
            .await
            .map_err(|e| (String::from("connect_failed"), e.to_string()))?;
        let scope = decision.scope.unwrap_or(ApprovalScope::Once);
        let req_id = u128::from(decision.expected_seq)
            .saturating_mul(1_000_000)
            .saturating_add(u128::from(decision.turn_id));
        bridge
            .resolve_park(
                req_id,
                decision.turn_id,
                decision.expected_seq,
                decision.approved,
                scope,
                decision.note.clone(),
            )
            .await
            .map(|_| ())
            .map_err(|e| classify_resolve_error(&e))
    })
}

/// Fetches daemon work items (`ListSessions`) for the read-only Runs view.
pub(crate) fn fetch_work_items_from_daemon(
    socket_path: &Path,
) -> Result<Vec<WorkItemView>, String> {
    let cfg = BridgeConfig {
        socket_path: socket_path.to_path_buf(),
        state_dir: None,
        client_kind: String::from("milieu-tui-runs"),
    };
    smol::block_on(async move {
        let mut bridge = HexCoreBridge::connect(cfg)
            .await
            .map_err(|e| e.to_string())?;
        let replies = bridge.handle_tau_line(r#"{"type":"list_sessions"}"#).await;
        let mut out = Vec::new();
        for line in replies {
            let val: Value =
                serde_json::from_str(&line).map_err(|e| format!("invalid sessions JSON: {e}"))?;
            if val.get("type").and_then(Value::as_str) == Some("error") {
                let msg = val
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("list_sessions failed");
                return Err(String::from(msg));
            }
            if let Some(arr) = val.get("sessions").and_then(Value::as_array) {
                for item in arr {
                    let Some(obj) = item.as_object() else {
                        continue;
                    };
                    out.push(WorkItemView {
                        work_item_id: obj
                            .get("work_item_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        name: obj
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        model_id: obj
                            .get("model_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        active: obj.get("active").and_then(Value::as_bool).unwrap_or(false),
                        turn_status: obj
                            .get("turn_status")
                            .and_then(Value::as_str)
                            .unwrap_or("idle")
                            .to_owned(),
                    });
                }
            }
        }
        Ok(out)
    })
}

fn classify_resolve_error(err: &BridgeError) -> (String, String) {
    let detail = err.to_string();
    let code = if detail.contains("stale_park") {
        "stale_park"
    } else if detail.contains("not_parked") {
        "not_parked"
    } else if detail.contains("park_expired") {
        "park_expired"
    } else {
        "resolve_park_failed"
    };
    (String::from(code), detail)
}
