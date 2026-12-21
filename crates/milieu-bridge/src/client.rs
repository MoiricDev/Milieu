//! `smol` 2 async UDS client for `hexcore-protocol` with cursor persistence and reconnect.

use std::collections::VecDeque;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use hexcore_protocol::{
    ApprovalScope, ControlCommand, Lane, ModelInfo, RequestOp, ResponseResult, SessionInfo,
    Submission, SubmissionKind, confirm_prompt_digest_hex,
};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, StreamProjection, classify_tool_scope,
};
use smol::Async;

use crate::error::BridgeError;
use crate::path::validate_sun_path;
use crate::state_store::XdgStateStore;
use crate::transport::connect_uds_async;
use crate::vcr::session::{VcrSession, vcr_key_from_env};
use crate::vcr::{CassetteKey, VcrConfig};

const MIN_EPOCH_REQUEST_ID: u64 = 1_000_000_000_000;

/// Epoch-micros seeded monotonic `request_id` (`>= 1e12`) so restarts never collide with WAL IDs.
#[must_use]
pub fn next_request_id() -> u64 {
    static NEXT_REQ_ID: OnceLock<AtomicU64> = OnceLock::new();
    NEXT_REQ_ID
        .get_or_init(|| {
            let seed = match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(d) => match u64::try_from(d.as_micros()) {
                    Ok(v) => v,
                    Err(_) => MIN_EPOCH_REQUEST_ID,
                },
                Err(_) => MIN_EPOCH_REQUEST_ID,
            };
            AtomicU64::new(seed.max(MIN_EPOCH_REQUEST_ID))
        })
        .fetch_add(1, Ordering::Relaxed)
}

/// Configuration for connecting [`HexCoreBridge`] to a HexCore daemon UDS socket.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub socket_path: PathBuf,
    pub state_dir: Option<PathBuf>,
    pub client_kind: String,
}

/// Async UDS client speaking `hexcore-protocol` directly with `HexCore`.
pub struct HexCoreBridge {
    pub(crate) cfg: BridgeConfig,
    pub(crate) stream: Option<Async<StdUnixStream>>,
    pub(crate) reader: BoundedJsonlReader,
    pub(crate) pending_lines: VecDeque<String>,
    pub(crate) client_id: String,
    pub(crate) stream_epoch: String,
    pub(crate) active_work_item_id: u128,
    pub(crate) projection: StreamProjection,
    pub(crate) state_store: Option<XdgStateStore>,
    pub(crate) vcr: Option<VcrSession>,
}

impl Drop for HexCoreBridge {
    fn drop(&mut self) {
        if let Err(_err) = self.flush_vcr() {}
    }
}

impl HexCoreBridge {
    /// Connects to the HexCore daemon socket (or `MILIEU_VCR` fixture), performs `hello`, and syncs.
    pub async fn connect(cfg: BridgeConfig) -> Result<Self, BridgeError> {
        if let Some(vcr_cfg) =
            VcrConfig::from_env().map_err(|e| BridgeError::Protocol(e.to_string()))?
        {
            let key = vcr_key_from_env()?;
            return Self::connect_with_vcr(cfg, vcr_cfg, key).await;
        }
        Self::connect_inner(cfg, None).await
    }

    /// Connects with an explicit [`VcrConfig`] and [`CassetteKey`] (offline replay or record-if-missing).
    pub async fn connect_with_vcr(
        cfg: BridgeConfig,
        vcr: VcrConfig,
        key: CassetteKey,
    ) -> Result<Self, BridgeError> {
        let session = VcrSession::open(vcr, key)?;
        Self::connect_inner(cfg, Some(session)).await
    }

    async fn connect_inner(
        cfg: BridgeConfig,
        vcr: Option<VcrSession>,
    ) -> Result<Self, BridgeError> {
        let replaying = vcr.as_ref().is_some_and(VcrSession::is_replaying);
        let (stream, state_store) = if replaying {
            (None, None)
        } else {
            validate_sun_path(&cfg.socket_path)?;
            let store = match &cfg.state_dir {
                Some(dir) => XdgStateStore::open_dir(dir.clone()).map(Some)?,
                None if std::env::var_os("XDG_STATE_HOME").is_some()
                    || std::env::var_os("HOME").is_some() =>
                {
                    XdgStateStore::open_default().map(Some)?
                }
                None => None,
            };
            let sock = connect_uds_async(&cfg.socket_path).await?;
            (Some(sock), store)
        };

        let mut bridge = Self {
            cfg,
            stream,
            reader: BoundedJsonlReader::new(DEFAULT_MAX_DECODED_BYTES, false),
            pending_lines: VecDeque::new(),
            client_id: String::new(),
            stream_epoch: String::new(),
            active_work_item_id: 0,
            projection: StreamProjection::new(),
            state_store,
            vcr,
        };

        bridge.handshake_and_sync().await?;
        Ok(bridge)
    }

    /// Flushes a recorded VCR cassette atomically to disk (no-op when off or replaying).
    pub fn flush_vcr(&mut self) -> Result<(), BridgeError> {
        match &mut self.vcr {
            Some(session) => session.flush(),
            None => Ok(()),
        }
    }

    #[must_use]
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    #[must_use]
    pub fn stream_epoch(&self) -> &str {
        &self.stream_epoch
    }

    #[must_use]
    pub fn active_work_item_id(&self) -> u128 {
        self.active_work_item_id
    }

    #[must_use]
    pub fn projection(&self) -> &StreamProjection {
        &self.projection
    }

