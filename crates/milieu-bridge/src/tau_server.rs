//! Tau JSON-lines request handler and async stream server for [`HexCoreBridge`].

use std::collections::VecDeque;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::time::Duration;

use hexcore_protocol::{
    ControlCommand, EventPayload, RequestOp, ResponseResult, SequencedEvent, SubmissionKind,
};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_REQUEST_BYTES, TauQueryKind, TranslatedTauRequest,
    encode_tau_error, encode_tau_messages_snapshot, encode_tau_ok, parse_tau_request,
    translate_hexcore_event_to_tau, translate_tau_request,
};
use serde::Serialize;
use smol::Async;
use smol::future;
use smol::io::{AsyncReadExt, AsyncWriteExt};

use crate::client::HexCoreBridge;
use crate::error::BridgeError;

#[derive(Serialize)]
struct TauSessionsEnvelope {
    #[serde(rename = "type")]
    kind: &'static str,
    sessions: Vec<TauSessionEntry>,
}

#[derive(Serialize)]
struct TauSessionEntry {
    work_item_id: String,
    name: String,
    model_id: String,
    active: bool,
    turn_status: &'static str,
    created_ms: u64,
    last_activity_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    parked_seq: Option<u64>,
}

#[derive(Serialize)]
struct TauSessionInfoEnvelope {
    #[serde(rename = "type")]
    kind: &'static str,
    session: TauSessionEntry,
}

#[derive(Serialize)]
struct TauModelsEnvelope {
    #[serde(rename = "type")]
    kind: &'static str,
    active_model_id: String,
    models: Vec<TauModelEntry>,
}

#[derive(Serialize)]
struct TauModelEntry {
    model_id: String,
    display_name: String,
    context_window: u64,
}

pub(crate) async fn handle_tau_line_inner(bridge: &mut HexCoreBridge, line: &str) -> Vec<String> {
    if let Some(target) = parse_switch_session_target(line) {
        return handle_switch_session(bridge, &target).await;
    }
    let inbound = match parse_tau_request(line) {
        Ok(req) => req,
        Err(msg) => return vec![encode_tau_error(&msg)],
    };

    let session_seq = bridge.next_session_seq;
    let next_name = format!("session-{session_seq}");
    let active_turn_id = bridge.projection().active_turn_id();
    let translated = translate_tau_request(&inbound, active_turn_id, &next_name);

    match translated {
        TranslatedTauRequest::Reject { message } => vec![encode_tau_error(&message)],
        TranslatedTauRequest::Submit(kind) => {
            if matches!(inbound, milieu_core::TauInbound::CreateSession) {
                bridge.next_session_seq = bridge.next_session_seq.saturating_add(1);
            }
            let req_id = u128::from(bridge.alloc_req_id());
            match bridge.submit_kind(req_id, kind).await {
                Ok(_) => vec![encode_tau_ok()],
                Err(err) => vec![encode_tau_error(&err.to_string())],
            }
        }
        TranslatedTauRequest::Query(query) => handle_tau_query(bridge, query).await,
    }
}

