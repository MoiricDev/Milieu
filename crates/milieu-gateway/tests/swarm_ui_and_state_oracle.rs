#![forbid(unsafe_code)]

//! Room-1 Frozen-Proof verifier suite covering:
//! 1. `'sovereign'` in `SYSTEM_PROFILES` and `normalizeProfileSlug('sovereign') === 'sovereign'` (`ui_machine.js`).
//! 2. Home (`is_home == true`) resolving active daemon profile instead of hardcoded `'runner'` (`web_inspector.rs`).
//! 3. Session titles, previews, and categories stripping `[SUGGESTED_WEB_QUERIES]`,
//!    `[PRE_GROUNDED_LOCAL_CANON]`, `[PRE_GROUNDED_EVIDENCE]`, and `[Prior Session Handoff]`
//!    (classifying `"Whats this new blood programming language about?"` as `RES`, never `VIZ`).
//! 4. CSP-safe `data-perf-turns` SSR seed on `#wb-perf-body` / `.perf-root`, `Pre-ground` row
//!    preserved in `renderLivePerfTurn`, and `/undo` resync/pop in `assets/app.js`.
//! 5. `visual · *` formatted as `"<title> (<count>)"` in Web `Evidence` (SSR + live `app.js`),
//!    and `ev.title == "perf · turn"` excluded from `#wb-stream` SSR (`push_evidence_stream_row`).
//! 6. Single-flight `inflightVisualSeeds` dedup in `assets/app.js` preventing duplicate
//!    `POST /api/v1/visual/render` fetches.
//! 7. Native `<dialog>` `close` and `cancel` listeners registered on all 5 `<dialog>` elements
//!    (`#dlg-palette`, `#dlg-sessions`, `#dlg-inspector`, `#dlg-settings`, `#dlg-visual`)
//!    resetting `modalVis` state.
//! 8. CSS (`assets/app.css`): `[data-theme="dark"]` -> `color-scheme: dark;`,
//!    `[data-theme="warm-light"]` -> `color-scheme: light;`, zero raw `#` hex outside `:root`,
//!    and `@media (max-width: 767px)` enforcing `44px` tap targets on
//!    `.sess-empty-fold > summary.sess-group-hdr`, `.cat-chip`, `#wb-palette-in`, and
//!    `.setting-check` / `input[data-confirm-nobars="1"]`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hexcore_protocol::{
    ErrorCode, Lane, ModelInfo, PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestOp, ResponseBody,
    ResponseEnvelope, ResponseResult, SessionInfo, TurnLifecycleStatus, VisibleRecord,
    VisibleRecordKind, WireError, WireErrorKind, decode_request, encode_response,
};
use milieu_gateway::{GatewayConfig, mint_pair_via_control, render_workspace_html, spawn_gateway};

const TEST_EPOCH: &str = "0123456789abcdef0123456789abcdef";
const BANNED_PREAMBLES: &[&str] = &[
    "[SUGGESTED_WEB_QUERIES]",
    "[PRE_GROUNDED_LOCAL_CANON]",
    "[PRE_GROUNDED_EVIDENCE]",
    "[Prior Session Handoff]",
];

struct ShortTempDir {
    path: PathBuf,
}

impl ShortTempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = if Path::new("/data/tmp").is_dir() {
            PathBuf::from("/data/tmp")
        } else {
            std::env::temp_dir()
        };
        let path = base.join(format!("msw-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create short test dir");
        Self { path }
    }
}

impl Drop for ShortTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

fn send_http(addr: SocketAddr, req: &str) -> HttpResp {
    let mut stream = TcpStream::connect(addr).expect("connect gateway");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    stream.write_all(req.as_bytes()).expect("write HTTP");
    stream.flush().expect("flush HTTP");
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP header split");
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .expect("HTTP status");
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    HttpResp {
        status,
        headers,
        body: String::from_utf8_lossy(&raw[split + 4..]).into_owned(),
    }
}

fn extract_cookie(resp: &HttpResp) -> String {
    let raw = resp
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie"))
        .map(|(_, v)| v.as_str())
        .expect("Set-Cookie");
    raw.split(';').next().expect("cookie").trim().to_owned()
}

struct ScriptedFixture {
    active_wid: u128,
    active_model_id: String,
    sessions: Vec<SessionInfo>,
    records_by_wid: BTreeMap<u128, Vec<VisibleRecord>>,
}

struct ScriptedUdsDaemon {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    sock_path: PathBuf,
}

impl ScriptedUdsDaemon {
    fn start(sock_path: PathBuf, fixture: ScriptedFixture) -> Self {
        let _ = std::fs::remove_file(&sock_path);
        if let Some(p) = sock_path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let listener = UnixListener::bind(&sock_path).expect("bind scripted daemon UDS");
        listener.set_nonblocking(true).expect("nonblocking");
        let shared = Arc::new(fixture);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let shared_bg = Arc::clone(&shared);
        let handle = thread::spawn(move || {
            let mut cid = 0u64;
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        cid += 1;
                        let fx = Arc::clone(&shared_bg);
                        let st = Arc::clone(&stop_bg);
                        thread::spawn(move || serve_uds_client(stream, fx, st, cid));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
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

fn serve_uds_client(
    mut stream: UnixStream,
    fx: Arc<ScriptedFixture>,
    stop: Arc<AtomicBool>,
    conn_num: u64,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let mut reader = BufReader::new(stream.try_clone().expect("clone UDS"));
    let mut hello_done = false;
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
                let err = ResponseEnvelope {
                    id: e.id,
                    body: ResponseBody::Err(WireError {
                        detail: Some(e.detail),
                        kind: match e.code {
                            ErrorCode::BadJson => WireErrorKind::BadJson,
                            _ => WireErrorKind::BadRequest,
                        },
                    }),
                };
                let _ = writeln!(stream, "{}", encode_response(&err));
                let _ = stream.flush();
                continue;
            }
        };
        let resp = if !hello_done {
            hello_done = true;
            ResponseEnvelope {
                id: Some(req.id),
                body: ResponseBody::Ok(ResponseResult::Hello {
                    client_id: format!("gw-{conn_num}"),
                    server_major: PROTOCOL_MAJOR,
                    server_minor: PROTOCOL_MINOR,
                    stream_epoch: String::from(TEST_EPOCH),
                    server_caps: vec![String::from("soft_interrupt")],
                    active_work_item_id: fx.active_wid,
                    head_seq: BTreeMap::from([(fx.active_wid, 3u64)]),
                }),
            }
        } else {
            match req.op {
                RequestOp::ListSessions => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::ListSessions {
                        sessions: fx.sessions.clone(),
                    }),
                },
                RequestOp::ListModels => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::ListModels {
                        models: vec![
                            ModelInfo {
                                model_id: String::from("sovereign"),
                                display_name: String::from("Sovereign · Local Zero-Egress Funnel"),
                                context_window: 131_072,
                            },
                            ModelInfo {
                                model_id: String::from("runner"),
                                display_name: String::from("Runner · Fast Sticky Execution"),
                                context_window: 983_040,
                            },
                            ModelInfo {
                                model_id: String::from("tandem"),
                                display_name: String::from("Tandem · Pooled Runner + Synthesis"),
                                context_window: 983_040,
                            },
                            ModelInfo {
                                model_id: String::from("arbiter"),
                                display_name: String::from("Arbiter · Cross-Family Verification"),
                                context_window: 983_040,
                            },
                        ],
                        active_model_id: fx.active_model_id.clone(),
                    }),
                },
                RequestOp::Snapshot { work_item_id } => {
                    let recs = fx
                        .records_by_wid
                        .get(&work_item_id)
                        .cloned()
                        .unwrap_or_default();
                    let status = fx
                        .sessions
                        .iter()
                        .find(|s| s.work_item_id == work_item_id)
                        .map_or(TurnLifecycleStatus::Idle, |s| s.turn_status);
                    ResponseEnvelope {
                        id: Some(req.id),
                        body: ResponseBody::Ok(ResponseResult::Snapshot {
                            snapshot_seq: recs.len() as u64,
                            stream_epoch: String::from(TEST_EPOCH),
                            work_item_id,
                            turn_status: status,
                            active_head: None,
                            visible_records: recs,
                            in_flight: None,
                            parked: None,
                        }),
                    }
                }
                RequestOp::Submit { submission } => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::Submit {
                        request_id: submission.request_id,
                        accepted_seq: 9,
                        lane: Lane::Control,
                    }),
                },
                _ => ResponseEnvelope {
                    id: Some(req.id),
                    body: ResponseBody::Ok(ResponseResult::PollDeltasEvents {
                        head_seq: 3,
                        events: Vec::new(),
                    }),
                },
            }
        };
        if writeln!(stream, "{}", encode_response(&resp)).is_err() || stream.flush().is_err() {
            break;
        }
    }
}