    /// Fetches a full daemon `snapshot` for `active_work_item_id` and updates `projection`.
    pub async fn sync_snapshot(&mut self) -> Result<(), BridgeError> {
        let resp = self
            .send_op(RequestOp::Snapshot {
                work_item_id: self.active_work_item_id,
            })
            .await?;
        self.apply_snapshot_and_persist(&resp)
    }

    pub(crate) fn apply_snapshot_and_persist(
        &mut self,
        resp: &ResponseResult,
    ) -> Result<(), BridgeError> {
        self.projection
            .apply_snapshot_response(resp)
            .map_err(|err| BridgeError::Protocol(err.to_string()))?;
        if let Some(epoch) = self.projection.stream_epoch() {
            self.stream_epoch = epoch.to_owned();
        }
        if let Some(wid) = self.projection.active_work_item_id() {
            self.active_work_item_id = wid;
        }
        self.persist_cursor()
    }

    /// Lists all daemon work items (`ListSessions`).
    pub async fn list_sessions(&mut self) -> Result<Vec<SessionInfo>, BridgeError> {
        match self.send_op(RequestOp::ListSessions).await? {
            ResponseResult::ListSessions { sessions } => Ok(sessions),
            other => Err(BridgeError::Protocol(format!(
                "unexpected list_sessions response: {other:?}"
            ))),
        }
    }

    /// Lists daemon models (`ListModels`).
    pub async fn list_models(&mut self) -> Result<(Vec<ModelInfo>, String), BridgeError> {
        match self.send_op(RequestOp::ListModels).await? {
            ResponseResult::ListModels {
                models,
                active_model_id,
            } => Ok((models, active_model_id)),
            other => Err(BridgeError::Protocol(format!(
                "unexpected list_models response: {other:?}"
            ))),
        }
    }

    /// Switches the active daemon session by `work_item_id` or name and resyncs `snapshot`.
    pub async fn switch_session(&mut self, target: &str) -> Result<(), BridgeError> {
        let sessions = self.list_sessions().await?;
        let found = sessions
            .iter()
            .find(|s| s.work_item_id.to_string() == target || s.name == target)
            .ok_or_else(|| BridgeError::Protocol(format!("unknown work item `{target}`")))?;
        let name = found.name.clone();
        let req_id = u128::from(self.alloc_req_id());
        let (_accepted_seq, _lane) = self
            .submit_kind(
                req_id,
                SubmissionKind::Control {
                    command: ControlCommand::SessionSwitch { name },
                },
            )
            .await?;
        self.active_work_item_id = found.work_item_id;
        self.sync_snapshot().await
    }

    /// Polls `poll_deltas` once, applying new events idempotently to `projection`.
    pub async fn poll_once(
        &mut self,
        max_batch: u32,
        wait_ms: Option<u64>,
    ) -> Result<Vec<hexcore_protocol::SequencedEvent>, BridgeError> {
        self.poll_once_inner(max_batch, wait_ms).await
    }

    /// Submits a typed HexCore `SubmissionKind` for `active_work_item_id`.
    pub async fn submit_kind(
        &mut self,
        request_id: u128,
        kind: SubmissionKind,
    ) -> Result<(u64, Lane), BridgeError> {
        let resp = self
            .send_op(RequestOp::Submit {
                submission: Submission {
                    request_id,
                    work_item_id: self.active_work_item_id,
                    kind,
                },
            })
            .await?;
        match resp {
            ResponseResult::Submit {
                accepted_seq, lane, ..
            } => Ok((accepted_seq, lane)),
            other => Err(BridgeError::Protocol(format!(
                "unexpected submit response: {other:?}"
            ))),
        }
    }

    /// Verifies parked approval digest & tool-class session scope locally, then submits `resolve_park`.
    pub async fn resolve_park(
        &mut self,
        request_id: u128,
        turn_id: u64,
        expected_seq: u64,
        approved: bool,
        scope: ApprovalScope,
        note: Option<String>,
    ) -> Result<(u64, Lane), BridgeError> {
        let parked = self
            .projection
            .parked()
            .ok_or(BridgeError::NoParkedTurn)?
            .clone();

        if parked.turn_id != turn_id {
            return Err(BridgeError::Protocol(format!(
                "parked turn mismatch: active turn {}, requested {turn_id}",
                parked.turn_id
            )));
        }

        let recomputed = confirm_prompt_digest_hex(
            &parked.approval.rule_id,
            &parked.approval.tool_name,
            &parked.approval.canonical_args_json,
            &parked.approval.confirm_prompt,
        );
        if recomputed != parked.approval.digest {
            return Err(BridgeError::DigestMismatch {
                expected: parked.approval.digest,
                actual: recomputed,
            });
        }

        if approved
            && matches!(
                scope,
                ApprovalScope::SessionWrites | ApprovalScope::SessionNet
            )
        {
            match classify_tool_scope(&parked.approval.tool_name) {
                Some(valid) if valid == scope => {}
                _ => {
                    return Err(BridgeError::InvalidSessionScope {
                        tool_name: parked.approval.tool_name,
                    });
                }
            }
        }

        let kind = SubmissionKind::ResolvePark {
            turn_id,
            expected_seq,
            approved,
            approved_digest: if approved {
                Some(parked.approval.digest)
            } else {
                None
            },
            scope: if approved { Some(scope) } else { None },
            note,
        };
        let out = self.submit_kind(request_id, kind).await?;
        self.projection.clear_park();
        Ok(out)
    }

    pub(crate) fn alloc_req_id(&mut self) -> u64 {
        next_request_id()
    }
}