async fn handle_tau_query(bridge: &mut HexCoreBridge, query: TauQueryKind) -> Vec<String> {
    match query {
        TauQueryKind::GetMessages => snapshot_tau_frames(bridge, false),
        TauQueryKind::Subscribe => snapshot_tau_frames(bridge, true),
        TauQueryKind::ListSessions => match bridge.send_op(RequestOp::ListSessions).await {
            Ok(ResponseResult::ListSessions { sessions }) => {
                let env = TauSessionsEnvelope {
                    kind: "sessions",
                    sessions: sessions.into_iter().map(to_session_entry).collect(),
                };
                serialize_tau_json(&env)
            }
            Ok(other) => vec![encode_tau_error(&format!(
                "unexpected list_sessions result: {other:?}"
            ))],
            Err(err) => vec![encode_tau_error(&err.to_string())],
        },
        TauQueryKind::GetSessionInfo => {
            let wid = bridge.active_work_item_id();
            match bridge
                .send_op(RequestOp::SessionInfo { work_item_id: wid })
                .await
            {
                Ok(ResponseResult::SessionInfo { session }) => {
                    let env = TauSessionInfoEnvelope {
                        kind: "session_info",
                        session: to_session_entry(session),
                    };
                    serialize_tau_json(&env)
                }
                Ok(other) => vec![encode_tau_error(&format!(
                    "unexpected session_info result: {other:?}"
                ))],
                Err(err) => vec![encode_tau_error(&err.to_string())],
            }
        }
        TauQueryKind::ListModels => match bridge.send_op(RequestOp::ListModels).await {
            Ok(ResponseResult::ListModels {
                models,
                active_model_id,
            }) => {
                let env = TauModelsEnvelope {
                    kind: "models",
                    active_model_id,
                    models: models
                        .into_iter()
                        .map(|m| TauModelEntry {
                            model_id: m.model_id,
                            display_name: m.display_name,
                            context_window: m.context_window,
                        })
                        .collect(),
                };
                serialize_tau_json(&env)
            }
            Ok(other) => vec![encode_tau_error(&format!(
                "unexpected list_models result: {other:?}"
            ))],
            Err(err) => vec![encode_tau_error(&err.to_string())],
        },
    }
}

pub(crate) async fn serve_tau_stream_inner(
    bridge: &mut HexCoreBridge,
    stream: StdUnixStream,
) -> Result<(), BridgeError> {
    let mut async_stream = Async::new(stream)
        .map_err(|err| BridgeError::Io(format!("async Tau stream wrap failed: {err}")))?;
    let mut reader = BoundedJsonlReader::new(DEFAULT_MAX_REQUEST_BYTES, false);
    let mut pending_in: VecDeque<String> = VecDeque::new();
    let mut read_buf = [0u8; 8192];

    enum LoopWake {
        Read(std::io::Result<usize>),
        PollTick,
    }

    loop {
        while let Some(line) = pending_in.pop_front() {
            if line.trim().is_empty() {
                continue;
            }
            let replies = bridge.handle_tau_line(&line).await;
            write_tau_lines(&mut async_stream, &replies).await?;
        }

        let wake = future::or(
            async { LoopWake::Read(async_stream.read(&mut read_buf).await) },
            async {
                smol::Timer::after(Duration::from_millis(25)).await;
                LoopWake::PollTick
            },
        )
        .await;

        match wake {
            LoopWake::Read(Ok(0)) => {
                if let Err(err) = reader.finish() {
                    let msg = encode_tau_error(&err.to_string());
                    if let Err(_err) = write_tau_lines(&mut async_stream, &[msg]).await {}
                }
                return Ok(());
            }
            LoopWake::Read(Ok(n)) => match reader.push_chunk(&read_buf[..n]) {
                Ok(lines) => pending_in.extend(lines),
                Err(err) => {
                    let msg = encode_tau_error(&err.to_string());
                    write_tau_lines(&mut async_stream, &[msg]).await?;
                    return Err(BridgeError::Protocol(err.to_string()));
                }
            },
            LoopWake::Read(Err(err)) => {
                return Err(BridgeError::Io(format!("Tau stream read failed: {err}")));
            }
            LoopWake::PollTick => {
                let frames = bridge.poll_tau_frames(64, Some(10)).await?;
                if !frames.is_empty() {
                    write_tau_lines(&mut async_stream, &frames).await?;
                }
            }
        }
    }
}

async fn write_tau_lines(
    stream: &mut Async<StdUnixStream>,
    lines: &[String],
) -> Result<(), BridgeError> {
    for line in lines {
        let mut framed = String::with_capacity(line.len() + 1);
        framed.push_str(line);
        framed.push('\n');
        stream
            .write_all(framed.as_bytes())
            .await
            .map_err(|err| BridgeError::Io(format!("Tau stream write failed: {err}")))?;
    }
    if !lines.is_empty() {
        stream
            .flush()
            .await
            .map_err(|err| BridgeError::Io(format!("Tau stream flush failed: {err}")))?;
    }
    Ok(())
}