fn unescape_html_attr(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn extract_attr_on_tag<'a>(html: &'a str, anchor: &str, attr: &str) -> Option<&'a str> {
    let anchor_pos = html.find(anchor)?;
    let tag_start = html[..=anchor_pos].rfind('<')?;
    let tag_end = anchor_pos + html[anchor_pos..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let pat = format!("{attr}=\"");
    let a_start = tag.find(&pat)? + pat.len();
    let a_end = a_start + tag[a_start..].find('"')?;
    Some(&tag[a_start..a_end])
}

fn element_inner_text<'a>(html: &'a str, anchor: &str) -> Option<&'a str> {
    let pos = html.find(anchor)?;
    let gt = pos + html[pos..].find('>')?;
    let lt = gt + 1 + html[gt + 1..].find('<')?;
    Some(html[gt + 1..lt].trim())
}

#[test]
fn ui_machine_preserves_sovereign_profile_and_sanitizes_session_classification() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ui_machine_src = include_str!("../assets/ui_machine.js");
    assert!(
        ui_machine_src.contains("SYSTEM_PROFILES")
            && ui_machine_src.contains("Sovereign · Local Zero-Egress Funnel"),
        "ui_machine.js SYSTEM_PROFILES must include sovereign label"
    );

    let script = r#"
const assert = require('assert');
const path = require('path');
const SM = require(path.resolve(process.argv[1], 'assets/ui_machine.js'));

// 1. Custody & sovereign profile preservation + dynamic opaque endpoint slug passthrough.
assert.strictEqual(SM.normalizeProfileSlug('sovereign'), 'sovereign');
assert.strictEqual(SM.normalizeProfileSlug('  SOVEREIGN '), 'sovereign');
assert.strictEqual(SM.normalizeProfileSlug('  LOCAL-ONLY '), 'local-only');
assert.strictEqual(SM.normalizeProfileSlug('  EGRESS-PERMITTED '), 'egress-permitted');
assert.strictEqual(SM.normalizeProfileSlug('  ep-moirai-s '), 'ep-moirai-s');
assert.strictEqual(SM.formatModelLabel('sovereign'), 'Sovereign · Local Zero-Egress Funnel');
assert.strictEqual(
  SM.formatModelLabel({ model_id: 'sovereign', display_name: '' }),
  'Sovereign · Local Zero-Egress Funnel'
);

// 2. Preamble stripping & RES classification on session titles and categories.
const preambles = [
  '[SUGGESTED_WEB_QUERIES]\n- blood programming language visual chart\n- blood effects\n\nWhats this new blood programming language about?',
  '[PRE_GROUNDED_LOCAL_CANON]\n- milieu-visual (canon): renders visual graph diagrams\n\nWhats this new blood programming language about?',
  '[PRE_GROUNDED_EVIDENCE]\n### blood visual diagram\n{"snippet":"visual graph"}\n\nWhats this new blood programming language about?',
  '[Prior Session Handoff]\n## Current Target\nCheck visual graph.\n\n## Completed Since Last Session\nDone.\n\nWhats this new blood programming language about?',
  '[Prior Session Handoff]\n## Current Target\nCheck diagram.\n\n[PRE_GROUNDED_LOCAL_CANON]\n- g (canon): graph\n\n[PRE_GROUNDED_EVIDENCE]\n### q\n{"v":"chart"}\n\n[SUGGESTED_WEB_QUERIES]\n- visual chart\n\nWhats this new blood programming language about?'
];

