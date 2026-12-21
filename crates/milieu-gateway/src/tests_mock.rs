use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use hexcore_protocol::{
    ApprovalPayload, EventPayload, Lane, PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestOp, ResponseBody,
    ResponseEnvelope, ResponseResult, SequencedEvent, SoftInterruptSource, SubmissionKind,
    TurnLifecycleStatus, WireError, WireErrorKind, confirm_prompt_digest_hex, decode_request,
    encode_response,
};

const TEST_EPOCH: &str = "0123456789abcdef0123456789abcdef";

pub(crate) struct MockState {
    pub(crate) events: Vec<SequencedEvent>,
    pub(crate) parked: Option<SequencedEvent>,
    pub(crate) abort_seen: bool,
    pub(crate) steers: Vec<(String, String)>,
}

pub(crate) struct MockDaemon {
    pub(crate) state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockDaemon {
    pub(crate) fn start(sock: PathBuf, parked: bool) -> Self {
        if sock.exists() {
            std::fs::remove_file(&sock).unwrap();
        }
        let listener = UnixListener::bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut events = Vec::new();
        let mut parked_ev = None;
        if parked {
            let args = r#"{"path":"src/lib.rs"}"#;
            let prompt = "Apply edit?";
            let digest = confirm_prompt_digest_hex("r1", "patch_apply", args, prompt);
            let ev = SequencedEvent {
                seq: 5,
                work_item_id: 1,
                payload: EventPayload::TurnParked {
                    turn_id: 1,
                    reason_summary: String::from("patch confirmation"),
                    expires_ms: None,
                    approval: ApprovalPayload {
                        tool_name: String::from("patch_apply"),
                        rule_id: String::from("r1"),
                        canonical_args_json: String::from(args),
                        confirm_prompt: String::from(prompt),
                        target_path: Some(String::from("src/lib.rs")),
                        unified_diff: Some(String::from("+ok")),
                        command_preview: None,
                        digest,
                    },
                },
            };
            events.push(ev.clone());
            parked_ev = Some(ev);
        }
        let state = Arc::new(Mutex::new(MockState {
            events,
            parked: parked_ev,
            abort_seen: false,
            steers: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let st_c = Arc::clone(&state);
        let stop_c = Arc::clone(&stop);
        let cid_seq = Arc::new(AtomicU64::new(1));
        let handle = thread::spawn(move || {
            while !stop_c.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let st = Arc::clone(&st_c);
                        let stop_i = Arc::clone(&stop_c);
                        let cid = cid_seq.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || serve_mock_client(stream, st, stop_i, cid));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Self {
            state,
            stop,
            handle: Some(handle),
        }
    }
}

fn serve_mock_client(
    mut stream: std::os::unix::net::UnixStream,
    st: Arc<Mutex<MockState>>,
    stop_i: Arc<AtomicBool>,
    cid: u64,
) {
    stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let mut r = BufReader::new(stream.try_clone().unwrap());
    let mut client_id = format!("c-{cid}");
    let mut seq = 10u64;
    while !stop_i.load(Ordering::Acquire) {
        let mut line = String::new();
        match r.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => continue,
        }
        let req = decode_request(line.trim_end()).unwrap();
        let mut s = st.lock().unwrap();
        let resp = match req.op {
            RequestOp::Hello { client_kind, .. } => {
                client_id = format!("{client_kind}-{cid}");
                ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::Hello {
                        client_id: client_id.clone(),
                        server_major: PROTOCOL_MAJOR,
                        server_minor: PROTOCOL_MINOR,
                        stream_epoch: String::from(TEST_EPOCH),
                        server_caps: vec![String::from("soft_interrupt")],
                        active_work_item_id: 1,
                        head_seq: BTreeMap::from([(1u128, 0)]),
                    }),
                }
            }
            RequestOp::Snapshot { work_item_id } => ResponseEnvelope {
                id: Some(req.id),
                body: ResponseBody::Ok(ResponseResult::Snapshot {
                    snapshot_seq: s.events.last().map_or(0, |e| e.seq),
                    stream_epoch: String::from(TEST_EPOCH),
                    work_item_id,
                    turn_status: if s.parked.is_some() {
                        TurnLifecycleStatus::Parked
                    } else {
                        TurnLifecycleStatus::Idle
                    },
                    active_head: None,
                    visible_records: Vec::new(),
                    in_flight: None,
                    parked: s.parked.clone(),
                }),
            },
            RequestOp::PollDeltas { since_seq, .. } => {
                let evs = s
                    .events
                    .iter()
                    .filter(|e| e.seq > since_seq)
                    .cloned()
                    .collect();
                ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::PollDeltasEvents {
                        head_seq: s.events.last().map_or(0, |e| e.seq),
                        events: evs,
                    }),
                }
            }
            RequestOp::Submit { submission } => match submission.kind {
                SubmissionKind::ResolvePark { expected_seq, .. } => {
                    if s.parked.as_ref().is_some_and(|p| p.seq == expected_seq) {
                        s.parked = None;
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq: 11,
                                lane: Lane::Control,
                            }),
                        }
                    } else {
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(String::from("not parked")),
                                kind: WireErrorKind::NotParked,
                            }),
                        }
                    }
                }
                SubmissionKind::Steer { text } => {
                    seq += 1;
                    s.steers.push((client_id.clone(), text.clone()));
                    s.events.push(SequencedEvent {
                        seq,
                        work_item_id: 1,
                        payload: EventPayload::SoftInterrupt {
                            source: SoftInterruptSource::UserSteer,
                            client_id: Some(client_id.clone()),
                            note: text,
                        },
                    });
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Submit {
                            request_id: submission.request_id,
                            accepted_seq: seq,
                            lane: Lane::Steer,
                        }),
                    }
                }
                SubmissionKind::AbortTurn { .. } => {
                    s.abort_seen = true;
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Submit {
                            request_id: submission.request_id,
                            accepted_seq: seq,
                            lane: Lane::Immediate,
                        }),
                    }
                }
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        if writeln!(stream, "{}", encode_response(&resp)).is_err() || stream.flush().is_err() {
            break;
        }
    }
}

impl Drop for MockDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take()
            && h.join().is_err()
        {
            eprintln!("mock daemon thread join error");
        }
    }
}
