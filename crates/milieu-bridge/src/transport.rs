//! Low-level `smol` 2 UDS transport, handshake, reconnect, and wire framing helpers.

use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::Path;
use std::time::Duration;

use hexcore_protocol::{
    MAX_REQUEST_LINE_BYTES, PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestEnvelope, RequestOp,
    ResponseBody, ResponseEnvelope, ResponseResult, SequencedEvent, WireError, WireErrorKind,
    decode_response, encode_request,
};
use milieu_core::{BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES};
use smol::Async;
use smol::io::{AsyncReadExt, AsyncWriteExt};

use crate::client::HexCoreBridge;
use crate::error::BridgeError;
use crate::state_store::CursorState;

const MAX_POLL_BATCH: u32 = 256;
const MAX_POLL_WAIT_MS: u64 = 25_000;

pub(crate) async fn connect_uds_async(path: &Path) -> Result<Async<StdUnixStream>, BridgeError> {
    let std_stream = StdUnixStream::connect(path)
        .map_err(|err| BridgeError::Io(format!("failed to connect `{}`: {err}", path.display())))?;
    Async::new(std_stream).map_err(|err| BridgeError::Io(format!("async UDS wrap failed: {err}")))
}

pub(crate) fn format_wire_error(err: &WireError) -> String {
    match &err.detail {
        Some(detail) => format!("{}: {detail}", err.code().as_str()),
        None => String::from(err.code().as_str()),
    }
}

pub(crate) fn map_response_body(body: ResponseBody) -> Result<ResponseResult, BridgeError> {
    match body {
        ResponseBody::Ok(res) => Ok(res),
        ResponseBody::Err(wire_err) => match wire_err.kind {
            WireErrorKind::InactiveWorkItem {
                active_work_item_id,
            } => Err(BridgeError::InactiveWorkItem {
                active_work_item_id,
            }),
            _ => Err(BridgeError::Protocol(format_wire_error(&wire_err))),
        },
    }
}