for (const raw of preambles) {
  const cleaned = SM.cleanSessionTitle(raw);
  assert(
    cleaned.startsWith('Whats this new blood programming language'),
    'expected sanitized title, got: ' + cleaned
  );
  for (const b of ['[SUGGESTED_WEB_QUERIES]', '[PRE_GROUNDED_LOCAL_CANON]', '[PRE_GROUNDED_EVIDENCE]', '[Prior Session Handoff]']) {
    assert(!cleaned.includes(b), 'title leaked preamble ' + b + ': ' + cleaned);
  }
  const cat = SM.classifySession({
    work_item_id: '2',
    name: 'session-1766789012',
    display_title: raw,
    turn_status: 'sealed',
    turn_count: 1
  });
  assert.strictEqual(cat, 'research', 'expected research (RES), got ' + cat + ' for: ' + raw);
  assert.strictEqual(SM.sessionCategoryTag(cat), 'RES');
}
"#;

    let out = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(manifest_dir)
        .output()
        .expect("run node ui_machine verifier");
    assert!(
        out.status.success(),
        "ui_machine verifier failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn home_resolves_active_daemon_profile_and_sessions_strip_preambles() {
    let dir = ShortTempDir::new("home-prof");
    let daemon_sock = dir.path.join("d.sock");
    let ctrl_sock = dir.path.join("rt/gw.sock");
    let state_dir = dir.path.join("state");

    let user_rec = |content: &str| {
        vec![VisibleRecord {
            id: 1,
            seq: 1,
            parent_id: None,
            turn_id: Some(1),
            payload: VisibleRecordKind::UserMessage {
                content: String::from(content),
            },
        }]
    };

    let mut records_by_wid = BTreeMap::new();
    records_by_wid.insert(
        1,
        user_rec(
            "[Prior Session Handoff]\n## Current Target\nCheck diagram and graph.\n\n[PRE_GROUNDED_LOCAL_CANON]\n- milieu-visual (canon): renders visual graph diagrams\n\nWhats this new blood programming language about?",
        ),
    );
    records_by_wid.insert(
        2,
        user_rec(
            "[SUGGESTED_WEB_QUERIES]\n- blood programming language visual chart\n- what is blood language\n\nWhats this new blood programming language about?",
        ),
    );
    records_by_wid.insert(
        3,
        user_rec(
            "[PRE_GROUNDED_EVIDENCE]\n### blood visual diagram\n{\"snippet\":\"visual graph\"}\n\nWhats this new blood programming language about?",
        ),
    );

    let fixture = ScriptedFixture {
        active_wid: 7,
        active_model_id: String::from("sovereign"),
        sessions: vec![
            SessionInfo {
                work_item_id: 7,
                name: String::from("active-sovereign"),
                model_id: String::from("sovereign"),
                active: true,
                turn_status: TurnLifecycleStatus::Idle,
                created_ms: 1_766_789_020_000,
                last_activity_ms: 1_766_789_020_000,
                parked_seq: None,
            },
            SessionInfo {
                work_item_id: 3,
                name: String::from("session-1766789013"),
                model_id: String::from("tandem"),
                active: false,
                turn_status: TurnLifecycleStatus::Sealed,
                created_ms: 1_766_789_013_000,
                last_activity_ms: 1_766_789_013_000,
                parked_seq: None,
            },
            SessionInfo {
                work_item_id: 2,
                name: String::from("session-1766789012"),
                model_id: String::from("tandem"),
                active: false,
                turn_status: TurnLifecycleStatus::Sealed,
                created_ms: 1_766_789_012_000,
                last_activity_ms: 1_766_789_012_000,
                parked_seq: None,
            },
            SessionInfo {
                work_item_id: 1,
                name: String::from("session-1766789011"),
                model_id: String::from("runner"),
                active: false,
                turn_status: TurnLifecycleStatus::Sealed,
                created_ms: 1_766_789_011_000,
                last_activity_ms: 1_766_789_011_000,
                parked_seq: None,
            },
        ],
        records_by_wid,
    };

    let daemon = ScriptedUdsDaemon::start(daemon_sock.clone(), fixture);
    let mut cfg = GatewayConfig::new(daemon_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let mut gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    let pair = mint_pair_via_control(&ctrl_sock, Some("swarm-oracle")).expect("mint pair");
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_cookie(&paired);

    // Home (`is_home == true`) MUST resolve active daemon profile (`sovereign`), NOT hardcoded `runner`.
    let home = send_http(
        addr,
        &format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(home.status, 200);
    assert!(home.body.contains("data-view=\"home\""), "{}", home.body);
    assert!(
        home.body.contains("data-model-id=\"sovereign\""),
        "Home root must hydrate active daemon profile `sovereign`: {}",
        home.body
    );
    assert_eq!(
        element_inner_text(&home.body, "id=\"wb-profile\""),
        Some("sovereign"),
        "Home Inspector Trace profile (`web_inspector.rs`) must resolve `sovereign` instead of `runner`: {}",
        home.body
    );
    assert_eq!(
        element_inner_text(&home.body, "data-trace-field=\"profile\""),
        Some("sovereign"),
        "Home data-trace-field=\"profile\" must resolve `sovereign`"
    );
    assert!(
        home.body.contains("value=\"sovereign\" selected"),
        "Home Settings select must preselect `sovereign`: {}",
        home.body
    );
    for banned in BANNED_PREAMBLES {
        assert!(
            !home.body.contains(banned),
            "Home SSR leaked preamble `{banned}`: {}",
            home.body
        );
    }

    // `GET /api/v1/sessions` MUST return clean display titles and `research` (RES) category.
    let sess_resp = send_http(
        addr,
        &format!(
            "GET /api/v1/sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(sess_resp.status, 200);
    let sess_doc: serde_json::Value =
        serde_json::from_str(&sess_resp.body).expect("valid /api/v1/sessions JSON");
    let arr = sess_doc["sessions"]
        .as_array()
        .expect("sessions array in /api/v1/sessions");
    for wid in ["1", "2", "3"] {
        let item = arr
            .iter()
            .find(|s| s["work_item_id"].as_str() == Some(wid))
            .expect("session entry");
        let title = item["display_title"].as_str().expect("display_title");
        for banned in BANNED_PREAMBLES {
            assert!(
                !title.contains(banned),
                "wid={wid} display_title leaked `{banned}`: {title}"
            );
        }
        assert!(
            title.starts_with("Whats this new blood programming language"),
            "wid={wid} unexpected display_title: {title}"
        );
        assert_eq!(
            item["category"].as_str(),
            Some("research"),
            "wid={wid} must classify as `research` (RES), not VIZ: {item}"
        );
    }

    // Session view (`GET /?work_item_id=2`) MUST sanitize title & user prompt preview.
    let view2 = send_http(
        addr,
        &format!(
            "GET /?work_item_id=2 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(view2.status, 200);
    let title_attr = extract_attr_on_tag(&view2.body, "<html ", "data-session-title")
        .expect("data-session-title");
    assert!(
        title_attr.starts_with("Whats this new blood programming language"),
        "unexpected data-session-title: {title_attr}"
    );
    let user_pos = view2
        .body
        .find("class=\"msg msg-user\"")
        .expect("msg-user article");
    let user_end = user_pos
        + view2.body[user_pos..]
            .find("</article>")
            .expect("msg-user close");
    let user_card = &view2.body[user_pos..user_end];
    for banned in BANNED_PREAMBLES {
        assert!(
            !user_card.contains(banned),
            "msg-user leaked preamble `{banned}`: {user_card}"
        );
    }
    assert!(
        user_card.contains("Whats this new blood programming language about?"),
        "msg-user missing real prompt: {user_card}"
    );

    gw.shutdown();
    drop(daemon);
}

#[test]
fn ssr_perf_seed_visual_evidence_count_and_stream_perf_exclusion() {
    let perf1 = r#"{"turn_id":1,"profile":"tandem","provider":"fireworks","requested_tier":"flex","effective_tier":"flex","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":10000,"cached_read":6000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":60,"cost_uusd":2000,"wall_ms":2500}],"tokens":{"input":10000,"cached_read":6000,"uncached_input":4000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":60,"zone2_ctx_pct":10},"timing":{"wall_ms":2500,"tok_per_sec":320,"steps":2},"cost_uusd":2000,"pricing_known":true,"tools":{"calls":1,"errors":0,"payload_bytes":1024,"overhead_x10":25,"by_tool":[{"name":"web_verify_fact","calls":1,"errs":0,"ms":400,"bytes":1024}]},"pre_ground":{"local_hits":2,"web_queries":1,"saved_bytes":1400}}"#;
    let vis_doc = r#"{"title":"Turn Flow","spec":{"kind":"pipeline","steps":[{"id":"a","label":"Plan","status":"ok"},{"id":"b","label":"Ship","status":"active"}]}}"#;
    let stacked_user = "[Prior Session Handoff]\n## Current Target\nShip.\n\n[PRE_GROUNDED_LOCAL_CANON]\n- x (canon): y\n\n[PRE_GROUNDED_EVIDENCE]\n### q\n{\"a\":1}\n\n[SUGGESTED_WEB_QUERIES]\n- blood language\n\nWhats this new blood programming language about?";

    let snap = serde_json::json!({
        "work_item_id": "1",
        "turn_status": "sealed",
        "snapshot_seq": 6,
        "model_id": "tandem",
        "visible_records": [
            {
                "kind": "user_message",
                "content": stacked_user
            },
            {
                "kind": "evidence_published",
                "turn_id": 1,
                "title": "perf · turn",
                "summary": perf1,
                "admission": "checked"
            },
            {
                "kind": "evidence_published",
                "turn_id": 1,
                "title": "visual · pipeline",
                "summary": vis_doc,
                "admission": "checked"
            }
        ]
    });

    let html = render_workspace_html(true, Some(&snap.to_string()), Some(1));
    assert!(
        !html.contains("style=\""),
        "inline style= attribute violates CSP"
    );

    // 1. CSP-safe `data-perf-turns` SSR seed attribute on `#wb-perf-body` / `.perf-root`.
    let raw_seed = extract_attr_on_tag(&html, "id=\"wb-perf-body\"", "data-perf-turns")
        .or_else(|| extract_attr_on_tag(&html, "class=\"perf-root\"", "data-perf-turns"))
        .expect("missing CSP-safe data-perf-turns attribute on #wb-perf-body / .perf-root");
    let unescaped_seed = unescape_html_attr(raw_seed);
    let parsed_seed: serde_json::Value =
        serde_json::from_str(&unescaped_seed).expect("data-perf-turns must decode as valid JSON");
    assert!(
        parsed_seed.as_array().is_some_and(|a| a.len() == 1),
        "data-perf-turns must contain 1 seeded turn: {unescaped_seed}"
    );

    // 2. Web `Evidence` SSR formats `visual · *` as `"<title> (<count>)"` (`"Turn Flow (2)"`).
    let ev_start = html.find("id=\"wb-evidence-list\"").expect("evidence list");
    let ev_end = ev_start
        + html[ev_start..]
            .find("data-ipanel=\"runs\"")
            .expect("runs panel boundary");
    let ev_slice = &html[ev_start..ev_end];
    assert!(
        !ev_slice.contains("perf · turn"),
        "perf · turn must be excluded from Evidence list: {ev_slice}"
    );
    assert!(
        ev_slice.contains("visual · pipeline") && ev_slice.contains("Turn Flow (2)"),
        "visual · * in Web Evidence SSR must format as `<title> (<count>)`: {ev_slice}"
    );
    assert!(
        !ev_slice.contains("&quot;spec&quot;"),
        "raw visual JSON must not leak into Web Evidence summary: {ev_slice}"
    );

    // 3. `ev.title == "perf · turn"` MUST be excluded from `#wb-stream` SSR (`push_evidence_stream_row`).
    let stream_start = html.find("id=\"wb-stream\"").expect("#wb-stream");
    let stream_end = stream_start
        + html[stream_start..]
            .find("id=\"wb-diff-view\"")
            .expect("#wb-diff-view");
    let stream_slice = &html[stream_start..stream_end];
    assert!(
        !stream_slice.contains("perf · turn"),
        "perf · turn must NOT render inside #wb-stream SSR (`push_evidence_stream_row`): {stream_slice}"
    );
    assert!(
        stream_slice.contains("Turn Flow"),
        "inline visual card must still render in #wb-stream SSR"
    );
}

#[test]
fn app_js_live_perf_preground_undo_visual_dedup_and_dialog_close_reset() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let perf1 = r#"{"turn_id":1,"profile":"tandem","provider":"fireworks","requested_tier":"flex","effective_tier":"flex","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":10000,"cached_read":6000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":60,"cost_uusd":2000,"wall_ms":2500}],"tokens":{"input":10000,"cached_read":6000,"uncached_input":4000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":60,"zone2_ctx_pct":10},"timing":{"wall_ms":2500,"tok_per_sec":320,"steps":2},"cost_uusd":2000,"pricing_known":true,"tools":{"calls":1,"errors":0,"payload_bytes":1024,"overhead_x10":25,"by_tool":[{"name":"web_verify_fact","calls":1,"errs":0,"ms":400,"bytes":1024}]},"pre_ground":{"local_hits":2,"web_queries":1,"saved_bytes":1400}}"#;
    let seed_snap = serde_json::json!({
        "work_item_id": "1",
        "turn_status": "sealed",
        "snapshot_seq": 3,
        "model_id": "tandem",
        "visible_records": [{
            "kind": "evidence_published",
            "turn_id": 1,
            "title": "perf · turn",
            "summary": perf1,
            "admission": "checked"
        }]
    });
    let ssr_html = render_workspace_html(true, Some(&seed_snap.to_string()), Some(1));
    let ssr_seed = extract_attr_on_tag(&ssr_html, "id=\"wb-perf-body\"", "data-perf-turns")
        .or_else(|| extract_attr_on_tag(&ssr_html, "class=\"perf-root\"", "data-perf-turns"))
        .map(unescape_html_attr)
        .expect("SSR must emit data-perf-turns attribute on #wb-perf-body / .perf-root");

    let script = r#"
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const dir = process.argv[1];
const ssrSeed = process.argv[2];
const SM = require(path.resolve(dir, 'assets/ui_machine.js'));
const appJs = fs.readFileSync(path.resolve(dir, 'assets/app.js'), 'utf8');

assert(appJs.includes('inflightVisualSeeds'), 'app.js must implement inflightVisualSeeds single-flight dedup');

const docListeners = {};
const winListeners = {};

class MiniNode {
  constructor(tag) {
    this.nodeType = tag === '#text' ? 3 : (tag === '#frag' ? 11 : 1);
    this.tagName = tag.toUpperCase();
    this.children = [];
    this.childNodes = [];
    this.parentNode = null;
    this.attrs = {};
    this._text = '';
    this.value = '';
    this.hidden = false;
    this.disabled = false;
    this.checked = false;
    this.open = false;
    this.scrollTop = 0;
    this.scrollHeight = 400;
    this.clientHeight = 400;
    this.listeners = {};
    this.classList = {
      add: (...cs) => {
        const set = new Set((this.className || '').split(/\s+/).filter(Boolean));
        cs.forEach(c => set.add(c));
        this.className = Array.from(set).join(' ');
      },
      remove: (...cs) => {
        const set = new Set((this.className || '').split(/\s+/).filter(Boolean));
        cs.forEach(c => set.delete(c));
        this.className = Array.from(set).join(' ');
      },
      toggle: (c, on) => {
        const want = on !== undefined ? Boolean(on) : !this.classList.contains(c);
        if (want) this.classList.add(c); else this.classList.remove(c);
      },
      contains: (c) => (this.className || '').split(/\s+/).includes(c)
    };
  }
  get id() { return this.attrs.id || ''; }
  set id(v) { this.attrs.id = String(v); }
  get className() { return this.attrs.class || ''; }
  set className(v) { this.attrs.class = String(v); }
  get firstChild() { return this.childNodes[0] || null; }
  get attributes() { return Object.keys(this.attrs).map(k => ({ name: k, value: this.attrs[k] })); }
  get textContent() {
    if (this.nodeType === 3) return this._text;
    return this.childNodes.map(c => c.textContent).join('');
  }
  set textContent(v) {
    this.childNodes = [];
    this.children = [];
    if (this.nodeType === 3) { this._text = String(v); return; }
    const s = String(v);
    if (s) this.appendChild(new MiniText(s));
  }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  getAttribute(k) { return Object.prototype.hasOwnProperty.call(this.attrs, k) ? this.attrs[k] : null; }
  hasAttribute(k) { return Object.prototype.hasOwnProperty.call(this.attrs, k); }
  removeAttribute(k) { delete this.attrs[k]; }
  appendChild(node) {
    if (node.nodeType === 11) {
      node.childNodes.slice().forEach(ch => this.appendChild(ch));
      node.childNodes = [];
      node.children = [];
      return node;
    }
    if (node.parentNode) node.remove();
    node.parentNode = this;
    this.childNodes.push(node);
    if (node.nodeType === 1) this.children.push(node);
    return node;
  }
  insertBefore(node, ref) {
    if (!ref) return this.appendChild(node);
    if (node.nodeType === 11) {
      node.childNodes.slice().forEach(ch => this.insertBefore(ch, ref));
      node.childNodes = [];
      node.children = [];
      return node;
    }
    if (node.parentNode) node.remove();
    node.parentNode = this;
    const idx = this.childNodes.indexOf(ref);
    if (idx < 0) return this.appendChild(node);
    this.childNodes.splice(idx, 0, node);
    this.children = this.childNodes.filter(c => c.nodeType === 1);
    return node;
  }
  removeChild(node) {
    if (node && node.parentNode === this) node.remove();
    return node;
  }
  replaceChild(newNode, oldNode) {
    this.insertBefore(newNode, oldNode);
    if (oldNode && oldNode.parentNode === this) oldNode.remove();
    return oldNode;
  }
  remove() {
    if (!this.parentNode) return;
    this.parentNode.childNodes = this.parentNode.childNodes.filter(c => c !== this);
    this.parentNode.children = this.parentNode.children.filter(c => c !== this);
    this.parentNode = null;
  }
  cloneNode(deep) {
    const tag = this.nodeType === 3 ? '#text' : (this.nodeType === 11 ? '#frag' : this.tagName.toLowerCase());
    const cl = new MiniNode(tag);
    cl._text = this._text;
    cl.attrs = Object.assign({}, this.attrs);
    cl.hidden = this.hidden;
    if (deep) this.childNodes.forEach(ch => cl.appendChild(ch.cloneNode(true)));
    return cl;
  }
  getBoundingClientRect() { return { left: 0, top: 0, right: 320, bottom: 200, width: 320, height: 200 }; }
  showModal() { this.open = true; }
  close() {
    this.open = false;
    (this.listeners.close || []).forEach(fn => fn({ type: 'close', target: this }));
  }
  focus() {}
  addEventListener(ev, fn) { (this.listeners[ev] = this.listeners[ev] || []).push(fn); }
  dispatchEvent(ev) {
    (this.listeners[ev.type] || []).forEach(fn => fn(ev));
    return !ev.defaultPrevented;
  }
  closest(sel) {
    let cur = this;
    while (cur) { if (cur.nodeType === 1 && matchesSel(cur, sel)) return cur; cur = cur.parentNode; }
    return null;
  }
  querySelectorAll(sel) {
    const out = [];
    const walk = (n) => {
      n.children.forEach(c => {
        if (matchesSel(c, sel)) out.push(c);
        walk(c);
      });
    };
    walk(this);
    return out;
  }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
}
class MiniText extends MiniNode {
  constructor(t) { super('#text'); this._text = String(t); }
}

function matchesSimple(el, part) {
  let rest = part.trim();
  if (!rest) return false;
  if (rest === '*') return true;
  const tagM = /^[a-z0-9_-]+/i.exec(rest);
  if (tagM) {
    if (el.tagName !== tagM[0].toUpperCase()) return false;
    rest = rest.slice(tagM[0].length);
  }
  while (rest.length) {
    if (rest[0] === '.') {
      const m = /^\.([a-z0-9_-]+)/i.exec(rest);
      if (!m || !el.classList.contains(m[1])) return false;
      rest = rest.slice(m[0].length);
    } else if (rest[0] === '#') {
      const m = /^#([a-z0-9_-]+)/i.exec(rest);
      if (!m || el.id !== m[1]) return false;
      rest = rest.slice(m[0].length);
    } else if (rest[0] === '[') {
      const m = /^\[([a-z0-9_-]+)(?:="([^"]*)")?\]/i.exec(rest);
      if (!m) return false;
      if (m[2] !== undefined) { if (el.getAttribute(m[1]) !== m[2]) return false; }
      else if (!el.hasAttribute(m[1])) return false;
      rest = rest.slice(m[0].length);
    } else {
      return false;
    }
  }
  return true;
}

function matchesSel(el, sel) {
  return sel.split(',').some(s => {
    const parts = s.trim().split(/\s+/);
    if (!matchesSimple(el, parts[parts.length - 1])) return false;
    let cur = el.parentNode;
    for (let i = parts.length - 2; i >= 0; i -= 1) {
      let ok = false;
      while (cur) {
        if (matchesSimple(cur, parts[i])) { ok = true; cur = cur.parentNode; break; }
        cur = cur.parentNode;
      }
      if (!ok) return false;
    }
    return true;
  });
}

class FakeDOMParser {
  parseFromString(htmlStr) {
    const body = new MiniNode('body');
    const card = new MiniNode('article');
    card.className = 'visual-card';
    card.setAttribute('data-vg-kind', 'graph');
    const seedM = /data-vg-seed="([^"]+)"/.exec(String(htmlStr || ''));
    card.setAttribute('data-vg-seed', seedM ? seedM[1] : 'seed-default');
    const t = new MiniNode('span'); t.className = 'vg-title'; t.textContent = 'Dedup Diagram';
    const vb = new MiniNode('div'); vb.className = 'vg-body';
    const svg = new MiniNode('svg');
    svg.className = 'vg-lr';
    svg.setAttribute('viewBox', '0 0 200 100');
    svg.setAttribute('data-vg-w', '200');
    svg.setAttribute('data-vg-h', '100');
    vb.appendChild(svg);
    const exp = new MiniNode('button');
    exp.setAttribute('data-vg-expand', '1');
    card.appendChild(t); card.appendChild(vb); card.appendChild(exp);
    body.appendChild(card);
    return { body };
  }
}

const byId = {};
function reg(el) { if (el.id) byId[el.id] = el; return el; }

const docRoot = new MiniNode('html');
docRoot.setAttribute('data-view', 'session');
docRoot.setAttribute('data-work-item-id', '1');
docRoot.setAttribute('data-turn-status', 'sealed');
docRoot.setAttribute('data-has-turns', '1');
docRoot.setAttribute('data-model-id', 'tandem');
docRoot.setAttribute('data-reasoning', 'auto');
docRoot.setAttribute('data-posture', 'ask-edits');
docRoot.setAttribute('data-cursor-seq', '3');

const streamEl = reg(Object.assign(new MiniNode('div'), { id: 'wb-stream' }));
const prevMsg = new MiniNode('article'); prevMsg.className = 'msg msg-asst'; streamEl.appendChild(prevMsg);
const errorBar = reg(Object.assign(new MiniNode('div'), { id: 'wb-error-banner', hidden: true }));
const errorTxt = reg(Object.assign(new MiniNode('span'), { id: 'wb-error-txt' }));
errorBar.appendChild(errorTxt);

const perfPanel = new MiniNode('div'); perfPanel.setAttribute('data-perf-panel', '1');
const perfBody = new MiniNode('div');
perfBody.id = 'wb-perf-body';
perfBody.className = 'perf-root';
perfBody.setAttribute('data-perf-turns', ssrSeed);
reg(perfBody);
perfPanel.appendChild(perfBody);

const evList = new MiniNode('div');
evList.id = 'wb-evidence-list';
evList.setAttribute('data-evidence-list', '1');
reg(evList);

const composerForm = reg(Object.assign(new MiniNode('form'), { id: 'wb-composer' }));
const inputEl = reg(Object.assign(new MiniNode('textarea'), { id: 'wb-input' }));
const sendBtn = reg(Object.assign(new MiniNode('button'), { id: 'wb-send-btn' }));
composerForm.appendChild(inputEl); composerForm.appendChild(sendBtn);

const dialogIds = ['dlg-palette', 'dlg-sessions', 'dlg-inspector', 'dlg-settings', 'dlg-visual'];
const dialogs = {};
dialogIds.forEach(id => {
  const d = new MiniNode('dialog');
  d.id = id;
  d.className = 'wb-sheet';
  d.setAttribute('closedby', 'any');
  dialogs[id] = reg(d);
  docRoot.appendChild(d);
});
const paletteIn = reg(Object.assign(new MiniNode('input'), { id: 'wb-palette-in' }));
const paletteList = reg(Object.assign(new MiniNode('div'), { id: 'wb-palette-list' }));
dialogs['dlg-palette'].appendChild(paletteIn);
dialogs['dlg-palette'].appendChild(paletteList);

const visModalTitle = reg(Object.assign(new MiniNode('span'), { id: 'wb-visual-modal-title' }));
const visModalTools = reg(Object.assign(new MiniNode('div'), { id: 'wb-visual-modal-tools', hidden: true }));
const visModalBody = reg(Object.assign(new MiniNode('div'), { id: 'wb-visual-modal-body' }));
dialogs['dlg-visual'].appendChild(visModalTitle);
dialogs['dlg-visual'].appendChild(visModalTools);
dialogs['dlg-visual'].appendChild(visModalBody);

docRoot.appendChild(streamEl);
docRoot.appendChild(errorBar);
docRoot.appendChild(perfPanel);
docRoot.appendChild(evList);
docRoot.appendChild(composerForm);

let sseHandlers = {};
class FakeEventSource {
  constructor(url) { this.url = url; }
  addEventListener(ev, fn) { sseHandlers[ev] = fn; }
  close() {}
}

let reloadCount = 0;
let snapshotFetches = 0;
const submittedOps = [];
const visualRenderCalls = [];
let pendingVisualResolvers = [];

const pendingRafs = [];
const sandbox = {
  window: null,
  location: { href: '/?work_item_id=1', reload: () => { reloadCount += 1; } },
  innerWidth: 1280,
  document: {
    documentElement: docRoot,
    getElementById: (id) => byId[id] || null,
    querySelectorAll: (s) => docRoot.querySelectorAll(s),
    querySelector: (s) => docRoot.querySelector(s),
    createElement: (t) => new MiniNode(t),
    createTextNode: (t) => new MiniText(t),
    createDocumentFragment: () => new MiniNode('#frag'),
    addEventListener: (ev, fn) => { (docListeners[ev] = docListeners[ev] || []).push(fn); }
  },
  navigator: {},
  localStorage: { getItem: () => null, setItem: () => {} },
  sessionStorage: { getItem: () => null, setItem: () => {} },
  getComputedStyle: () => ({ display: 'none', getPropertyValue: () => '#16181C' }),
  DOMParser: FakeDOMParser,
  EventSource: FakeEventSource,
  Event: class FakeEvent {
    constructor(type) { this.type = type; this.defaultPrevented = false; }
    preventDefault() { this.defaultPrevented = true; }
  },
  HTMLDialogElement: { prototype: { closedBy: 'any' } },
  requestAnimationFrame: (cb) => { pendingRafs.push(cb); return pendingRafs.length; },
  cancelAnimationFrame: () => {},
  setTimeout: (fn) => { fn(); return 1; },
  clearTimeout: () => {},
  fetch: (url, opts) => {
    if (String(url).startsWith('/api/v1/snapshot')) {
      snapshotFetches += 1;
      return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve({ ok: true, visible_records: [] }) });
    }
    if (url === '/api/v1/models') {
      return Promise.resolve({
        ok: true,
        status: 200,
        json: () => Promise.resolve({
          active_model_id: 'sovereign',
          models: [
            { model_id: 'sovereign', display_name: 'Sovereign · Local Zero-Egress Funnel', context_window: 131072 },
            { model_id: 'runner', display_name: 'Runner · Fast Sticky Execution', context_window: 983040 },
            { model_id: 'tandem', display_name: 'Tandem · Pooled Runner + Synthesis', context_window: 983040 },
            { model_id: 'arbiter', display_name: 'Arbiter · Cross-Family Verification', context_window: 983040 }
          ]
        })
      });
    }
    if (url === '/api/v1/sessions') {
      return Promise.resolve({
        ok: true,
        status: 200,
        json: () => Promise.resolve({
          sessions: [{ work_item_id: '1', name: 'default', active: true, model_id: 'tandem', turn_status: 'sealed' }]
        })
      });
    }
    if (url === '/api/v1/submit') {
      const parsed = JSON.parse((opts && opts.body) || '{}');
      submittedOps.push(parsed);
      return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve({ ok: true }) });
    }
    if (url === '/api/v1/visual/render') {
      const parsed = JSON.parse((opts && opts.body) || '{}');
      visualRenderCalls.push(parsed);
      if (parsed.title === 'Dedup Diagram') {
        return new Promise(resolve => {
          pendingVisualResolvers.push(() => resolve({
            ok: true,
            status: 200,
            json: () => Promise.resolve({ ok: true, html: '<article class="visual-card" data-vg-seed="seed-dedup"></article>' })
          }));
        });
      }
      return Promise.resolve({
        ok: true,
        status: 200,
        json: () => Promise.resolve({ ok: true, html: '<article class="visual-card" data-vg-seed="seed-pipe"></article>' })
      });
    }
    return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve({ ok: true }) });
  },
  Date, Math, JSON, Set, Map, Array, Object, String, Number, Boolean, RegExp, Promise, encodeURIComponent, console
};
sandbox.window = sandbox;
sandbox.MilieuSM = SM;
sandbox.addEventListener = (ev, fn) => { (winListeners[ev] = winListeners[ev] || []).push(fn); };

