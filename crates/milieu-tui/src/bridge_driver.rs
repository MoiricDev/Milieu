//! Direct typed `mpsc` driver connecting `MilieuApp` to `HexCoreBridge` (zero Tau JSON-lines).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

use hexcore_protocol::{
    ApprovalScope, SequencedEvent, SessionInfo, SubmissionKind, TurnLifecycleStatus,
};
use milieu_bridge::{BridgeConfig, BridgeError, HexCoreBridge, validate_sun_path};
use milieu_core::StreamProjection;

use crate::approval::ApprovalDecision;
use crate::runs::WorkItemView;

/// Outbound typed commands sent from the UI thread to the `smol` bridge worker.
#[derive(Debug, Clone)]
pub enum BridgeCommand {
    SubmitTurn { text: String, steer: bool },
    AbortTurn { turn_id: u64 },
    SwitchSession { target: String },
    ListSessions,
    ResolvePark { decision: ApprovalDecision },
    SyncSnapshot,
    Shutdown,
}

/// Inbound typed events emitted by the `smol` bridge worker back to `MilieuApp`.
#[derive(Debug, Clone)]
pub enum BridgeEvent {
    SnapshotSynced(Box<StreamProjection>),
    Events(Vec<SequencedEvent>),
    Sessions(Vec<WorkItemView>),
    ResolveError { code: String, detail: String },
    Notice(String),
}

/// Owns the in-process `HexCoreBridge` worker thread and typed channels.
pub struct InProcessBridgeHandle {
    pub(crate) cmd_tx: Sender<BridgeCommand>,
    pub(crate) evt_rx: Receiver<BridgeEvent>,
    pub(crate) daemon_socket_path: PathBuf,
    worker: Option<JoinHandle<()>>,
}

