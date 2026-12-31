#![forbid(unsafe_code)]

//! Room-1 failing-first oracle for hostile-mobile SSE liveness (`EXP-04`),
//! viewport deadlock clamping (`EXP-05`), `/.well-known/milieu.json`, and cold-session probe bound.

mod gateway_support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use gateway_support::{MockHexCoreDaemon, TempDirGuard, extract_session_cookie, send_http};
use hexcore_protocol::{EventPayload, SequencedEvent, SessionInfo, TurnLifecycleStatus};
use milieu_gateway::{GatewayConfig, mint_pair_via_control, spawn_gateway};

fn start_paired_gateway(
    tag: &str,
) -> (
    TempDirGuard,
    MockHexCoreDaemon,
    milieu_gateway::GatewayHandle,
    String,
) {
    let root = TempDirGuard::short(tag);
    let d_sock = root.path().join("d.sock");
    let daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");
    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let pair = mint_pair_via_control(&ctrl_sock, None).expect("mint pair");
    let paired = send_http(
        gw.bound_addr(),
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_session_cookie(&paired);
    (root, daemon, gw, cookie)
}

#[test]
fn well_known_milieu_json_contract_and_security() {
    let (_root, _daemon, gw, _cookie) = start_paired_gateway("wk");
    let addr = gw.bound_addr();

    let ok = send_http(
        addr,
        "GET /.well-known/milieu.json HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(ok.status, 200, "body: {}", ok.body_str());
    assert_eq!(
        ok.header("Content-Type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(ok.header("Cache-Control"), Some("no-store"));
    assert!(ok.header("Content-Security-Policy").is_some());
    assert_eq!(ok.header("X-Content-Type-Options"), Some("nosniff"));
    assert_eq!(ok.header("Referrer-Policy"), Some("same-origin"));

    let val: serde_json::Value = serde_json::from_slice(&ok.body).expect("valid JSON");
    assert_eq!(val["ok"], serde_json::json!(true));
    assert_eq!(val["surface"], serde_json::json!("milieu-gateway"));
    assert_eq!(val["protocol"], serde_json::json!("hexcore-protocol"));
    assert_eq!(val["major"], serde_json::json!(1));
    assert_eq!(val["minor"], serde_json::json!(0));
    assert_eq!(val["daemon_reachable"], serde_json::json!(true));

    let bad_host = send_http(
        addr,
        "GET /.well-known/milieu.json HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(bad_host.status, 403);

    let bad_method = send_http(
        addr,
        "POST /.well-known/milieu.json HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(bad_method.status, 405);
}

#[test]
fn sse_emits_retry_heartbeat_and_resumes_via_last_event_id() {
    let (_root, daemon, gw, cookie) = start_paired_gateway("sse");
    let addr = gw.bound_addr();

    {
        let mut st = daemon.state.lock().expect("lock daemon");
        st.events.push(SequencedEvent {
            seq: 1,
            work_item_id: 1,
            payload: EventPayload::TurnStarted { turn_id: 1 },
        });
        st.events.push(SequencedEvent {
            seq: 2,
            work_item_id: 1,
            payload: EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("alpha-gapless"),
            },
        });
        st.next_seq = 3;
    }

    // Initial stream must emit `retry: 1500` and an immediate initial `event: heartbeat` on connect (< 1.2s).
    let mut stream = TcpStream::connect(addr).expect("connect SSE");
    stream
        .set_read_timeout(Some(Duration::from_millis(1200)))
        .expect("timeout");
    write!(
        stream,
        "GET /api/v1/events?work_item_id=1&since_seq=2 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nAccept: text/event-stream\r\n\r\n"
    )
    .expect("write SSE request");
    stream.flush().expect("flush");

    let mut reader = BufReader::new(stream);
    let mut saw_retry = false;
    let mut saw_heartbeat = false;
    let deadline = Instant::now() + Duration::from_millis(1200);
    let mut transcript = String::new();
    while Instant::now() < deadline && !(saw_retry && saw_heartbeat) {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                transcript.push_str(&line);
                if line.trim() == "retry: 1500" {
                    saw_retry = true;
                }
                if line.trim() == "event: heartbeat" {
                    saw_heartbeat = true;
                }
            }
            Err(_) => break,
        }
    }
    assert!(saw_retry, "SSE missing `retry: 1500`:\n{transcript}");
    assert!(
        saw_heartbeat,
        "SSE missing `event: heartbeat` within 7s:\n{transcript}"
    );
    drop(reader);

    // Push seq 3 and resume with Last-Event-ID: 2 (without since_seq query).
    {
        let mut st = daemon.state.lock().expect("lock daemon");
        st.events.push(SequencedEvent {
            seq: 3,
            work_item_id: 1,
            payload: EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("resume-seq-3"),
            },
        });
        st.next_seq = 4;
    }
    let mut stream2 = TcpStream::connect(addr).expect("connect SSE 2");
    stream2
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout 2");
    write!(
        stream2,
        "GET /api/v1/events?work_item_id=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nLast-Event-ID: 2\r\nAccept: text/event-stream\r\n\r\n"
    )
    .expect("write SSE 2");
    stream2.flush().expect("flush 2");

    let mut reader2 = BufReader::new(stream2);
    let mut caught_up = false;
    let deadline2 = Instant::now() + Duration::from_secs(3);
    let mut transcript2 = String::new();
    while Instant::now() < deadline2 && !caught_up {
        let mut line = String::new();
        match reader2.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                transcript2.push_str(&line);
                if line.contains("resume-seq-3") {
                    caught_up = true;
                }
            }
            Err(_) => break,
        }
    }
    assert!(
        caught_up,
        "Last-Event-ID: 2 resume did not emit seq 3:\n{transcript2}"
    );
}

