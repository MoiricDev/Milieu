//! Low-level `smol` 2 UDS transport, handshake, reconnect, and wire framing helpers.

use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hexcore_protocol::{
    MAX_REQUEST_LINE_BYTES, PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestEnvelope, RequestOp,
    ResponseBody, ResponseEnvelope, ResponseResult, SequencedEvent, WireError, WireErrorKind,
    decode_response, encode_request,
};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, encode_tau_messages_snapshot,
    translate_hexcore_event_to_tau,
};
use smol::Async;
use smol::io::{AsyncReadExt, AsyncWriteExt};

use crate::client::HexCoreBridge;
use crate::error::BridgeError;
use crate::state_store::{CursorState, XdgStateStore};
use crate::tau_server::parked_approval_tau_frames;

const MAX_POLL_BATCH: u32 = 256;
const MAX_POLL_WAIT_MS: u64 = 25_000;

pub(crate) async fn connect_uds_async(path: &Path) -> Result<Async<StdUnixStream>, BridgeError> {
    let std_stream = StdUnixStream::connect(path)
        .map_err(|err| BridgeError::Io(format!("failed to connect `{}`: {err}", path.display())))?;
    Async::new(std_stream).map_err(|err| BridgeError::Io(format!("async UDS wrap failed: {err}")))
}

pub(crate) fn open_state_store(
    state_dir: &Option<PathBuf>,
) -> Result<Option<XdgStateStore>, BridgeError> {
    match state_dir {
        Some(dir) => XdgStateStore::open_dir(dir.clone()).map(Some),
        None => {
            if std::env::var_os("XDG_STATE_HOME").is_some() || std::env::var_os("HOME").is_some() {
                XdgStateStore::open_default().map(Some)
            } else {
                Ok(None)
            }
        }
    }
}

pub(crate) fn format_wire_error(err: &WireError) -> String {
    match &err.detail {
        Some(detail) => format!("{}: {detail}", err.code().as_str()),
        None => String::from(err.code().as_str()),
    }
}

impl HexCoreBridge {
    pub(crate) async fn poll_tau_frames(
        &mut self,
        max_batch: u32,
        wait_ms: Option<u64>,
    ) -> Result<Vec<String>, BridgeError> {
        let mut frames = Vec::new();
        let _events = self
            .poll_once_inner(max_batch, wait_ms, Some(&mut frames))
            .await?;
        Ok(frames)
    }

    pub(crate) async fn poll_once_inner(
        &mut self,
        max_batch: u32,
        wait_ms: Option<u64>,
        mut tau_out: Option<&mut Vec<String>>,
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
                    return self.apply_polled_events(events, tau_out);
                }
                Ok(ResponseBody::Ok(ResponseResult::PollDeltasSnapshotRequired { .. })) => {
                    self.sync_snapshot().await?;
                    if let Some(frames) = tau_out.as_deref_mut() {
                        frames.push(encode_tau_messages_snapshot(&self.projection));
                        frames.extend(parked_approval_tau_frames(self));
                    }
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
                        if let Some(frames) = tau_out.as_deref_mut() {
                            frames.push(encode_tau_messages_snapshot(&self.projection));
                            frames.extend(parked_approval_tau_frames(self));
                        }
                        continue;
                    }
                    return Err(BridgeError::Protocol(format_wire_error(&wire_err)));
                }
                Err(BridgeError::Io(detail)) if attempt == 0 => {
                    if self.reconnect_with_backoff().await.is_err() {
                        return Err(BridgeError::Io(detail));
                    }
                    if let Some(frames) = tau_out.as_deref_mut() {
                        frames.push(encode_tau_messages_snapshot(&self.projection));
                        frames.extend(parked_approval_tau_frames(self));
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
        mut tau_out: Option<&mut Vec<String>>,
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
                if let Some(frames) = tau_out.as_deref_mut() {
                    frames.extend(translate_hexcore_event_to_tau(&ev, &self.projection));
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
        let resp = self
            .send_op(RequestOp::Hello {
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

        let head = match head_seq.get(&active_work_item_id) {
            Some(&h) => h,
            None => 0,
        };
        self.client_id = client_id;
        self.stream_epoch = stream_epoch.clone();
        self.active_work_item_id = active_work_item_id;
        let _epoch_changed = self
            .projection
            .on_hello(&stream_epoch, active_work_item_id, head);
        self.sync_snapshot().await
    }

    pub(crate) async fn reconnect_with_backoff(&mut self) -> Result<(), BridgeError> {
        let backoffs = [50u64, 100, 200, 400, 800, 1600];
        for delay_ms in backoffs {
            smol::Timer::after(Duration::from_millis(delay_ms)).await;
            if let Ok(stream) = connect_uds_async(&self.cfg.socket_path).await {
                self.stream = stream;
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

    pub(crate) async fn send_op(&mut self, op: RequestOp) -> Result<ResponseResult, BridgeError> {
        match self.send_op_raw(op).await? {
            ResponseBody::Ok(res) => Ok(res),
            ResponseBody::Err(wire_err) => Err(BridgeError::Protocol(format_wire_error(&wire_err))),
        }
    }

    pub(crate) async fn send_op_raw(&mut self, op: RequestOp) -> Result<ResponseBody, BridgeError> {
        let req_id = self.alloc_req_id();
        let req = RequestEnvelope { id: req_id, op };
        let mut line = encode_request(&req);
        if line.len() > MAX_REQUEST_LINE_BYTES {
            return Err(BridgeError::Protocol(format!(
                "encoded request ({} bytes) exceeds {MAX_REQUEST_LINE_BYTES} bytes",
                line.len()
            )));
        }
        line.push('\n');
        self.stream
            .write_all(line.as_bytes())
            .await
            .map_err(|err| BridgeError::Io(format!("UDS write failed: {err}")))?;
        self.stream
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
        Ok(env.body)
    }

    async fn read_next_line(&mut self) -> Result<String, BridgeError> {
        loop {
            if let Some(line) = self.pending_lines.pop_front() {
                return Ok(line);
            }
            let mut buf = [0u8; 8192];
            let n = self
                .stream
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
