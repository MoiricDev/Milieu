//! `smol` 2 async UDS client for `hexcore-protocol` v1 with cursor persistence and reconnect.

use std::collections::VecDeque;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;

use hexcore_protocol::{
    ApprovalScope, Lane, RequestOp, ResponseBody, ResponseResult, SequencedEvent, Submission,
    SubmissionKind, WireErrorKind, confirm_prompt_digest_hex,
};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, StreamProjection, classify_tool_scope,
};
use smol::Async;

use crate::error::BridgeError;
use crate::path::validate_sun_path;
use crate::state_store::{CursorState, XdgStateStore};
use crate::tau_server::{handle_tau_line_inner, serve_tau_stream_inner};
use crate::transport::{connect_uds_async, format_wire_error, open_state_store};

const MAX_POLL_BATCH: u32 = 256;
const MAX_POLL_WAIT_MS: u64 = 25_000;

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
    ) -> Result<Vec<SequencedEvent>, BridgeError> {
        let clamped_batch = max_batch.clamp(1, MAX_POLL_BATCH);
        let clamped_wait = wait_ms.map(|ms| ms.min(MAX_POLL_WAIT_MS));

        for attempt in 0..2u8 {
            let op = RequestOp::PollDeltas {
                work_item_id: self.active_work_item_id,
                since_seq: self.projection.head_seq(),
                stream_epoch: self.stream_epoch.clone(),
                max_batch: clamped_batch,
                wait_ms: clamped_wait,
            };
            match self.send_op_raw(op).await {
                Ok(ResponseBody::Ok(ResponseResult::PollDeltasEvents { events, .. })) => {
                    return self.apply_polled_events(events);
                }
                Ok(ResponseBody::Ok(ResponseResult::PollDeltasSnapshotRequired { .. })) => {
                    self.sync_snapshot().await?;
                    if attempt == 0 {
                        continue;
                    }
                    return Ok(Vec::new());
                }
                Ok(ResponseBody::Ok(other)) => {
                    return Err(BridgeError::Protocol(format!(
                        "unexpected poll_deltas response: {other:?}"
                    )));
                }
                Ok(ResponseBody::Err(wire_err)) => {
                    if matches!(
                        wire_err.kind,
                        WireErrorKind::StreamEpochChanged { .. }
                            | WireErrorKind::InvalidCursor { .. }
                    ) && attempt == 0
                    {
                        self.sync_snapshot().await?;
                        continue;
                    }
                    return Err(BridgeError::Protocol(format_wire_error(&wire_err)));
                }
                Err(BridgeError::Io(detail)) if attempt == 0 => {
                    if self.reconnect_with_backoff().await.is_err() {
                        return Err(BridgeError::Io(detail));
                    }
                    continue;
                }
                Err(err) => return Err(err),
            }
        }
        Ok(Vec::new())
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

    fn apply_polled_events(
        &mut self,
        events: Vec<SequencedEvent>,
    ) -> Result<Vec<SequencedEvent>, BridgeError> {
        let mut applied = Vec::new();
        for ev in events {
            let outcome = self
                .projection
                .apply_event(&ev)
                .map_err(|err| BridgeError::Protocol(err.to_string()))?;
            if !matches!(
                outcome,
                milieu_core::ProjectionStepOutcome::IgnoredDuplicate { .. }
            ) {
                if let Some(epoch) = self.projection.stream_epoch() {
                    self.stream_epoch = epoch.to_owned();
                }
                if let Some(wid) = self.projection.active_work_item_id() {
                    self.active_work_item_id = wid;
                }
                applied.push(ev);
            }
        }
        if !applied.is_empty() {
            self.persist_cursor()?;
        }
        Ok(applied)
    }

    fn persist_cursor(&self) -> Result<(), BridgeError> {
        let Some(store) = &self.state_store else {
            return Ok(());
        };
        store.save_cursor(&CursorState {
            work_item_id: self.active_work_item_id,
            stream_epoch: self.stream_epoch.clone(),
            after_seq: self.projection.head_seq(),
        })
    }
}