#[test]
fn cold_home_bounds_synchronous_snapshot_probes() {
    let (_root, daemon, gw, cookie) = start_paired_gateway("cold");
    {
        let mut st = daemon.state.lock().expect("lock daemon");
        st.sessions.clear();
        for wid in 1..=20u128 {
            st.sessions.push(SessionInfo {
                work_item_id: wid,
                name: format!("cold-session-{wid}"),
                model_id: String::from("model-alpha"),
                active: wid == 1,
                turn_status: TurnLifecycleStatus::Idle,
                created_ms: 1_700_000_000_000 + wid as u64,
                last_activity_ms: 1_700_000_000_000 + wid as u64,
                parked_seq: None,
            });
        }
        st.snapshot_count = 0;
    }
    let reply = send_http(
        gw.bound_addr(),
        &format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(reply.status, 200);
    let probes = daemon.state.lock().expect("lock daemon").snapshot_count;
    assert!(
        probes <= 4,
        "cold GET / with 20 unprobed sessions issued {probes} Snapshot probes (max 4)"
    );
}

#[test]
fn css_clamps_warrants_independently_with_sticky_actions() {
    let css_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app.css");
    let css = std::fs::read_to_string(&css_path).expect("read app.css");
    for selector in [".warrant-cmd", ".warrant-card .hx-hunk-deck"] {
        let block = extract_css_block(&css, selector)
            .unwrap_or_else(|| panic!("missing CSS block for `{selector}`"));
        for req in [
            "max-height: 45dvh",
            "overflow-y: auto",
            "overscroll-behavior: contain",
        ] {
            assert!(
                block.contains(req),
                "CSS block `{selector}` missing `{req}`:\n{block}"
            );
        }
    }
    let actions = extract_css_block(&css, ".warrant-actions")
        .expect("missing CSS block for `.warrant-actions`");
    assert!(
        actions.contains("position: sticky"),
        ".warrant-actions missing position: sticky"
    );
    assert!(
        actions.contains("bottom: 0"),
        ".warrant-actions missing bottom: 0"
    );
}

fn extract_css_block<'a>(css: &'a str, selector: &str) -> Option<&'a str> {
    let pos = css.find(selector)?;
    let open = css[pos..].find('{')? + pos;
    let close = css[open..].find('}')? + open + 1;
    Some(&css[open..close])
}

