//! `smol` 2 async UDS client for `hexcore-protocol` v1 with cursor persistence and reconnect.

use std::collections::VecDeque;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;

use hexcore_protocol::{
    ApprovalScope, Lane, RequestOp, ResponseResult, Submission, SubmissionKind,
    confirm_prompt_digest_hex,
};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, StreamProjection, classify_tool_scope,
};
use smol::Async;

use crate::error::BridgeError;
use crate::path::validate_sun_path;
use crate::state_store::XdgStateStore;
use crate::tau_server::{handle_tau_line_inner, serve_tau_stream_inner};
use crate::transport::{connect_uds_async, open_state_store};

/// Configuration for connecting [`HexCoreBridge`] to a HexCore daemon UDS socket.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub socket_path: PathBuf,
    pub state_dir: Option<PathBuf>,
    pub client_kind: String,
}

/// Async UDS bridge translating between `hexcore-protocol` v1 and Tau JSON-lines.
pub struct HexCoreBridge {
    pub(crate) cfg: BridgeConfig,
    pub(crate) stream: Async<StdUnixStream>,
    pub(crate) reader: BoundedJsonlReader,
    pub(crate) pending_lines: VecDeque<String>,
    pub(crate) client_id: String,
    pub(crate) stream_epoch: String,
    pub(crate) active_work_item_id: u128,
    pub(crate) next_req_id: u64,
    pub(crate) next_session_seq: u64,
    pub(crate) projection: StreamProjection,
    pub(crate) state_store: Option<XdgStateStore>,
}

impl HexCoreBridge {
    /// Connects to the HexCore daemon socket, performs `hello`, and synchronizes `snapshot`.
    pub async fn connect(cfg: BridgeConfig) -> Result<Self, BridgeError> {
        validate_sun_path(&cfg.socket_path)?;
        let state_store = open_state_store(&cfg.state_dir)?;
        let stream = connect_uds_async(&cfg.socket_path).await?;

        let mut bridge = Self {
            cfg,
            stream,
            reader: BoundedJsonlReader::new(DEFAULT_MAX_DECODED_BYTES, false),
            pending_lines: VecDeque::new(),
            client_id: String::new(),
            stream_epoch: String::new(),
            active_work_item_id: 0,
            next_req_id: 1,
            next_session_seq: 1,
            projection: StreamProjection::new(),
            state_store,
        };

        bridge.handshake_and_sync().await?;
        Ok(bridge)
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
        self.projection
            .apply_snapshot_response(&resp)
            .map_err(|err| BridgeError::Protocol(err.to_string()))?;
        if let Some(epoch) = self.projection.stream_epoch() {
            self.stream_epoch = epoch.to_owned();
        }
        if let Some(wid) = self.projection.active_work_item_id() {
            self.active_work_item_id = wid;
        }
        self.persist_cursor()?;
        Ok(())
    }

    /// Polls `poll_deltas` once, applying new events idempotently to `projection`.
    pub async fn poll_once(
        &mut self,
        max_batch: u32,
        wait_ms: Option<u64>,
    ) -> Result<Vec<hexcore_protocol::SequencedEvent>, BridgeError> {
        self.poll_once_inner(max_batch, wait_ms, None).await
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

    /// Handles one inbound Tau JSON-lines frame and returns outbound Tau JSON-lines frames.
    pub async fn handle_tau_line(&mut self, line: &str) -> Vec<String> {
        handle_tau_line_inner(self, line).await
    }

    /// Serves Tau JSON-lines over a connected Unix stream until EOF (detach never cancels).
    pub async fn serve_tau_stream(&mut self, stream: StdUnixStream) -> Result<(), BridgeError> {
        serve_tau_stream_inner(self, stream).await
    }

    pub(crate) fn alloc_req_id(&mut self) -> u64 {
        let id = self.next_req_id;
        self.next_req_id = self.next_req_id.saturating_add(1);
        id
    }
}