fn to_session_entry(s: hexcore_protocol::SessionInfo) -> TauSessionEntry {
    TauSessionEntry {
        work_item_id: s.work_item_id.to_string(),
        name: s.name,
        model_id: s.model_id,
        active: s.active,
        turn_status: s.turn_status.as_str(),
        created_ms: s.created_ms,
        last_activity_ms: s.last_activity_ms,
        parked_seq: s.parked_seq,
    }
}

fn serialize_tau_json<T: Serialize>(val: &T) -> Vec<String> {
    match serde_json::to_string(val) {
        Ok(s) => vec![s],
        Err(err) => vec![encode_tau_error(&format!("Tau JSON encode failed: {err}"))],
    }
}

fn snapshot_tau_frames(bridge: &HexCoreBridge, include_ok: bool) -> Vec<String> {
    let mut frames = Vec::new();
    if include_ok {
        frames.push(encode_tau_ok());
    }
    frames.push(encode_tau_messages_snapshot(bridge.projection()));
    frames.extend(parked_approval_tau_frames(bridge));
    frames
}

pub(crate) fn parked_approval_tau_frames(bridge: &HexCoreBridge) -> Vec<String> {
    let Some(parked) = bridge.projection().parked() else {
        return Vec::new();
    };
    let ev = SequencedEvent {
        seq: parked.seq,
        work_item_id: bridge.active_work_item_id(),
        payload: EventPayload::TurnParked {
            turn_id: parked.turn_id,
            reason_summary: parked.reason_summary.clone(),
            expires_ms: parked.expires_ms,
            approval: parked.approval.clone(),
        },
    };
    translate_hexcore_event_to_tau(&ev, bridge.projection())
}

fn parse_switch_session_target(line: &str) -> Option<String> {
    let doc = serde_json::from_str::<serde_json::Value>(line).ok()?;
    let obj = doc.as_object()?;
    if obj.get("type")?.as_str()? != "switch_session" {
        return None;
    }
    for key in ["name", "session_id", "work_item_id"] {
        if let Some(val) = obj.get(key).and_then(serde_json::Value::as_str)
            && !val.trim().is_empty()
        {
            return Some(val.trim().to_owned());
        }
    }
    Some(String::new())
}

async fn handle_switch_session(bridge: &mut HexCoreBridge, target: &str) -> Vec<String> {
    if target.is_empty() {
        return vec![encode_tau_error(
            "switch_session requires `name`, `session_id`, or `work_item_id`",
        )];
    }
    let (session_name, target_wid) = match bridge.send_op(RequestOp::ListSessions).await {
        Ok(ResponseResult::ListSessions { sessions }) => {
            if let Some(found) = sessions
                .into_iter()
                .find(|s| s.name == target || s.work_item_id.to_string() == target)
            {
                (found.name, Some(found.work_item_id))
            } else {
                return vec![encode_tau_error(&format!(
                    "unknown HexCore session `{target}`"
                ))];
            }
        }
        Ok(_) => (target.to_owned(), None),
        Err(BridgeError::Protocol(detail)) if detail.starts_with("unknown_op") => {
            (target.to_owned(), None)
        }
        Err(err) => return vec![encode_tau_error(&err.to_string())],
    };

    let req_id = u128::from(bridge.alloc_req_id());
    let kind = SubmissionKind::Control {
        command: ControlCommand::SessionSwitch { name: session_name },
    };
    if let Err(err) = bridge.submit_kind(req_id, kind).await {
        return vec![encode_tau_error(&err.to_string())];
    }

    if let Some(wid) = target_wid {
        bridge.active_work_item_id = wid;
        if let Err(err) = bridge.sync_snapshot().await {
            return vec![encode_tau_error(&err.to_string())];
        }
        return snapshot_tau_frames(bridge, true);
    }

    vec![encode_tau_ok()]
}
