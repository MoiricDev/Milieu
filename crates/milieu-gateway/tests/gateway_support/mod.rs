//! Shared test support for `milieu-gateway` verifier suites:
//! scripted `hexcore-protocol` v1 UDS mock daemon, raw HTTP client, and temp directory guard.

mod mock_daemon;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hexcore_protocol::{
    ApprovalPayload, EventPayload, SequencedEvent, SessionInfo, TurnLifecycleStatus,
    confirm_prompt_digest_hex,
};
use mock_daemon::handle_client;

pub const TEST_EPOCH: &str = "0123456789abcdef0123456789abcdef";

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
        let path = base.join(format!("mgw-{tag}-{}-{n}", std::process::id()));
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

pub struct HttpReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpReply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let want = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(k, _)| k.to_ascii_lowercase() == want)
            .map(|(_, v)| v.as_str())
    }

    pub fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub fn send_http(addr: SocketAddr, raw_req: &str) -> HttpReply {
    let mut stream = TcpStream::connect(addr).expect("connect gateway HTTP");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    stream.write_all(raw_req.as_bytes()).expect("write HTTP");
    stream.flush().expect("flush HTTP");
    let _ = stream.shutdown(std::net::Shutdown::Write);
    read_http_reply(&mut stream)
}

pub fn read_http_reply(stream: &mut TcpStream) -> HttpReply {
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("valid HTTP header terminator");
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .expect("HTTP status code");
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    HttpReply {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

pub fn extract_session_cookie(reply: &HttpReply) -> String {
    let raw = reply.header("Set-Cookie").expect("Set-Cookie header");
    raw.split(';')
        .next()
        .expect("cookie value")
        .trim()
        .to_string()
}

pub struct MockDaemonState {
    pub events: Vec<SequencedEvent>,
    pub next_seq: u64,
    pub parked: Option<SequencedEvent>,
    pub abort_seen: bool,
    pub resolve_winners: Vec<(String, u64)>,
    pub steers: Vec<(String, String)>,
    pub sessions: Vec<SessionInfo>,
    pub next_wid: u128,
    pub snapshot_count: u64,
}

pub struct MockHexCoreDaemon {
    #[allow(dead_code)]
    pub state: Arc<Mutex<MockDaemonState>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    sock_path: PathBuf,
}

impl MockHexCoreDaemon {
    pub fn start(sock_path: PathBuf, with_parked: bool) -> Self {
        let _ = std::fs::remove_file(&sock_path);
        if let Some(p) = sock_path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let listener = UnixListener::bind(&sock_path).expect("bind mock daemon UDS");
        listener.set_nonblocking(true).expect("nonblocking");

        let mut events = Vec::new();
        let mut parked = None;
        let mut next_seq = 1u64;
        if with_parked {
            let args = r#"{"path":"src/lib.rs"}"#;
            let prompt = "Apply edit to src/lib.rs?";
            let digest = confirm_prompt_digest_hex("rule-fs", "patch_apply", args, prompt);
            let ev = SequencedEvent {
                seq: 5,
                work_item_id: 1,
                payload: EventPayload::TurnParked {
                    turn_id: 1,
                    reason_summary: String::from("patch confirmation"),
                    expires_ms: Some(1_900_000_000_000),
                    approval: ApprovalPayload {
                        rule_id: String::from("rule-fs"),
                        tool_name: String::from("patch_apply"),
                        canonical_args_json: String::from(args),
                        confirm_prompt: String::from(prompt),
                        target_path: Some(String::from("src/lib.rs")),
                        unified_diff: Some(String::from("+new")),
                        command_preview: None,
                        digest,
                    },
                },
            };
            events.push(ev.clone());
            parked = Some(ev);
            next_seq = 6;
        }

        let state = Arc::new(Mutex::new(MockDaemonState {
            events,
            next_seq,
            parked,
            abort_seen: false,
            resolve_winners: Vec::new(),
            steers: Vec::new(),
            sessions: vec![SessionInfo {
                work_item_id: 1,
                name: String::from("default"),
                model_id: String::from("model-alpha"),
                active: true,
                turn_status: TurnLifecycleStatus::Idle,
                created_ms: 1_700_000_000_000,
                last_activity_ms: 1_700_000_000_000,
                parked_seq: None,
            }],
            next_wid: 2,
            snapshot_count: 0,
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

impl Drop for MockHexCoreDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.sock_path);
    }
}