vm.runInNewContext(appJs, sandbox);

function flushRafs() {
  while (pendingRafs.length) pendingRafs.shift()();
}
function emitSurface(seq, payload) {
  sseHandlers.surface({ data: JSON.stringify({ seq, payload }) });
  flushRafs();
}

// A. Native <dialog> `close` and `cancel` listeners registered on ALL 5 <dialog> elements, resetting `modalVis`.
for (const id of dialogIds) {
  const dlg = dialogs[id];
  assert(
    Array.isArray(dlg.listeners.close) && dlg.listeners.close.length >= 1,
    `#${id} missing native 'close' listener`
  );
  assert(
    Array.isArray(dlg.listeners.cancel) && dlg.listeners.cancel.length >= 1,
    `#${id} missing native 'cancel' listener`
  );
}

// Mount a visual card and open #dlg-visual to verify close/cancel resets modalVis state.
const sampleCard = new FakeDOMParser().parseFromString('data-vg-seed="seed-modal"').body.firstChild;
streamEl.appendChild(sampleCard);
const expandBtn = sampleCard.querySelector('[data-vg-expand]');
(docListeners.click || []).forEach(fn => fn({ type: 'click', target: expandBtn, preventDefault() {} }));
flushRafs();
assert.strictEqual(dialogs['dlg-visual'].open, true, 'expected #dlg-visual to open on expand');