#[test]
fn node_js_hostile_mobile_state_machine_and_app_invariants() {
    let node_bin = Command::new("node").arg("--version").output();
    if node_bin.is_err() {
        let ci = std::env::var("CI").is_ok_and(|v| v == "true" || v == "1");
        assert!(!ci, "node binary required in CI (fail-closed)");
        return;
    }

    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let app_js = std::fs::read_to_string(assets_dir.join("app.js")).expect("read app.js");
    let ui_machine_js =
        std::fs::read_to_string(assets_dir.join("ui_machine.js")).expect("read ui_machine.js");
    assert!(
        !app_js.contains("window.location.reload("),
        "app.js must never call window.location.reload("
    );
    for forbidden_persona in ["'runner'", "'arbiter'", "'sidecar'", "'tie_breaker'"] {
        assert!(
            !app_js.contains(forbidden_persona),
            "app.js leaked retired persona literal {forbidden_persona}"
        );
    }
    assert!(
        !ui_machine_js.to_ascii_lowercase().contains("fireworks"),
        "ui_machine.js leaked vendor-specific prefix rule"
    );
    for needle in [
        "pagehide",
        "beforeunload",
        "visibilitychange",
        "LIVE_MD_MIN_MS = 48",
        "25000",
    ] {
        assert!(app_js.contains(needle), "app.js missing `{needle}`");
    }

    let ui_machine_path = assets_dir.join("ui_machine.js");
    let script = r#"
const assert = require('node:assert/strict');
const SM = require(process.argv[1]);

// 1. Incremental Markdown splitting equivalence across 500 random chunk-split schedules + perf bound.
assert.equal(typeof SM.splitStreamingMarkdownIncremental, 'function', 'missing splitStreamingMarkdownIncremental');
let unit = 'Paragraph **bold** with `code`.\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn f() { return; }\n```\n\n';
let doc = unit.repeat(1050);
assert.ok(doc.length > 100000);
let seed = 0x123456789abcdef1n;
function nextRand(mod) {
  seed += 0x9e3779b97f4a7c15n;
  let z = seed;
  z = BigInt.asUintN(64, (z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n);
  z = BigInt.asUintN(64, (z ^ (z >> 27n)) * 0x94d049bb133111ebn);
  return Number(BigInt.asUintN(64, z ^ (z >> 31n)) % BigInt(mod));
}
let sample = unit.repeat(8);
let sampleFull = SM.splitStreamingMarkdownBlocks(sample);
for (let i = 0; i < 500; i += 1) {
  let cursor = 0;
  let offset = 0;
  let collected = [];
  while (cursor < sample.length) {
    let step = 1 + nextRand(Math.max(1, Math.min(200, sample.length - cursor)));
    cursor = Math.min(sample.length, cursor + step);
    let inc = SM.splitStreamingMarkdownIncremental(sample.slice(0, cursor), offset);
    for (let k = 0; k < inc.committedBlocks.length; k += 1) {
      collected.push(inc.committedBlocks[k]);
    }
    offset = inc.nextOffset;
  }
  let tailRes = SM.splitStreamingMarkdownBlocks(sample.slice(offset));
  for (let k = 0; k < tailRes.committedBlocks.length; k += 1) {
    collected.push(tailRes.committedBlocks[k]);
  }
  assert.deepEqual(collected, sampleFull.committedBlocks);
  assert.equal(tailRes.tail, sampleFull.tail);
}
let t0 = Date.now();
let off = 0;
let base = doc.slice(0, doc.length - 400);
for (let j = 0; j < 200; j += 1) {
  let cur = base + 'tok' + j + ' ';
  let res = SM.splitStreamingMarkdownIncremental(cur, off);
  off = res.nextOffset;
}
let elapsed = Date.now() - t0;
assert.ok(elapsed < 40, '200 incremental tail flushes took ' + elapsed + 'ms (>= 40ms)');

// 1b. CRLF split between \r and \n, plus 4-space indented fence must NOT close an open fence (CommonMark).
let crlfDoc = 'Line one\r\n\r\n```rust\r\nlet x = 1;\r\n    ```\r\nstill inside\r\n```\r\n\r\nafter\r\n';
let crlfFull = SM.splitStreamingMarkdownBlocks(crlfDoc);
let crLfSplitPos = crlfDoc.indexOf('\r\n') + 1;
let step1 = SM.splitStreamingMarkdownIncremental(crlfDoc.slice(0, crLfSplitPos), 0);
let step2 = SM.splitStreamingMarkdownIncremental(crlfDoc, step1.nextOffset);
let crlfCollected = step1.committedBlocks.concat(step2.committedBlocks);
assert.deepEqual(crlfCollected, crlfFull.committedBlocks, 'CRLF split mismatch');
assert.equal(step2.tail, crlfFull.tail, 'CRLF tail mismatch');
assert.ok(
  crlfFull.committedBlocks.some(b => b.includes('    ```') && b.includes('still inside')),
  '4-space indented fence line must not close an open fence per CommonMark'
);

// 2. LIFO modal focus stack ownership.
assert.equal(typeof SM.pushModal, 'function', 'missing pushModal');
assert.equal(typeof SM.popModal, 'function', 'missing popModal');
let stack = [];
stack = SM.pushModal(stack, '#dlg-sessions');
stack = SM.pushModal(stack, '#dlg-palette');
assert.equal(stack[stack.length - 1], '#dlg-palette');
let popped = SM.popModal(stack, '#dlg-palette');
assert.equal(popped.stack[popped.stack.length - 1], '#dlg-sessions');
assert.equal(popped.restore, '#dlg-sessions');
let outOfOrder = SM.popModal(stack, '#dlg-sessions');
assert.equal(outOfOrder.stack[outOfOrder.stack.length - 1], '#dlg-palette');

// 3. SSE stale detection (25s default matching 15s long-poll heartbeats) and exponential backoff schedule.
assert.equal(typeof SM.isSseStale, 'function', 'missing isSseStale');
assert.equal(typeof SM.nextSseBackoffMs, 'function', 'missing nextSseBackoffMs');
assert.equal(SM.isSseStale(1000, 25999), false);
assert.equal(SM.isSseStale(1000, 26000), true);
assert.equal(SM.isSseStale(1000, 10999, 10000), false);
assert.equal(SM.isSseStale(1000, 11000, 10000), true);
assert.equal(SM.normalizeProfileSlug('accounts/vendor-x/models/clotho-edge-4b'), 'clotho-edge-4b');
assert.equal(SM.normalizeProfileSlug('accounts/vendor-x/routers/lachesis-router'), 'lachesis-router');
let b0 = SM.nextSseBackoffMs(0);
let b1 = SM.nextSseBackoffMs(1);
let b2 = SM.nextSseBackoffMs(2);
let b3 = SM.nextSseBackoffMs(3);
assert.equal(b0.delayMs >= 1000 && b0.delayMs <= 1500, true);
assert.equal(b1.delayMs >= 2000 && b1.delayMs <= 2500, true);
assert.equal(b2.delayMs >= 4000 && b2.delayMs <= 4500, true);
assert.equal(b0.fallbackSnapshot, false);
assert.equal(b3.fallbackSnapshot, true);
"#;
    let out = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&ui_machine_path)
        .output()
        .expect("run node oracle");
    assert!(
        out.status.success(),
        "node JS oracle failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
