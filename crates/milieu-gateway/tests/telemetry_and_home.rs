#![forbid(unsafe_code)]

//! Verifier suite for FabricO11y Spindle telemetry forwarding, `[hidden]` CSS safety,
//! Default Home Screen routing, and secret-free HTTP request logging.

mod gateway_support;

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gateway_support::{MockHexCoreDaemon, TempDirGuard, extract_session_cookie, send_http};
use milieu_gateway::{GatewayConfig, mint_pair_via_control, resolve_spindle_socket, spawn_gateway};

struct MockSpindle {
    frames: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockSpindle {
    fn start(sock_path: &Path) -> Self {
        let _ = std::fs::remove_file(sock_path);
        if let Some(parent) = sock_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let listener = UnixListener::bind(sock_path).expect("bind mock spindle UDS");
        listener.set_nonblocking(true).expect("nonblocking");
        let frames = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let frames_bg = Arc::clone(&frames);
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                        while !stop_bg.load(Ordering::Acquire) {
                            let mut hdr = [0u8; 4];
                            match stream.read_exact(&mut hdr) {
                                Ok(()) => {}
                                Err(e)
                                    if matches!(
                                        e.kind(),
                                        std::io::ErrorKind::WouldBlock
                                            | std::io::ErrorKind::TimedOut
                                    ) =>
                                {
                                    continue;
                                }
                                Err(_) => break,
                            }
                            let len = u32::from_be_bytes(hdr) as usize;
                            assert!(len > 0 && len <= 65_536, "invalid frame len {len}");
                            let mut body = vec![0u8; len];
                            if stream.read_exact(&mut body).is_err() {
                                break;
                            }
                            let text = String::from_utf8(body).expect("utf8 frame");
                            frames_bg.lock().expect("lock frames").push(text);
                            let reply = br#"{"ok":true}"#;
                            let rlen = (reply.len() as u32).to_be_bytes();
                            let _ = stream.write_all(&rlen);
                            let _ = stream.write_all(reply);
                            let _ = stream.flush();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            frames,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockSpindle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[test]
fn app_css_enforces_hidden_attribute_rule() {
    let css = include_str!("../assets/app.css");
    assert!(
        css.contains("[hidden]") && css.contains("display: none"),
        "app.css must enforce [hidden] {{ display: none !important; }} so flex rules cannot leak hidden banners/views"
    );
    let sw = include_str!("../assets/sw.js");
    assert!(
        !sw.contains("'milieu-workbench-v2'"),
        "sw.js cache version must be bumped past milieu-workbench-v2"
    );
    let mobile_css = css
        .split("@media (max-width: 767px)")
        .nth(1)
        .expect("app.css must define @media (max-width: 767px)");
    assert!(
        mobile_css.contains(".wb-rail, .wb-inspector") && mobile_css.contains("display: none"),
        "mobile media query must hide .wb-rail and .wb-inspector so panes do not stack on phones"
    );
    assert!(
        css.contains("dialog.wb-sheet[open]")
            && css.contains("flex-direction: column")
            && css.contains("safe-area-inset-bottom"),
        "app.css must make open sheets flex columns with safe-area-inset-bottom scroll padding"
    );
    assert!(
        !css.contains("width: 100vw;") && !mobile_css.contains("width: 100vw;"),
        "app.css must use width: 100% instead of 100vw to avoid horizontal viewport overflow"
    );
}

#[test]
fn authenticated_root_renders_home_and_query_renders_session() {
    let root = TempDirGuard::short("home");
    let d_sock = root.path().join("d.sock");
    let _daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    let pair = mint_pair_via_control(&ctrl_sock, None).expect("mint pair");
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_session_cookie(&paired);

    // Default GET / renders the Home screen, NOT a hardcoded session transcript.
    let home = send_http(
        addr,
        &format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(home.status, 200);
    let home_html = home.body_str();
    assert!(home_html.contains("data-view=\"home\""), "{home_html}");
    assert!(home_html.contains("data-new-session"), "{home_html}");
    assert!(home_html.contains("wb-home-sessions"), "{home_html}");
    assert!(!home_html.contains("style=\""), "{home_html}");
    assert!(!home_html.contains("wb-park-badge"), "{home_html}");
    assert!(!home_html.contains("msg-asst"), "{home_html}");

    // Explicit GET /?work_item_id=1 renders the session workbench view.
    let sess = send_http(
        addr,
        &format!(
            "GET /?work_item_id=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(sess.status, 200);
    let sess_html = sess.body_str();
    assert!(sess_html.contains("data-view=\"session\""), "{sess_html}");
    assert!(sess_html.contains("data-work-item-id=\"1\""), "{sess_html}");
    assert!(sess_html.contains("id=\"wb-stream\""), "{sess_html}");
    assert!(!sess_html.contains("style=\""), "{sess_html}");
}

#[test]
fn spindle_telemetry_sends_framed_v2_json_and_strips_secrets() {
    assert!(resolve_spindle_socket(Some(Path::new("/tmp/spindle.sock"))).is_none());
    assert!(resolve_spindle_socket(Some(Path::new("/dev/shm/spindle.sock"))).is_none());

    let root = TempDirGuard::short("spin");
    let d_sock = root.path().join("d.sock");
    let _daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    // Place the mock Spindle socket outside `/tmp`, `/dev/shm`, and `/run/shm`
    // so the test also passes on CI hosts where `/data/tmp` does not exist.
    let spindle_base = if Path::new("/data/tmp").is_dir() {
        root.path().to_path_buf()
    } else if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        std::path::PathBuf::from(xdg).join(format!("m-sp-{}", std::process::id()))
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        std::path::PathBuf::from(home).join(format!(".m-sp-{}", std::process::id()))
    } else {
        std::path::PathBuf::from(format!("/var/tmp/m-sp-{}", std::process::id()))
    };
    let spindle_sock = spindle_base.join("spindle.sock");
    let spindle = MockSpindle::start(&spindle_sock);

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    cfg.spindle_socket_path = Some(spindle_sock.clone());
    let mut gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    let pair = mint_pair_via_control(&ctrl_sock, None).expect("mint pair");
    let _ = send_http(
        addr,
        &format!(
            "GET /?code={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.pair_code
        ),
    );
    let form = format!("code={}", pair.pair_code);
    let paired = send_http(
        addr,
        &format!(
            "POST /pair HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}",
            form.len()
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_session_cookie(&paired);
    let cookie_val = cookie.strip_prefix("milieu_session=").unwrap_or(&cookie);

    let _ = send_http(
        addr,
        &format!(
            "GET /api/v1/sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if spindle.frames.lock().expect("lock frames").len() >= 4 {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    gw.shutdown();

    let frames = spindle.frames.lock().expect("lock frames").clone();
    drop(spindle);
    if spindle_base != root.path() && spindle_base.exists() {
        let _ = std::fs::remove_dir_all(&spindle_base);
    }
    assert!(!frames.is_empty(), "expected Spindle v2 frames");

    let mut saw_log = false;
    let mut saw_metric = false;
    let mut saw_started = false;
    for raw in &frames {
        assert!(
            !raw.ends_with('\n'),
            "Spindle frame must not end in newline"
        );
        assert!(
            !raw.contains(&pair.pair_code),
            "Spindle frame leaked pair code: {raw}"
        );
        assert!(
            !raw.contains(&pair.ticket),
            "Spindle frame leaked pair ticket: {raw}"
        );
        assert!(
            !raw.contains(cookie_val),
            "Spindle frame leaked session cookie: {raw}"
        );

        let val: serde_json::Value = serde_json::from_str(raw).expect("valid v2 JSON");
        assert_eq!(val["version"], 2, "{raw}");
        assert_eq!(val["registry"], "fabrico11y/2", "{raw}");
        assert_eq!(val["identity"]["producer"], "milieu-gateway", "{raw}");
        assert!(
            val["identity"]["sequence"].as_u64().unwrap_or(0) >= 1,
            "{raw}"
        );
        assert_eq!(val["resource"], "milieu-gateway", "{raw}");
        match val["data"]["kind"].as_str() {
            Some("json_log") => {
                saw_log = true;
                if val["data"]["fields"]["event"] == "gateway_started" {
                    saw_started = true;
                }
            }
            Some("metric") => {
                if val["data"]["name"] == "milieu.http.requests" {
                    saw_metric = true;
                }
            }
            other => panic!("unexpected observation kind {other:?}: {raw}"),
        }
    }
    assert!(saw_log, "expected at least one json_log frame");
    assert!(saw_started, "expected gateway_started log frame");
    assert!(saw_metric, "expected milieu.http.requests metric frame");
}

#[test]
fn submit_assigns_epoch_seeded_monotonic_request_ids() {
    let root = TempDirGuard::short("reqid");
    let d_sock = root.path().join("d.sock");
    let _daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    let pair = mint_pair_via_control(&ctrl_sock, None).expect("mint pair");
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_session_cookie(&paired);

    let body = r#"{"work_item_id":"1","kind":{"type":"steer","text":"first"}}"#;
    let r1 = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            addr.port(),
            body.len()
        ),
    );
    assert_eq!(r1.status, 200, "{}", r1.body_str());
    let j1: serde_json::Value = serde_json::from_str(&r1.body_str()).expect("json r1");
    let id1: u128 = j1["request_id"]
        .as_str()
        .expect("request_id string")
        .parse()
        .expect("u128");

    let r2 = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            addr.port(),
            body.len()
        ),
    );
    assert_eq!(r2.status, 200, "{}", r2.body_str());
    let j2: serde_json::Value = serde_json::from_str(&r2.body_str()).expect("json r2");
    let id2: u128 = j2["request_id"]
        .as_str()
        .expect("request_id string")
        .parse()
        .expect("u128");

    assert!(
        id1 >= 1_000_000_000_000,
        "expected epoch-seeded request_id >= 1e12, got {id1}"
    );
    assert!(
        id2 > id1,
        "expected strictly increasing ids: {id1} vs {id2}"
    );
}

#[test]
fn app_js_handles_flat_sse_streaming_events_and_sw_bumped() {
    let js = include_str!("../assets/app.js");
    assert!(
        !js.contains("var p = msg.payload || {};"),
        "app.js must not drop flat hexcore-protocol SSE events"
    );
    for ev in [
        "turn_started",
        "reasoning_delta",
        "text_delta",
        "retract",
        "tool_call_card",
        "runtime_telemetry",
        "turn_done",
        "control_applied",
    ] {
        assert!(js.contains(ev), "app.js missing SSE handler for `{ev}`");
    }
    let sw = include_str!("../assets/sw.js");
    assert!(
        !sw.contains("'milieu-workbench-v3'"),
        "sw.js cache version must be bumped past milieu-workbench-v3"
    );
    for needle in [
        "md-table-wrap",
        "md-h",
        "createElement('ol')",
        "createElement('em')",
    ] {
        assert!(
            js.contains(needle),
            "app.js missing safe-DOM Markdown feature `{needle}`"
        );
    }
    let css = include_str!("../assets/app.css");
    assert!(
        css.contains(".md-table-wrap") && css.contains("overflow-x: auto"),
        "app.css must wrap Markdown tables with overflow-x: auto for mobile"
    );
}

#[test]
fn models_atomic_sessions_settings_ui_and_state_machine_contract() {
    let root = TempDirGuard::short("sm");
    let d_sock = root.path().join("d.sock");
    let _daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    // Unauthenticated /api/v1/models fails closed.
    let unauth_models = send_http(
        addr,
        "GET /api/v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(unauth_models.status, 401);

    let pair = mint_pair_via_control(&ctrl_sock, None).expect("mint pair");
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_session_cookie(&paired);

    // Authenticated /api/v1/models returns mock models + active_model_id.
    let models = send_http(
        addr,
        &format!(
            "GET /api/v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(models.status, 200, "{}", models.body_str());
    let mj: serde_json::Value = serde_json::from_str(&models.body_str()).expect("models json");
    assert_eq!(mj["active_model_id"], "model-alpha");
    assert!(mj["models"].as_array().is_some_and(|a| a.len() == 2));

    // Atomic POST /api/v1/sessions/new works from Home without work_item_id.
    let new_body = r#"{"name":"work-sm"}"#;
    let created = send_http(
        addr,
        &format!(
            "POST /api/v1/sessions/new HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{new_body}",
            addr.port(),
            new_body.len()
        ),
    );
    assert_eq!(created.status, 200, "{}", created.body_str());
    let cj: serde_json::Value = serde_json::from_str(&created.body_str()).expect("created json");
    assert_eq!(cj["ok"], true);
    assert_eq!(cj["name"], "work-sm");
    assert_eq!(cj["work_item_id"], "2");

    // Atomic POST /api/v1/sessions/switch switches back to default (#1).
    let sw_body = r#"{"work_item_id":"1"}"#;
    let switched = send_http(
        addr,
        &format!(
            "POST /api/v1/sessions/switch HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sw_body}",
            addr.port(),
            sw_body.len()
        ),
    );
    assert_eq!(switched.status, 200, "{}", switched.body_str());
    let swj: serde_json::Value = serde_json::from_str(&switched.body_str()).expect("switch json");
    assert_eq!(swj["ok"], true);
    assert_eq!(swj["work_item_id"], "1");

    // Both Home and Session HTML expose global error banner, Settings dialog, controls, and ?v=20.
    for path in ["/", "/?work_item_id=1"] {
        let resp = send_http(
            addr,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
            ),
        );
        assert_eq!(resp.status, 200, "{path}");
        let html = resp.body_str();
        for needle in [
            "id=\"wb-error-banner\"",
            "class=\"btn-ghost meta mono wb-tablet-only\" data-open-dialog=\"dlg-settings\"",
            "class=\"btn-ghost meta mono wb-tablet-only\" data-open-dialog=\"dlg-inspector\"",
            "id=\"dlg-settings\"",
            "data-setting=\"model\"",
            "data-setting=\"reasoning\"",
            "data-setting=\"posture\"",
            "data-theme-set=\"dark\"",
            "data-theme-set=\"warm-light\"",
            "data-compact-zone2",
            "data-undo-turn",
            "Profile &amp; Reasoning",
            "aria-label=\"Profile\"",
            "data-trace-field=\"profile\"",
            "/theme.js?v=20",
            "?v=20",
        ] {
            assert!(html.contains(needle), "{path} missing `{needle}`");
        }
        assert!(
            !html.contains("?v=19") && !html.contains("?v=11") && !html.contains("?v=10"),
            "{path} must not reference stale asset versions"
        );
        assert!(
            !html.contains("Model &amp; Reasoning"),
            "{path} must replace raw Model & Reasoning header with Profile & Reasoning"
        );
        assert!(
            !html.contains("/pocket.js"),
            "{path} must not reference purged /pocket.js"
        );
        assert!(
            !html.contains("data-lane="),
            "{path} must not render manual data-lane selectors"
        );
        let dlg_settings = html
            .split("id=\"dlg-settings\"")
            .nth(1)
            .and_then(|s| s.split("</dialog>").next())
            .expect("dlg-settings HTML");
        assert!(
            !dlg_settings.contains("Tokens contract"),
            "dlg-settings must not duplicate Inspector Evidence Runtime & Security block"
        );
        assert!(!html.contains("style=\""), "{path} leaked inline style");
        if path == "/?work_item_id=1" {
            assert!(html.contains("id=\"wb-stop-btn\" class=\"btn btn-err\" hidden"));
        }
    }

    // State machine module served with explicit reducers.
    let sm = send_http(
        addr,
        "GET /ui_machine.js HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(sm.status, 200);
    let sm_js = sm.body_str();
    for sym in ["reduceSessionOp", "reduceTurnState", "reduceViewState"] {
        assert!(sm_js.contains(sym), "ui_machine.js missing `{sym}`");
    }

    let sw = include_str!("../assets/sw.js");
    assert!(
        sw.contains("milieu-workbench-v20") && !sw.contains("milieu-workbench-v19"),
        "sw.js cache version must be milieu-workbench-v20"
    );
    assert!(
        sw.contains("/ui_machine.js")
            && sw.contains("/theme.js")
            && sw.contains("ignoreSearch: true"),
        "sw.js must cache /ui_machine.js + /theme.js and match with ignoreSearch: true"
    );
    assert!(
        !sw.contains("/pocket.js") && !sw.contains("'/pocket'"),
        "sw.js must not reference purged /pocket routes"
    );
}

#[test]
fn render_workspace_html_deduplicates_in_flight_matching_last_assistant_message() {
    let dup = "grounding this with the local canon probe.";
    let snap = format!(
        r#"{{"work_item_id":"1","snapshot_seq":5,"turn_status":"parked","visible_records":[{{"kind":"assistant_message","visible_text":"{dup}"}}],"in_flight":{{"turn_id":1,"text":"{dup}"}}}}"#
    );
    let html = milieu_gateway::render_workspace_html(true, Some(&snap), Some(1));
    assert_eq!(
        html.matches(dup).count(),
        1,
        "in_flight text matching last assistant_message must render only once: {html}"
    );
    let sm_js = include_str!("../assets/ui_machine.js");
    assert!(
        sm_js.contains("already active") && sm_js.contains("parked"),
        "ui_machine.js TURN_SUBMIT_ERR must preserve active/parked state instead of clobbering to error"
    );
}

#[test]
fn session_meta_updates_after_new_turn_and_respects_tz_cookie() {
    let root = TempDirGuard::short("tz");
    let d_sock = root.path().join("d.sock");
    let _daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    let pair = mint_pair_via_control(&ctrl_sock, None).expect("mint pair");
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    let cookie = extract_session_cookie(&paired);

    // Prime SessionMetaStore while session #1 is empty/idle.
    let first = send_http(
        addr,
        &format!(
            "GET /api/v1/sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(first.status, 200);
    let fj: serde_json::Value = serde_json::from_str(&first.body_str()).expect("first sessions");
    assert_eq!(fj["sessions"][0]["category"], "empty");

    // Submit a code prompt on session #1; cached summary must update instead of staying frozen.
    let sub_body = r#"{"work_item_id":"1","kind":{"type":"new_turn","text":"can you fix auth.rs compile bug"}}"#;
    let sub = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sub_body}",
            addr.port(),
            sub_body.len()
        ),
    );
    assert_eq!(sub.status, 200, "{}", sub.body_str());

    let second = send_http(
        addr,
        &format!(
            "GET /api/v1/sessions HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(second.status, 200);
    let sj: serde_json::Value = serde_json::from_str(&second.body_str()).expect("second sessions");
    assert_eq!(sj["sessions"][0]["category"], "code");
    assert!(
        sj["sessions"][0]["turn_count"].as_u64().unwrap_or(0) >= 1,
        "turn_count must advance after new_turn: {sj}"
    );
    assert_eq!(
        sj["sessions"][0]["display_title"],
        "Fix auth.rs compile bug"
    );

    // Mock daemon timestamp 1_700_000_000_000 is 2023-11-14T22:13:20Z.
    // With milieu_tz=-180 (UTC+3), SSR must shift past midnight to 2023-11-15.
    let shifted = send_http(
        addr,
        &format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}; milieu_tz=-180\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(shifted.status, 200);
    assert!(
        shifted.body_str().contains("2023-11-15"),
        "SSR must honor milieu_tz cookie for date formatting"
    );
}