const zoomKeyBefore = { key: '+', metaKey: false, ctrlKey: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
(winListeners.keydown || []).forEach(fn => fn(zoomKeyBefore));
assert.strictEqual(zoomKeyBefore.defaultPrevented, true, 'active modalVis must handle + zoom key while open');

// Fire native cancel + close on #dlg-visual -> modalVis.activeSvg / stageEl MUST be reset!
(dialogs['dlg-visual'].listeners.cancel || []).forEach(fn => fn({ type: 'cancel', target: dialogs['dlg-visual'] }));
dialogs['dlg-visual'].close();
dialogs['dlg-visual'].open = true; // Poke open without remounting: if modalVis was reset, keydown '+' is inert!
const zoomKeyAfter = { key: '+', metaKey: false, ctrlKey: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
(winListeners.keydown || []).forEach(fn => fn(zoomKeyAfter));
assert.strictEqual(zoomKeyAfter.defaultPrevented, false, 'dialog close/cancel must reset modalVis state');
dialogs['dlg-visual'].open = false;

// B. SSR `data-perf-turns` seed + live `perf · turn` SSE aggregation + `Pre-ground` row preserved.
const perf2 = {
  turn_id: 2,
  profile: 'tandem',
  provider: 'fireworks',
  requested_tier: 'flex',
  effective_tier: 'flex',
  custody: 'remote-serverless',
  reasoning_effort: 'medium',
  lanes: [{
    lane: 'runner',
    model: 'deepseek-v4p1-flash-1214',
    origin: 'fireworks',
    requested_tier: 'flex',
    effective_tier: 'flex',
    custody: 'remote-serverless',
    input: 20000,
    cached_read: 18000,
    output: 1000,
    reasoning: 600,
    visible_output: 400,
    kv_hit_pct: 90,
    cost_uusd: 3000,
    wall_ms: 3500
  }],
  tokens: { input: 20000, cached_read: 18000, uncached_input: 2000, output: 1000, reasoning: 600, visible_output: 400, kv_hit_pct: 90, zone2_ctx_pct: 14 },
  timing: { wall_ms: 3500, tok_per_sec: 285, steps: 2 },
  cost_uusd: 3000,
  pricing_known: true,
  tools: { calls: 1, errors: 0, payload_bytes: 1024, overhead_x10: 21, by_tool: [{ name: 'web_verify_fact', calls: 1, errs: 0, ms: 300, bytes: 1024 }] },
  pre_ground: { local_hits: 1, web_queries: 2, saved_bytes: 600 }
};
emitSurface(4, {
  type: 'evidence_published',
  turn_id: 2,
  title: 'perf · turn',
  summary: JSON.stringify(perf2),
  admission: 'checked'
});
assert(
  perfBody.textContent.includes('30000 (24000 cached / 6000 new)'),
  'renderLivePerfTurn must combine data-perf-turns SSR seed (10000) + live turn (20000): ' + perfBody.textContent
);
assert(
  perfBody.textContent.includes('Pre-ground') &&
    perfBody.textContent.includes('local') &&
    perfBody.textContent.includes('web'),
  'renderLivePerfTurn must preserve Pre-ground row: ' + perfBody.textContent
);

// C. Live `visual · *` formatted as `"<title> (<count>)"` in Web Evidence (`app.js`).
const liveVisJson = JSON.stringify({
  title: 'Live Flow',
  spec: {
    kind: 'pipeline',
    steps: [
      { id: 's1', label: 'One', status: 'ok' },
      { id: 's2', label: 'Two', status: 'ok' },
      { id: 's3', label: 'Three', status: 'active' }
    ]
  }
});
emitSurface(5, {
  type: 'evidence_published',
  turn_id: 2,
  title: 'visual · pipeline',
  summary: liveVisJson,
  admission: 'checked'
});
assert(
  evList.textContent.includes('Live Flow (3)') && !evList.textContent.includes('"spec"'),
  'live app.js Evidence must format visual · * as "<title> (<count>)": ' + evList.textContent
);

// D. Single-flight `inflightVisualSeeds` dedup preventing duplicate POST /api/v1/visual/render fetches.
const dedupJson = JSON.stringify({
  title: 'Dedup Diagram',
  spec: {
    kind: 'pipeline',
    steps: [
      { id: 'd1', label: 'First', status: 'ok' },
      { id: 'd2', label: 'Second', status: 'active' }
    ]
  }
});
emitSurface(6, {
  type: 'tool_call_card',
  turn_id: 2,
  call_id: 'tc-99',
  tool_name: 'emit_visual',
  args_preview: '{}',
  running: false,
  duration_ms: 3,
  output_preview: JSON.stringify({ ok: true, kind: 'pipeline', title: 'Dedup Diagram', count: 2, visual_json: dedupJson }),
  exit_code: 0
});
emitSurface(7, {
  type: 'evidence_published',
  turn_id: 2,
  title: 'visual · pipeline',
  summary: dedupJson,
  admission: 'checked'
});
const dedupFetches = visualRenderCalls.filter(c => c.title === 'Dedup Diagram');
assert.strictEqual(
  dedupFetches.length,
  1,
  'inflightVisualSeeds must deduplicate concurrent /api/v1/visual/render fetches, got ' + dedupFetches.length
);
while (pendingVisualResolvers.length) pendingVisualResolvers.shift()();

// E. `/undo` slash/palette & `undo_turn` resync/pop in `app.js`.
const ctrlK = { key: 'k', ctrlKey: true, metaKey: false, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
(winListeners.keydown || []).forEach(fn => fn(ctrlK));
const paletteUndoBtn = paletteList.children.find(b => b.textContent.includes('/undo'));
const hasPaletteUndo = Boolean(paletteUndoBtn);
if (paletteUndoBtn) {
  (paletteUndoBtn.listeners.click || []).forEach(fn => fn({ type: 'click', target: paletteUndoBtn, preventDefault() {} }));
}
inputEl.value = '/undo';
const submitEv = { type: 'submit', defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
composerForm.dispatchEvent(submitEv);
const leakedUndoPrompt = submittedOps.some(
  op => op && op.kind && op.kind.type === 'new_turn' && op.kind.text === '/undo'
);
assert(
  hasPaletteUndo && !leakedUndoPrompt,
  'app.js must wire /undo in palette and composer slash handler instead of leaking raw new_turn'
);
const sentUndoControl = submittedOps.some(
  op => op && op.kind && op.kind.type === 'control' && op.kind.command && op.kind.command.op === 'undo_turn'
);
assert(
  sentUndoControl,
  'app.js must submit { type: "control", command: { op: "undo_turn" } }, got: ' +
    JSON.stringify(submittedOps)
);

emitSurface(8, {
  type: 'control_applied',
  ok: true,
  command: { op: 'undo_turn' }
});

setImmediate(() => {
  const poppedAndSynced =
    reloadCount === 0 &&
    snapshotFetches > 0 &&
    !perfBody.textContent.includes('Zone-2 ctx14%') &&
    perfBody.textContent.includes('10000 (6000 cached / 4000 new)');
  assert(
    poppedAndSynced,
    'undo_turn / /undo must pop only turn 2, preserve turn 1 (10000), and reconcile via reload-less /api/v1/snapshot: reloadCount=' +
      reloadCount + ', snapshotFetches=' + snapshotFetches + ', perf=' + perfBody.textContent
  );
});
"#;

    let out = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(manifest_dir)
        .arg(&ssr_seed)
        .output()
        .expect("run node app.js verifier");
    assert!(
        out.status.success(),
        "app.js live verifier failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn strip_css_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 2..].find("*/") {
            rest = &rest[start + 2 + end + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn find_hex_colors(css: &str) -> Vec<String> {
    let bytes = css.as_bytes();
    let mut found = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let prev = if i == 0 { b' ' } else { bytes[i - 1] };
            if !prev.is_ascii_alphanumeric() && prev != b'_' && prev != b'&' {
                let mut end = i + 1;
                while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                }
                let len = end - (i + 1);
                let after = if end < bytes.len() { bytes[end] } else { b' ' };
                if matches!(len, 3 | 6 | 8)
                    && !after.is_ascii_alphanumeric()
                    && after != b'-'
                    && after != b'_'
                {
                    found.push(css[i..end].to_owned());
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    found
}

fn split_top_level_css_blocks(css: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let bytes = css.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some(rel_open) = css[pos..].find('{') else {
            break;
        };
        let open = pos + rel_open;
        let prelude = css[pos..open].trim().to_owned();
        let mut depth = 1usize;
        let mut cur = open + 1;
        while cur < bytes.len() && depth > 0 {
            match bytes[cur] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            cur += 1;
        }
        let body = css[open + 1..cur.saturating_sub(1)].to_owned();
        blocks.push((prelude, body));
        pos = cur;
    }
    blocks
}

fn normalize_selector(sel: &str) -> String {
    let mut out = String::new();
    for ch in sel.trim().chars() {
        if ch == '>' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            out.push('>');
            out.push(' ');
        } else if ch.is_ascii_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

fn parse_decls(body: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for decl in body.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_ascii_lowercase();
            if !key.is_empty() && !val.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

#[test]
fn app_css_enforces_color_scheme_zero_raw_hex_and_mobile_44px_tap_targets() {
    let raw_app_css = include_str!("../assets/app.css");
    let app_css = strip_css_comments(raw_app_css);
    let tokens_css = strip_css_comments(include_str!("../assets/tokens.css"));

    // 1. Zero raw `#` hex colors in `app.css`, and zero outside `:root` / `[data-theme=...]` in `tokens.css`.
    let app_hex = find_hex_colors(&app_css);
    assert!(
        app_hex.is_empty(),
        "app.css must contain zero raw `#` hex colors: {app_hex:?}"
    );
    for (prelude, body) in split_top_level_css_blocks(&tokens_css) {
        if !prelude.contains(":root") && !prelude.contains("[data-theme=") {
            let stray = find_hex_colors(&body);
            assert!(
                stray.is_empty(),
                "tokens.css block `{prelude}` outside :root/[data-theme] leaked hex: {stray:?}"
            );
        }
    }

    // 2. `[data-theme="dark"]` -> `color-scheme: dark;` and `[data-theme="warm-light"]` -> `color-scheme: light;` in `app.css`.
    let mut dark_scheme = None;
    let mut light_scheme = None;
    let mut mobile_props: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    for (prelude, body) in split_top_level_css_blocks(&app_css) {
        if prelude.starts_with("@media") && prelude.contains("max-width: 767px") {
            for (inner_sel, inner_body) in split_top_level_css_blocks(&body) {
                let decls = parse_decls(&inner_body);
                for raw_s in inner_sel.split(',') {
                    let norm = normalize_selector(raw_s);
                    let entry = mobile_props.entry(norm).or_default();
                    for (k, v) in &decls {
                        entry.insert(k.clone(), v.clone());
                    }
                }
            }
        } else if !prelude.starts_with('@') {
            let decls = parse_decls(&body);
            for raw_s in prelude.split(',') {
                let s = raw_s.trim();
                if s == "[data-theme=\"dark\"]"
                    && let Some(cs) = decls.get("color-scheme")
                {
                    dark_scheme = Some(cs.clone());
                }
                if s == "[data-theme=\"warm-light\"]"
                    && let Some(cs) = decls.get("color-scheme")
                {
                    light_scheme = Some(cs.clone());
                }
            }
        }
    }

    assert_eq!(
        dark_scheme.as_deref(),
        Some("dark"),
        "app.css [data-theme=\"dark\"] must declare `color-scheme: dark;`"
    );
    assert_eq!(
        light_scheme.as_deref(),
        Some("light"),
        "app.css [data-theme=\"warm-light\"] must declare `color-scheme: light;`"
    );

    // 3. `@media (max-width: 767px)` 44px tap targets.
    let get_prop = |candidates: &[&str], prop: &str| -> Option<String> {
        for cand in candidates {
            if let Some(val) = mobile_props.get(*cand).and_then(|m| m.get(prop)) {
                return Some(val.clone());
            }
        }
        None
    };

    assert_eq!(
        get_prop(
            &[
                ".sess-empty-fold > summary.sess-group-hdr",
                ".sess-empty-fold > summary",
                ".sess-empty-fold summary",
                "summary.sess-group-hdr",
            ],
            "min-height"
        )
        .as_deref(),
        Some("44px"),
        "mobile CSS must enforce `min-height: 44px` on `.sess-empty-fold > summary.sess-group-hdr`"
    );

    assert_eq!(
        get_prop(&[".cat-chip"], "min-height").as_deref(),
        Some("44px"),
        "mobile CSS must enforce `min-height: 44px` on `.cat-chip` (got {:?})",
        get_prop(&[".cat-chip"], "min-height")
    );
    assert_eq!(
        get_prop(&[".cat-chip"], "min-width").as_deref(),
        Some("44px"),
        "mobile CSS must enforce `min-width: 44px` on `.cat-chip`"
    );

    assert_eq!(
        get_prop(&["#wb-palette-in", ".wb-palette-in"], "min-height").as_deref(),
        Some("44px"),
        "mobile CSS must enforce `min-height: 44px` on `#wb-palette-in`"
    );

    assert_eq!(
        get_prop(
            &[
                ".setting-check",
                "input[data-confirm-nobars=\"1\"]",
                ".setting-check input[data-confirm-nobars=\"1\"]",
            ],
            "min-height"
        )
        .as_deref(),
        Some("44px"),
        "mobile CSS must enforce `min-height: 44px` on `.setting-check` / `input[data-confirm-nobars=\"1\"]`"
    );
}
