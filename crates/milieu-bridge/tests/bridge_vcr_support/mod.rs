//! In-test scripted `hexcore-protocol` UDS mock daemon for standalone Milieu CI.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hexcore_protocol::{
    ErrorCode, EventPayload, InFlightTurn, Lane, PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestOp,
    ResponseBody, ResponseEnvelope, ResponseResult, SequencedEvent, SessionInfo, SubmissionKind,
    TurnDoneStatus, TurnLifecycleStatus, TurnStopReason, VisibleRecord, VisibleRecordKind,
    WireError, WireErrorKind, decode_request, encode_response,
};

pub struct MockDaemonState {
    pub stream_epoch: String,
    pub active_work_item_id: u128,
    pub events: Vec<SequencedEvent>,
    pub visible_records: Vec<VisibleRecord>,
    pub snapshot_seq: u64,
    pub turn_status: TurnLifecycleStatus,
    pub parked: Option<SequencedEvent>,
    pub force_snapshot_required: bool,
    pub drop_next_request: bool,
    pub abort_seen: bool,
    pub recorded_submissions: Vec<SubmissionKind>,
    pub recorded_req_ids: Vec<u64>,
    pub recorded_submit_ids: Vec<u128>,
}

pub struct MockDaemon {
    pub sock_path: PathBuf,
    pub state: Arc<Mutex<MockDaemonState>>,
    stop: Arc<AtomicBool>,
    streams: Arc<Mutex<Vec<UnixStream>>>,
    handle: Option<JoinHandle<()>>,
}

impl MockDaemon {
    pub fn start(sock_path: PathBuf, state: Arc<Mutex<MockDaemonState>>) -> Self {
        let _ = std::fs::remove_file(&sock_path);
        if let Some(parent) = sock_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let listener = UnixListener::bind(&sock_path).expect("bind mock daemon UDS");
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let streams = Arc::new(Mutex::new(Vec::new()));
        let stop_bg = Arc::clone(&stop);
        let state_bg = Arc::clone(&state);
        let streams_bg = Arc::clone(&streams);
        let seq_gen = Arc::new(AtomicU64::new(1));

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Ok(cloned) = stream.try_clone() {
                            streams_bg.lock().expect("lock streams").push(cloned);
                        }
                        let st = Arc::clone(&state_bg);
                        let stop_c = Arc::clone(&stop_bg);
                        let cid_n = seq_gen.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || handle_client(stream, st, stop_c, cid_n));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            sock_path,
            state,
            stop,
            streams,
            handle: Some(handle),
        }
    }

    pub fn kill_and_drop(mut self) {
        self.stop.store(true, Ordering::Release);
        for s in self.streams.lock().expect("lock streams").drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.sock_path);
    }
}