impl Drop for InProcessBridgeHandle {
    fn drop(&mut self) {
        if self.cmd_tx.send(BridgeCommand::Shutdown).is_err() {}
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

/// Resolves Milieu's config directory (`$XDG_CONFIG_HOME/milieu` or `$HOME/.config/milieu`).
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

/// Connects `HexCoreBridge` and spawns a typed `mpsc` worker thread (detach never cancels turns).
pub fn spawn_in_process_bridge(cfg: BridgeConfig) -> Result<InProcessBridgeHandle, BridgeError> {
    let daemon_socket_path = cfg.socket_path.clone();
    let mut bridge = smol::block_on(HexCoreBridge::connect(cfg))?;
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();

    if evt_tx
        .send(BridgeEvent::SnapshotSynced(Box::new(
            bridge.projection().clone(),
        )))
        .is_err()
    {}

    let worker = thread::Builder::new()
        .name(String::from("milieu-bridge-worker"))
        .spawn(move || {
            smol::block_on(async move {
                let mut next_req = 100u128;
                loop {
                    let mut should_stop = false;
                    loop {
                        match cmd_rx.try_recv() {
                            Ok(BridgeCommand::Shutdown) => {
                                should_stop = true;
                                break;
                            }
                            Ok(cmd) => {
                                handle_command(&mut bridge, &evt_tx, &mut next_req, cmd).await;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                should_stop = true;
                                break;
                            }
                        }
                    }
                    if should_stop {
                        break;
                    }
                    match bridge.poll_once(64, Some(40)).await {
                        Ok(events) if !events.is_empty() => {
                            if evt_tx.send(BridgeEvent::Events(events)).is_err() {
                                break;
                            }
                        }
                        Ok(_) => {}
                        Err(err) => {
                            if evt_tx
                                .send(BridgeEvent::Notice(format!("Bridge poll error: {err}")))
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                }
            });
        })
        .map_err(|err| BridgeError::Io(format!("spawn bridge thread failed: {err}")))?;

    Ok(InProcessBridgeHandle {
        cmd_tx,
        evt_rx,
        daemon_socket_path,
        worker: Some(worker),
    })
}

async fn handle_command(
    bridge: &mut HexCoreBridge,
    evt_tx: &Sender<BridgeEvent>,
    next_req: &mut u128,
    cmd: BridgeCommand,
) {
    let req_id = *next_req;
    *next_req = next_req.saturating_add(1);
    match cmd {
        BridgeCommand::SubmitTurn { text, steer } => {
            let kind = if steer {
                SubmissionKind::Steer { text }
            } else {
                SubmissionKind::NewTurn {
                    text,
                    workflow: None,
                }
            };
            if let Err(err) = bridge.submit_kind(req_id, kind).await
                && evt_tx
                    .send(BridgeEvent::Notice(format!("Submit failed: {err}")))
                    .is_err()
            {}
        }
        BridgeCommand::AbortTurn { turn_id } => {
            if let Err(err) = bridge
                .submit_kind(req_id, SubmissionKind::AbortTurn { turn_id })
                .await
                && evt_tx
                    .send(BridgeEvent::Notice(format!("Abort failed: {err}")))
                    .is_err()
            {}
        }
        BridgeCommand::ListSessions => match bridge.list_sessions().await {
            Ok(items) => {
                let views = items.into_iter().map(session_info_to_view).collect();
                if evt_tx.send(BridgeEvent::Sessions(views)).is_err() {}
            }
            Err(err) => {
                if evt_tx
                    .send(BridgeEvent::Notice(format!("ListSessions failed: {err}")))
                    .is_err()
                {}
            }
        },
        BridgeCommand::SwitchSession { target } => match bridge.switch_session(&target).await {
            Ok(()) => {
                if evt_tx
                    .send(BridgeEvent::SnapshotSynced(Box::new(
                        bridge.projection().clone(),
                    )))
                    .is_err()
                {}
            }
            Err(err) => {
                if evt_tx
                    .send(BridgeEvent::Notice(format!("Switch failed: {err}")))
                    .is_err()
                {}
            }
        },
        BridgeCommand::SyncSnapshot => match bridge.sync_snapshot().await {
            Ok(()) => {
                if evt_tx
                    .send(BridgeEvent::SnapshotSynced(Box::new(
                        bridge.projection().clone(),
                    )))
                    .is_err()
                {}
            }
            Err(err) => {
                if evt_tx
                    .send(BridgeEvent::Notice(format!("Snapshot failed: {err}")))
                    .is_err()
                {}
            }
        },
        BridgeCommand::ResolvePark { decision } => {
            let scope = decision.scope.unwrap_or(ApprovalScope::Once);
            if let Err(err) = bridge
                .resolve_park(
                    req_id,
                    decision.turn_id,
                    decision.expected_seq,
                    decision.approved,
                    scope,
                    decision.note,
                )
                .await
            {
                let (code, detail) = classify_resolve_error(&err);
                if evt_tx
                    .send(BridgeEvent::ResolveError { code, detail })
                    .is_err()
                {}
            }
        }
        BridgeCommand::Shutdown => {}
    }
}

pub(crate) fn session_info_to_view(info: SessionInfo) -> WorkItemView {
    let turn_status = match info.turn_status {
        TurnLifecycleStatus::Idle => "idle",
        TurnLifecycleStatus::Active => "live",
        TurnLifecycleStatus::Parked => "parked",
        TurnLifecycleStatus::Sealed => "sealed",
        TurnLifecycleStatus::Interrupted => "stopped",
    };
    WorkItemView {
        work_item_id: info.work_item_id.to_string(),
        name: info.name,
        model_id: info.model_id,
        active: info.active,
        turn_status: String::from(turn_status),
    }
}

/// Fetches daemon work items (`ListSessions`) directly via `HexCoreBridge`.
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
        let sessions = bridge.list_sessions().await.map_err(|e| e.to_string())?;
        Ok(sessions.into_iter().map(session_info_to_view).collect())
    })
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
