//! Scripted `hexcore-protocol` v1 connection handler for [`super::MockHexCoreDaemon`].

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hexcore_protocol::{
    ControlCommand, ErrorCode, EventPayload, Lane, ModelInfo, PROTOCOL_MAJOR, PROTOCOL_MINOR,
    RequestOp, ResponseBody, ResponseEnvelope, ResponseResult, SequencedEvent, SessionInfo,
    SoftInterruptSource, SubmissionKind, TurnLifecycleStatus, WireError, WireErrorKind,
    decode_request, encode_response,
};

use super::{MockDaemonState, TEST_EPOCH};

pub(super) fn handle_client(
    mut stream: UnixStream,
    state: Arc<Mutex<MockDaemonState>>,
    stop: Arc<AtomicBool>,
    conn_num: u64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut client_id = format!("client-{conn_num}");
    let mut hello_done = false;
    let mut accepted_seq = 10u64;

    while !stop.load(Ordering::Acquire) {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => break,
        }
        let req = match decode_request(line.trim_end_matches(['\r', '\n'])) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = ResponseEnvelope {
                    id: e.id,
                    body: ResponseBody::Err(WireError {
                        detail: Some(e.detail),
                        kind: match e.code {
                            ErrorCode::BadJson => WireErrorKind::BadJson,
                            _ => WireErrorKind::BadRequest,
                        },
                    }),
                };
                let _ = writeln!(stream, "{}", encode_response(&err_resp));
                let _ = stream.flush();
                continue;
            }
        };

        let resp = if !hello_done {
            match req.op {
                RequestOp::Hello { client_kind, .. } => {
                    hello_done = true;
                    client_id = format!("{client_kind}-{conn_num}");
                    let st = state.lock().expect("lock state");
                    let head = st.events.last().map_or(0, |e| e.seq);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Hello {
                            client_id: client_id.clone(),
                            server_major: PROTOCOL_MAJOR,
                            server_minor: PROTOCOL_MINOR,
                            stream_epoch: String::from(TEST_EPOCH),
                            server_caps: vec![String::from("soft_interrupt")],
                            active_work_item_id: 1,
                            head_seq: BTreeMap::from([(1u128, head)]),
                        }),
                    }
                }
                _ => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Err(WireError {
                        detail: Some(String::from("hello required")),
                        kind: WireErrorKind::BadRequest,
                    }),
                },
            }
        } else {
            let mut st = state.lock().expect("lock state");
            match req.op {
                RequestOp::Snapshot { work_item_id } => {
                    st.snapshot_count = st.snapshot_count.saturating_add(1);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Snapshot {
                            snapshot_seq: st.events.last().map_or(0, |e| e.seq),
                            stream_epoch: String::from(TEST_EPOCH),
                            work_item_id,
                            turn_status: if st.parked.is_some() {
                                TurnLifecycleStatus::Parked
                            } else {
                                TurnLifecycleStatus::Idle
                            },
                            active_head: None,
                            visible_records: Vec::new(),
                            in_flight: None,
                            parked: st.parked.clone(),
                        }),
                    }
                }
                RequestOp::ListSessions => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::ListSessions {
                        sessions: st.sessions.clone(),
                    }),
                },
                RequestOp::ListModels => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::ListModels {
                        models: vec![
                            ModelInfo {
                                model_id: String::from("model-alpha"),
                                display_name: String::from("Model Alpha"),
                                context_window: 262_144,
                            },
                            ModelInfo {
                                model_id: String::from("model-beta"),
                                display_name: String::from("Model Beta"),
                                context_window: 131_072,
                            },
                        ],
                        active_model_id: String::from("model-alpha"),
                    }),
                },
                RequestOp::SessionInfo { work_item_id } => {
                    match st.sessions.iter().find(|s| s.work_item_id == work_item_id) {
                        Some(s) => ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::SessionInfo {
                                session: s.clone(),
                            }),
                        },
                        None => ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(String::from("unknown session")),
                                kind: WireErrorKind::UnknownWorkItem,
                            }),
                        },
                    }
                }
                RequestOp::PollDeltas {
                    work_item_id,
                    since_seq,
                    max_batch,
                    ..
                } => {
                    let active_wid = st
                        .sessions
                        .iter()
                        .find(|s| s.active)
                        .map_or(1, |s| s.work_item_id);
                    if work_item_id != active_wid {
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(String::from("work_item is not active")),
                                kind: WireErrorKind::InactiveWorkItem {
                                    active_work_item_id: active_wid,
                                },
                            }),
                        }
                    } else {
                        let head = st.events.last().map_or(0, |e| e.seq);
                        let cap = (max_batch as usize).clamp(1, 256);
                        let events = st
                            .events
                            .iter()
                            .filter(|e| e.seq > since_seq)
                            .take(cap)
                            .cloned()
                            .collect();
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::PollDeltasEvents {
                                head_seq: head,
                                events,
                            }),
                        }
                    }
                }
                RequestOp::Submit { submission } => match submission.kind {
                    SubmissionKind::ResolvePark { expected_seq, .. } => match &st.parked {
                        Some(p) if p.seq == expected_seq => {
                            st.parked = None;
                            st.resolve_winners.push((client_id.clone(), expected_seq));
                            accepted_seq += 1;
                            ResponseEnvelope {
                                id: Some(req.id),
                                body: ResponseBody::Ok(ResponseResult::Submit {
                                    request_id: submission.request_id,
                                    accepted_seq,
                                    lane: Lane::Control,
                                }),
                            }
                        }
                        Some(p) => ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(String::from("stale park sequence")),
                                kind: WireErrorKind::StalePark {
                                    current_park_seq: Some(p.seq),
                                },
                            }),
                        },
                        None => ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(String::from("not parked")),
                                kind: WireErrorKind::NotParked,
                            }),
                        },
                    },
                    SubmissionKind::Steer { text } => {
                        let seq = st.next_seq;
                        st.next_seq += 1;
                        st.steers.push((client_id.clone(), text.clone()));
                        st.events.push(SequencedEvent {
                            seq,
                            work_item_id: 1,
                            payload: EventPayload::SoftInterrupt {
                                source: SoftInterruptSource::UserSteer,
                                client_id: Some(client_id.clone()),
                                note: text,
                            },
                        });
                        accepted_seq += 1;
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq,
                                lane: Lane::Steer,
                            }),
                        }
                    }
                    SubmissionKind::AbortTurn { .. } => {
                        st.abort_seen = true;
                        accepted_seq += 1;
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq,
                                lane: Lane::Immediate,
                            }),
                        }
                    }
                    SubmissionKind::Control {
                        command: ControlCommand::SessionNew { name },
                    } => {
                        let clean = sanitize_slug(&name);
                        if let Some(pos) = st.sessions.iter().position(|s| s.name == clean) {
                            for (idx, s) in st.sessions.iter_mut().enumerate() {
                                s.active = idx == pos;
                            }
                        } else {
                            let new_id = st.next_wid;
                            st.next_wid += 1;
                            for s in &mut st.sessions {
                                s.active = false;
                            }
                            st.sessions.insert(
                                0,
                                SessionInfo {
                                    work_item_id: new_id,
                                    name: clean,
                                    model_id: String::from("model-alpha"),
                                    active: true,
                                    turn_status: TurnLifecycleStatus::Idle,
                                    created_ms: 1_700_000_000_000,
                                    last_activity_ms: 1_700_000_000_000,
                                    parked_seq: None,
                                },
                            );
                        }
                        accepted_seq += 1;
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq,
                                lane: Lane::Control,
                            }),
                        }
                    }
                    SubmissionKind::Control {
                        command: ControlCommand::SessionSwitch { name },
                    } => {
                        if let Some(pos) = st.sessions.iter().position(|s| s.name == name) {
                            for (idx, s) in st.sessions.iter_mut().enumerate() {
                                s.active = idx == pos;
                            }
                        }
                        accepted_seq += 1;
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq,
                                lane: Lane::Control,
                            }),
                        }
                    }
                    _ => {
                        accepted_seq += 1;
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq,
                                lane: Lane::Immediate,
                            }),
                        }
                    }
                },
                _ => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Err(WireError {
                        detail: Some(String::from("unsupported op")),
                        kind: WireErrorKind::UnknownOp,
                    }),
                },
            }
        };

        let wire = encode_response(&resp);
        if writeln!(stream, "{wire}").is_err() || stream.flush().is_err() {
            break;
        }
    }
}

fn sanitize_slug(raw: &str) -> String {
    let slug: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    if slug.is_empty() {
        String::from("session")
    } else {
        slug
    }
}