impl HexCoreBridge {
    pub(crate) async fn poll_once_inner(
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
                Ok(ResponseBody::Err(wire_err)) => match wire_err.kind {
                    WireErrorKind::StreamEpochChanged { .. }
                    | WireErrorKind::InvalidCursor { .. }
                        if attempt == 0 =>
                    {
                        self.sync_snapshot().await?;
                        continue;
                    }
                    WireErrorKind::InactiveWorkItem {
                        active_work_item_id,
                    } if attempt == 0 => {
                        self.active_work_item_id = active_work_item_id;
                        self.sync_snapshot().await?;
                        continue;
                    }
                    WireErrorKind::InactiveWorkItem {
                        active_work_item_id,
                    } => {
                        return Err(BridgeError::InactiveWorkItem {
                            active_work_item_id,
                        });
                    }
                    _ => return Err(BridgeError::Protocol(format_wire_error(&wire_err))),
                },
                Err(BridgeError::Io(detail)) if attempt == 0 && !self.is_vcr_replay() => {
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

    pub(crate) fn persist_cursor(&self) -> Result<(), BridgeError> {
        let Some(store) = &self.state_store else {
            return Ok(());
        };
        store.save_cursor(&CursorState {
            work_item_id: self.active_work_item_id,
            stream_epoch: self.stream_epoch.clone(),
            after_seq: self.projection.head_seq(),
        })
    }

    pub(crate) async fn handshake_and_sync(&mut self) -> Result<(), BridgeError> {
        let saved_cursor = match &self.state_store {
            Some(store) => store.load_cursor()?,
            None => None,
        };
        let resp = self
            .send_op_once(RequestOp::Hello {
                major: PROTOCOL_MAJOR,
                minor: PROTOCOL_MINOR,
                client_kind: self.cfg.client_kind.clone(),
                caps: vec![String::from("soft_interrupt")],
            })
            .await?;

        let ResponseResult::Hello {
            client_id,
            stream_epoch,
            active_work_item_id,
            head_seq,
            ..
        } = resp
        else {
            return Err(BridgeError::Protocol(String::from(
                "daemon did not respond to hello with Hello result",
            )));
        };

        let daemon_head = head_seq.get(&active_work_item_id).copied();
        let prev_wid = self.projection.active_work_item_id();
        self.client_id = client_id;
        self.stream_epoch = stream_epoch.clone();
        self.active_work_item_id = active_work_item_id;
        let epoch_changed = self.projection.on_hello(&stream_epoch, active_work_item_id);
        if epoch_changed || prev_wid != Some(active_work_item_id) {
            let snap = self
                .send_op_once(RequestOp::Snapshot {
                    work_item_id: self.active_work_item_id,
                })
                .await?;
            self.apply_snapshot_and_persist(&snap)?;
        }
        if let Some(saved) = saved_cursor
            && saved.stream_epoch == self.stream_epoch
            && saved.work_item_id == self.active_work_item_id
            && daemon_head.is_none_or(|h| saved.after_seq <= h)
        {
            let before = self.projection.head_seq();
            self.projection.restore_head_seq(saved.after_seq);
            if self.projection.head_seq() > before {
                self.persist_cursor()?;
            }
        }
        Ok(())
    }

    pub(crate) async fn reconnect_with_backoff(&mut self) -> Result<(), BridgeError> {
        for delay_ms in [0u64, 50, 100, 200, 400, 800, 1600] {
            if delay_ms > 0 {
                smol::Timer::after(Duration::from_millis(delay_ms)).await;
            }
            if let Ok(stream) = connect_uds_async(&self.cfg.socket_path).await {
                self.stream = Some(stream);
                self.reader = BoundedJsonlReader::new(DEFAULT_MAX_DECODED_BYTES, false);
                self.pending_lines.clear();
                if self.handshake_and_sync().await.is_ok() {
                    return Ok(());
                }
            }
        }
        Err(BridgeError::Io(String::from(
            "failed to reconnect to HexCore daemon after bounded backoff",
        )))
    }

    fn is_vcr_replay(&self) -> bool {
        self.vcr
            .as_ref()
            .is_some_and(crate::vcr::session::VcrSession::is_replaying)
    }

    async fn send_op_once(&mut self, op: RequestOp) -> Result<ResponseResult, BridgeError> {
        map_response_body(self.send_op_raw(op).await?)
    }

    pub(crate) async fn send_op(&mut self, op: RequestOp) -> Result<ResponseResult, BridgeError> {
        match self.send_op_raw(op.clone()).await {
            Ok(body) => map_response_body(body),
            Err(BridgeError::Io(detail)) if !self.is_vcr_replay() => {
                if self.reconnect_with_backoff().await.is_err() {
                    return Err(BridgeError::Io(detail));
                }
                map_response_body(self.send_op_raw(op).await?)
            }
            Err(err) => Err(err),
        }
    }

    pub(crate) async fn send_op_raw(&mut self, op: RequestOp) -> Result<ResponseBody, BridgeError> {
        if self.is_vcr_replay() {
            return self.replay_vcr_op(&op).await;
        }
        let req_id = self.alloc_req_id();
        let req = RequestEnvelope {
            id: req_id,
            op: op.clone(),
        };
        let mut line = encode_request(&req);
        if line.len() > MAX_REQUEST_LINE_BYTES {
            return Err(BridgeError::Protocol(format!(
                "encoded request ({} bytes) exceeds {MAX_REQUEST_LINE_BYTES} bytes",
                line.len()
            )));
        }
        line.push('\n');
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| BridgeError::Io(String::from("UDS stream not connected")))?;
        stream
            .write_all(line.as_bytes())
            .await
            .map_err(|err| BridgeError::Io(format!("UDS write failed: {err}")))?;
        stream
            .flush()
            .await
            .map_err(|err| BridgeError::Io(format!("UDS flush failed: {err}")))?;

        let raw_resp = self.read_next_line().await?;
        let env: ResponseEnvelope = decode_response(&raw_resp)
            .map_err(|err| BridgeError::Protocol(format!("invalid daemon response: {err}")))?;
        if env.id.is_some() && env.id != Some(req_id) {
            return Err(BridgeError::Protocol(format!(
                "response id mismatch: expected {req_id}, got {:?}",
                env.id
            )));
        }
        if let Some(session) = &mut self.vcr {
            session.record(&op, &raw_resp, &env.body);
        }
        Ok(env.body)
    }

    async fn replay_vcr_op(&mut self, op: &RequestOp) -> Result<ResponseBody, BridgeError> {
        let head_seq = self.projection.head_seq();
        let wait_ms = match op {
            RequestOp::PollDeltas { wait_ms, .. } => *wait_ms,
            _ => None,
        };
        let session = self
            .vcr
            .as_mut()
            .ok_or_else(|| BridgeError::Protocol(String::from("VCR replay session missing")))?;
        let (body, exhausted_poll) = session.replay_next(op, head_seq)?;
        if exhausted_poll && let Some(ms) = wait_ms {
            smol::Timer::after(Duration::from_millis(ms.min(50))).await;
        }
        Ok(body)
    }

    async fn read_next_line(&mut self) -> Result<String, BridgeError> {
        loop {
            if let Some(line) = self.pending_lines.pop_front() {
                return Ok(line);
            }
            let mut buf = [0u8; 8192];
            let stream = self
                .stream
                .as_mut()
                .ok_or_else(|| BridgeError::Io(String::from("UDS stream not connected")))?;
            let n = stream
                .read(&mut buf)
                .await
                .map_err(|err| BridgeError::Io(format!("UDS read failed: {err}")))?;
            if n == 0 {
                return Err(BridgeError::Io(String::from(
                    "daemon UDS connection closed",
                )));
            }
            let lines = self
                .reader
                .push_chunk(&buf[..n])
                .map_err(|err| BridgeError::Protocol(err.to_string()))?;
            self.pending_lines.extend(lines);
        }
    }
}