impl Drop for MockDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for s in self.streams.lock().expect("lock streams").drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn handle_client(
    mut stream: UnixStream,
    state: Arc<Mutex<MockDaemonState>>,
    stop: Arc<AtomicBool>,
    conn_num: u64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut hello_done = false;
    let mut accepted_seq = 0u64;

    while !stop.load(Ordering::Acquire) {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
            }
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
                            ErrorCode::UnsupportedVersion => WireErrorKind::UnsupportedVersion {
                                server_major: PROTOCOL_MAJOR,
                            },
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
                RequestOp::Hello { .. } => {
                    hello_done = true;
                    let mut st = state.lock().expect("lock state");
                    st.recorded_req_ids.push(req.id);
                    let active_wid = st.active_work_item_id;
                    let head = st
                        .events
                        .iter()
                        .rfind(|e| e.work_item_id == active_wid)
                        .map_or(st.snapshot_seq, |e| e.seq);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Hello {
                            client_id: format!("c-mock-{conn_num}"),
                            server_major: PROTOCOL_MAJOR,
                            server_minor: PROTOCOL_MINOR,
                            stream_epoch: st.stream_epoch.clone(),
                            server_caps: vec![String::from("soft_interrupt")],
                            active_work_item_id: active_wid,
                            head_seq: BTreeMap::from([(active_wid, head)]),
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
            st.recorded_req_ids.push(req.id);
            if st.drop_next_request {
                st.drop_next_request = false;
                let _ = stream.shutdown(Shutdown::Both);
                break;
            }
            match req.op {
                RequestOp::PollDeltas {
                    work_item_id,
                    since_seq,
                    stream_epoch,
                    max_batch,
                    ..
                } => {
                    if work_item_id != st.active_work_item_id {
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(format!(
                                    "work_item {work_item_id} inactive; active is {}",
                                    st.active_work_item_id
                                )),
                                kind: WireErrorKind::InactiveWorkItem {
                                    active_work_item_id: st.active_work_item_id,
                                },
                            }),
                        }
                    } else if stream_epoch != st.stream_epoch {
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(String::from("epoch mismatch")),
                                kind: WireErrorKind::StreamEpochChanged {
                                    stream_epoch: st.stream_epoch.clone(),
                                },
                            }),
                        }
                    } else if st.force_snapshot_required {
                        st.force_snapshot_required = false;
                        let head = st
                            .events
                            .iter()
                            .rfind(|e| e.work_item_id == work_item_id)
                            .map_or(st.snapshot_seq, |e| e.seq);
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::PollDeltasSnapshotRequired {
                                earliest_retained_seq: head.saturating_add(1),
                                head_seq: head,
                            }),
                        }
                    } else {
                        let head = st
                            .events
                            .iter()
                            .rfind(|e| e.work_item_id == work_item_id)
                            .map_or(st.snapshot_seq, |e| e.seq);
                        let cap = (max_batch as usize).clamp(1, 256);
                        let evs: Vec<SequencedEvent> = st
                            .events
                            .iter()
                            .filter(|e| e.work_item_id == work_item_id && e.seq > since_seq)
                            .take(cap)
                            .cloned()
                            .collect();
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(ResponseResult::PollDeltasEvents {
                                head_seq: head,
                                events: evs,
                            }),
                        }
                    }
                }
                RequestOp::Snapshot { work_item_id } => {
                    let in_flight = match st.turn_status {
                        TurnLifecycleStatus::Parked => {
                            let turn_id = st
                                .parked
                                .as_ref()
                                .and_then(|ev| match &ev.payload {
                                    EventPayload::TurnParked { turn_id, .. } => Some(*turn_id),
                                    _ => None,
                                })
                                .unwrap_or(10);
                            Some(InFlightTurn {
                                turn_id,
                                text: String::new(),
                                reasoning: None,
                            })
                        }
                        TurnLifecycleStatus::Active => Some(InFlightTurn {
                            turn_id: 10,
                            text: String::new(),
                            reasoning: None,
                        }),
                        TurnLifecycleStatus::Idle
                        | TurnLifecycleStatus::Sealed
                        | TurnLifecycleStatus::Interrupted => None,
                    };
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Snapshot {
                            snapshot_seq: st.snapshot_seq,
                            stream_epoch: st.stream_epoch.clone(),
                            work_item_id,
                            turn_status: st.turn_status,
                            active_head: st.visible_records.last().map(|r| r.seq),
                            visible_records: st.visible_records.clone(),
                            in_flight,
                            parked: st.parked.clone(),
                        }),
                    }
                }
                RequestOp::ListSessions => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::ListSessions {
                        sessions: vec![SessionInfo {
                            work_item_id: 1,
                            name: String::from("1"),
                            model_id: String::from("mock-model"),
                            active: true,
                            turn_status: st.turn_status,
                            created_ms: 1,
                            last_activity_ms: 2,
                            parked_seq: st.parked.as_ref().map(|p| p.seq),
                        }],
                    }),
                },
                RequestOp::Submit { submission } => {
                    accepted_seq += 1;
                    st.recorded_submit_ids.push(submission.request_id);
                    let lane = match &submission.kind {
                        SubmissionKind::Steer { .. } => Lane::Steer,
                        SubmissionKind::Followup { .. } => Lane::Followup,
                        SubmissionKind::Control { .. } | SubmissionKind::ResolvePark { .. } => {
                            Lane::Control
                        }
                        SubmissionKind::AbortTurn { .. } => {
                            st.abort_seen = true;
                            Lane::Immediate
                        }
                        _ => Lane::Immediate,
                    };
                    st.recorded_submissions.push(submission.kind);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Submit {
                            request_id: submission.request_id,
                            accepted_seq,
                            lane,
                        }),
                    }
                }
                _ => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Err(WireError {
                        detail: Some(String::from("unsupported in mock")),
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

pub fn sample_initial_state(epoch: &str) -> Arc<Mutex<MockDaemonState>> {
    Arc::new(Mutex::new(MockDaemonState {
        stream_epoch: epoch.to_owned(),
        active_work_item_id: 1,
        events: vec![
            SequencedEvent {
                seq: 1,
                work_item_id: 1,
                payload: EventPayload::TurnStarted { turn_id: 10 },
            },
            SequencedEvent {
                seq: 2,
                work_item_id: 1,
                payload: EventPayload::TextDelta {
                    turn_id: 10,
                    delta: String::from("hello "),
                },
            },
        ],
        visible_records: vec![VisibleRecord {
            id: 1,
            seq: 1,
            parent_id: None,
            turn_id: Some(10),
            payload: VisibleRecordKind::UserMessage {
                content: String::from("hi"),
            },
        }],
        snapshot_seq: 0,
        turn_status: TurnLifecycleStatus::Active,
        parked: None,
        force_snapshot_required: false,
        drop_next_request: false,
        abort_seen: false,
        recorded_submissions: Vec::new(),
        recorded_req_ids: Vec::new(),
        recorded_submit_ids: Vec::new(),
    }))
}

pub fn sample_restarted_state(epoch: &str) -> Arc<Mutex<MockDaemonState>> {
    Arc::new(Mutex::new(MockDaemonState {
        stream_epoch: epoch.to_owned(),
        active_work_item_id: 1,
        events: vec![
            SequencedEvent {
                seq: 1,
                work_item_id: 1,
                payload: EventPayload::TurnStarted { turn_id: 10 },
            },
            SequencedEvent {
                seq: 2,
                work_item_id: 1,
                payload: EventPayload::TextDelta {
                    turn_id: 10,
                    delta: String::from("hello "),
                },
            },
            SequencedEvent {
                seq: 3,
                work_item_id: 1,
                payload: EventPayload::TextDelta {
                    turn_id: 10,
                    delta: String::from("world"),
                },
            },
            SequencedEvent {
                seq: 4,
                work_item_id: 1,
                payload: EventPayload::TurnDone {
                    turn_id: 10,
                    success: true,
                    stop_reason: TurnStopReason::Completed,
                    pending_soft_interrupts: 0,
                    status: TurnDoneStatus::Sealed,
                },
            },
        ],
        visible_records: vec![VisibleRecord {
            id: 1,
            seq: 1,
            parent_id: None,
            turn_id: Some(10),
            payload: VisibleRecordKind::UserMessage {
                content: String::from("hi"),
            },
        }],
        snapshot_seq: 2,
        turn_status: TurnLifecycleStatus::Sealed,
        parked: None,
        force_snapshot_required: false,
        drop_next_request: false,
        abort_seen: false,
        recorded_submissions: Vec::new(),
        recorded_req_ids: Vec::new(),
        recorded_submit_ids: Vec::new(),
    }))
}

pub fn short_test_root(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let base = if Path::new("/data/tmp").is_dir() {
        PathBuf::from("/data/tmp")
    } else {
        std::env::temp_dir()
    };
    let dir = base.join(format!("ml-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create short test root");
    dir
}
