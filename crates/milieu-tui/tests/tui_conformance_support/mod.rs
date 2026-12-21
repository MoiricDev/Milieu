//! Test support harness for `tui_conformance.rs` (`TestBackend` assertions + scripted UDS daemon).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{
    ControlCommand, ErrorCode, EventPayload, InFlightTurn, Lane, PROTOCOL_MAJOR, PROTOCOL_MINOR,
    RequestOp, ResponseBody, ResponseEnvelope, ResponseResult, SequencedEvent, SessionInfo,
    SubmissionKind, TurnDoneStatus, TurnLifecycleStatus, TurnStopReason, WireError, WireErrorKind,
    decode_request, encode_response,
};
use milieu_tui::MilieuApp;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Style;

pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub fn short(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let base = if Path::new("/data/tmp").is_dir() {
            PathBuf::from("/data/tmp")
        } else {
            std::env::temp_dir()
        };
        let path = base.join(format!("mtui-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create short test dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn key(code: KeyCode) -> TerminalEvent {
    TerminalEvent::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

pub fn render_buffer(app: &MilieuApp, width: u16, height: u16) -> Buffer {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("create test terminal");
    terminal.draw(|frame| app.draw(frame)).expect("draw frame");
    terminal.backend().buffer().clone()
}

pub fn buffer_text(buf: &Buffer) -> String {
    let area = buf.area();
    let mut out = String::new();
    for y in area.top()..area.bottom() {
        let mut row = String::new();
        for x in area.left()..area.right() {
            row.push_str(buf[(x, y)].symbol());
        }
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}

pub fn find_text_styles(buf: &Buffer, needle: &str) -> Vec<Vec<Style>> {
    let area = buf.area();
    let chars: Vec<char> = needle.chars().collect();
    let mut matches = Vec::new();
    if chars.is_empty() {
        return matches;
    }
    for y in area.top()..area.bottom() {
        let mut row_syms = Vec::new();
        let mut row_styles = Vec::new();
        for x in area.left()..area.right() {
            let cell = &buf[(x, y)];
            let ch = cell.symbol().chars().next().unwrap_or(' ');
            row_syms.push(ch);
            row_styles.push(cell.style());
        }
        if row_syms.len() < chars.len() {
            continue;
        }
        for start in 0..=row_syms.len() - chars.len() {
            if row_syms[start..start + chars.len()] == chars[..] {
                matches.push(row_styles[start..start + chars.len()].to_vec());
            }
        }
    }
    matches
}

pub struct MockDaemonState {
    pub active_work_item_id: u128,
    pub events: Vec<SequencedEvent>,
    pub next_seq: u64,
    pub next_turn_id: u64,
    pub parked: Option<SequencedEvent>,
    pub parked_by_wid: BTreeMap<u128, SequencedEvent>,
    pub sessions: Vec<SessionInfo>,
    pub abort_seen: bool,
    pub recorded_submissions: Vec<SubmissionKind>,
    pub recorded_submit_ids: Vec<u128>,
    pub resolved_parks: Vec<(u128, u64, u64, bool)>,
}

pub struct ScriptedUdsDaemon {
    pub state: Arc<Mutex<MockDaemonState>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    sock_path: PathBuf,
}

impl ScriptedUdsDaemon {
    pub fn start(sock_path: PathBuf) -> Self {
        let _ = std::fs::remove_file(&sock_path);
        if let Some(parent) = sock_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let listener = UnixListener::bind(&sock_path).expect("bind mock daemon UDS");
        listener.set_nonblocking(true).expect("nonblocking");

        let state = Arc::new(Mutex::new(MockDaemonState {
            active_work_item_id: 1,
            events: Vec::new(),
            next_seq: 1,
            next_turn_id: 1,
            parked: None,
            parked_by_wid: BTreeMap::new(),
            sessions: Vec::new(),
            abort_seen: false,
            recorded_submissions: Vec::new(),
            recorded_submit_ids: Vec::new(),
            resolved_parks: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let state_bg = Arc::clone(&state);
        let conn_seq = Arc::new(AtomicU64::new(1));

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let st = Arc::clone(&state_bg);
                        let stop_c = Arc::clone(&stop_bg);
                        let cid = conn_seq.fetch_add(1, Ordering::Relaxed);
                        thread::spawn(move || handle_client(stream, st, stop_c, cid));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            state,
            stop,
            handle: Some(handle),
            sock_path,
        }
    }
}

impl Drop for ScriptedUdsDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.sock_path);
    }
}

fn handle_client(
    mut stream: UnixStream,
    state: Arc<Mutex<MockDaemonState>>,
    stop: Arc<AtomicBool>,
    conn_num: u64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut hello_done = false;
    let mut accepted_seq = 0u64;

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
                RequestOp::Hello { .. } => {
                    hello_done = true;
                    let st = state.lock().expect("lock state");
                    let active_wid = st.active_work_item_id;
                    let head = st
                        .events
                        .iter()
                        .rfind(|e| e.work_item_id == active_wid)
                        .map_or(0, |e| e.seq);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Hello {
                            client_id: format!("tui-mock-{conn_num}"),
                            server_major: PROTOCOL_MAJOR,
                            server_minor: PROTOCOL_MINOR,
                            stream_epoch: String::from("0123456789abcdef0123456789abcdef"),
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
            match req.op {
                RequestOp::Snapshot { work_item_id } => {
                    let parked = st
                        .parked_by_wid
                        .get(&work_item_id)
                        .cloned()
                        .or_else(|| st.parked.clone());
                    let in_flight = parked.as_ref().and_then(|ev| match &ev.payload {
                        EventPayload::TurnParked { turn_id, .. } => Some(InFlightTurn {
                            turn_id: *turn_id,
                            text: String::new(),
                            reasoning: None,
                        }),
                        _ => None,
                    });
                    let snap_seq = parked
                        .as_ref()
                        .map(|p| p.seq)
                        .into_iter()
                        .chain(
                            st.events
                                .iter()
                                .filter(|e| e.work_item_id == work_item_id)
                                .map(|e| e.seq),
                        )
                        .max()
                        .unwrap_or(0);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Snapshot {
                            snapshot_seq: snap_seq,
                            stream_epoch: String::from("0123456789abcdef0123456789abcdef"),
                            work_item_id,
                            turn_status: if parked.is_some() {
                                TurnLifecycleStatus::Parked
                            } else {
                                TurnLifecycleStatus::Idle
                            },
                            active_head: None,
                            visible_records: Vec::new(),
                            in_flight,
                            parked,
                        }),
                    }
                }
                RequestOp::ListSessions => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::ListSessions {
                        sessions: st.sessions.clone(),
                    }),
                },
                RequestOp::PollDeltas {
                    work_item_id,
                    since_seq,
                    max_batch,
                    ..
                } => {
                    if work_item_id != st.active_work_item_id {
                        ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Err(WireError {
                                detail: Some(format!("work item {work_item_id} inactive")),
                                kind: WireErrorKind::InactiveWorkItem {
                                    active_work_item_id: st.active_work_item_id,
                                },
                            }),
                        }
                    } else {
                        let head = st
                            .events
                            .iter()
                            .rfind(|e| e.work_item_id == work_item_id)
                            .map_or(0, |e| e.seq);
                        let cap = (max_batch as usize).clamp(1, 256);
                        let events = st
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
                                events,
                            }),
                        }
                    }
                }
                RequestOp::Submit { submission } => {
                    accepted_seq += 1;
                    st.recorded_submit_ids.push(submission.request_id);
                    let wid = submission.work_item_id;
                    let lane = match &submission.kind {
                        SubmissionKind::Steer { .. } => Lane::Steer,
                        SubmissionKind::AbortTurn { .. } => {
                            st.abort_seen = true;
                            Lane::Immediate
                        }
                        SubmissionKind::Control {
                            command: ControlCommand::SessionSwitch { name },
                        } => {
                            if let Some(target_wid) = st
                                .sessions
                                .iter()
                                .find(|s| s.name == *name || s.work_item_id.to_string() == *name)
                                .map(|s| s.work_item_id)
                            {
                                st.active_work_item_id = target_wid;
                                for s in &mut st.sessions {
                                    s.active = s.work_item_id == target_wid;
                                }
                            }
                            Lane::Control
                        }
                        SubmissionKind::ResolvePark {
                            turn_id,
                            expected_seq,
                            approved,
                            ..
                        } => {
                            st.resolved_parks
                                .push((wid, *turn_id, *expected_seq, *approved));
                            st.parked_by_wid.remove(&wid);
                            if st.parked.as_ref().is_some_and(|p| p.work_item_id == wid) {
                                st.parked = None;
                            }
                            Lane::Control
                        }
                        SubmissionKind::NewTurn { text, .. } => {
                            let turn_id = st.next_turn_id;
                            st.next_turn_id += 1;
                            let reply = format!("bridge-echo:{text}");
                            let s1 = st.next_seq;
                            st.next_seq += 3;
                            st.events.push(SequencedEvent {
                                seq: s1,
                                work_item_id: wid,
                                payload: EventPayload::TurnStarted { turn_id },
                            });
                            st.events.push(SequencedEvent {
                                seq: s1 + 1,
                                work_item_id: wid,
                                payload: EventPayload::TextDelta {
                                    turn_id,
                                    delta: reply,
                                },
                            });
                            st.events.push(SequencedEvent {
                                seq: s1 + 2,
                                work_item_id: wid,
                                payload: EventPayload::TurnDone {
                                    turn_id,
                                    success: true,
                                    stop_reason: TurnStopReason::Completed,
                                    pending_soft_interrupts: 0,
                                    status: TurnDoneStatus::Sealed,
                                },
                            });
                            Lane::Immediate
                        }
                        _ => Lane::Control,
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
