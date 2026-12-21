#![forbid(unsafe_code)]

//! Two-Room verifier suite for Milieu Web/Tablet/Mobile gateway dead-code purge,
//! state-machine/SSE/hydration correctness, SSR parity, and responsive UX overhaul.

mod gateway_support;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use gateway_support::{MockHexCoreDaemon, TempDirGuard, extract_session_cookie, send_http};
use milieu_gateway::{GatewayConfig, mint_pair_via_control, render_workspace_html, spawn_gateway};

fn extract_all_html_ids(html: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find(" id=\"") {
        let after = &rest[pos + 5..];
        if let Some(end) = after.find('"') {
            ids.push(after[..end].to_string());
            rest = &after[end + 1..];
        } else {
            break;
        }
    }
    ids
}

fn assert_no_duplicate_ids(html: &str, label: &str) {
    let ids = extract_all_html_ids(html);
    assert!(!ids.is_empty(), "{label}: expected non-empty HTML IDs");
    let mut seen = BTreeSet::new();
    for id in ids {
        assert!(seen.insert(id.clone()), "{label}: duplicate DOM id `{id}`");
    }
}

#[test]
fn pocket_deck_dead_code_and_orphaned_classes_purged() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !manifest_dir.join("assets/pocket.js").exists(),
        "assets/pocket.js must be deleted"
    );
    let app_js = include_str!("../assets/app.js");
    assert!(
        app_js.contains("navigator.serviceWorker.register('/sw.js')"),
        "app.js must fold in /sw.js service worker registration"
    );
    let app_css = include_str!("../assets/app.css");
    assert!(
        !app_css.contains(".led-err"),
        "unused .led-err CSS rule must be removed"
    );
    assert!(
        !app_css.contains(".wb-sheet-handle"),
        "fake .wb-sheet-handle drag pill must be removed"
    );

    let snap = r#"{
        "snapshot_seq": 9,
        "work_item_id": "1",
        "turn_status": "parked",
        "visible_records": [],
        "in_flight": {"turn_id": 7, "text": "Waiting for approval"},
        "parked": {
            "seq": 9,
            "work_item_id": "1",
            "type": "turn_parked",
            "turn_id": 7,
            "reason_summary": "Apply patch and run check",
            "approval": {
                "tool_name": "patch_apply",
                "rule_id": "r1",
                "canonical_args_json": "{}",
                "confirm_prompt": "Apply?",
                "target_path": "src/lib.rs",
                "command_preview": "git apply src/lib.rs.patch",
                "unified_diff": "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,1 +1,2 @@\n fn a() {}\n+fn b() {}\n",
                "digest": "abcd"
            }
        }
    }"#;
    let html = render_workspace_html(true, Some(snap), Some(1));
    assert_no_duplicate_ids(&html, "parked-session");
    for banned in [
        "Swipeable Hunk Deck",
        "class=\"b pt\"",
        "class=\"b\"",
        "class=\"mut\"",
        "hx-hunk-panel",
    ] {
        assert!(
            !html.contains(banned),
            "orphaned Pocket Deck token `{banned}` found"
        );
    }
    assert!(
        html.contains(">Allow Once</button>"),
        "warrant must label Allow Once"
    );
    assert!(
        html.contains("git apply src/lib.rs.patch") && html.contains("hx-hunk-deck"),
        "warrant card must show BOTH command_preview and unified_diff"
    );
}

#[test]
fn session_new_slug_collision_and_sse_inactive_work_item_stability() {
    let root = TempDirGuard::short("polish");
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

    let post_new = |body: &str| {
        send_http(
            addr,
            &format!(
                "POST /api/v1/sessions/new HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                addr.port(),
                body.len()
            ),
        )
    };

    // Punctuation sanitized by daemon: first creates "My_Task_", second collides on "My_Task_" and MUST NOT 504.
    let first = post_new(r#"{"name":"My Task!"}"#);
    assert_eq!(first.status, 200, "{}", first.body_str());
    let f_json: serde_json::Value = serde_json::from_str(&first.body_str()).expect("json");
    assert_eq!(f_json["name"], "My_Task_");

    let collide = post_new(r#"{"name":"My Task?"}"#);
    assert_eq!(
        collide.status,
        200,
        "slug collision must not 504: {}",
        collide.body_str()
    );
    let c_json: serde_json::Value = serde_json::from_str(&collide.body_str()).expect("json");
    assert_eq!(c_json["work_item_id"], f_json["work_item_id"]);

    // Rapid unnamed creations in the same second MUST produce distinct sessions.
    let u1 = post_new("{}");
    assert_eq!(u1.status, 200, "{}", u1.body_str());
    let u2 = post_new("{}");
    assert_eq!(u2.status, 200, "{}", u2.body_str());
    let u1_j: serde_json::Value = serde_json::from_str(&u1.body_str()).expect("u1 json");
    let u2_j: serde_json::Value = serde_json::from_str(&u2.body_str()).expect("u2 json");
    assert_ne!(
        u1_j["work_item_id"], u2_j["work_item_id"],
        "two rapid unnamed session_new calls must not collide"
    );

    // Prompt-derived Home composer session creation derives a human-readable slug.
    let from_prompt = post_new(r#"{"prompt":"Fix auth token refresh bug"}"#);
    assert_eq!(from_prompt.status, 200, "{}", from_prompt.body_str());
    let fp_j: serde_json::Value = serde_json::from_str(&from_prompt.body_str()).expect("fp json");
    let fp_name = fp_j["name"].as_str().unwrap_or("");
    assert!(
        fp_name.contains("fix") && fp_name.contains("auth"),
        "expected prompt-derived slug, got `{fp_name}`"
    );

    // Multi-tab InactiveWorkItem: active session is now != 1; SSE for work_item_id=1 emits `event: inactive`.
    let mut sse = TcpStream::connect(addr).expect("connect sse");
    sse.set_read_timeout(Some(Duration::from_secs(3)))
        .expect("timeout");
    sse.write_all(
        format!(
            "GET /api/v1/events?work_item_id=1&since_seq=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\n\r\n"
        )
        .as_bytes(),
    )
    .expect("write sse");
    sse.flush().expect("flush sse");

    let mut reader = BufReader::new(sse);
    let mut saw_inactive_event = false;
    let mut saw_active_wid_data = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if line.trim() == "event: inactive" {
            saw_inactive_event = true;
        }
        if saw_inactive_event && line.starts_with("data: ") && line.contains("active_work_item_id")
        {
            saw_active_wid_data = true;
            break;
        }
    }
    assert!(
        saw_inactive_event && saw_active_wid_data,
        "SSE must emit `event: inactive` with active_work_item_id instead of closing silently"
    );
}

#[test]
fn ssr_parity_hydration_handoff_tools_thought_steer_compaction_and_evidence() {
    let snap = r#"{
        "snapshot_seq": 22,
        "work_item_id": "7",
        "turn_status": "active",
        "model_id": "model-beta",
        "reasoning": "high",
        "posture": "auto-workspace",
        "telemetry": {"total_tokens": 12450, "kv_total_pct": 63, "turn_cost_uusd": 4200},
        "in_flight": {"turn_id": 42, "text": "Streaming partial...", "reasoning": "Inspecting module graph"},
        "visible_records": [
            {
                "id": 1,
                "seq": 2,
                "kind": "user_message",
                "content": "[Prior Session Handoff]\n## Current Target\nFinish parser.\n\n## Completed Since Last Session\nAdded lexer.\n\n## Current Blocker / Next Atomic Step\nNone.\n\n## Dead Ends Tried\nNone observed.\n\nFix nested bold italic parsing."
            },
            {
                "id": 2,
                "seq": 3,
                "kind": "tool_call_proposed",
                "tool_call_id": 11,
                "tool_name": "shell_exec",
                "concrete_args_json": "{\"cmd\":\"cargo test\"}"
            },
            {
                "id": 3,
                "seq": 4,
                "kind": "tool_call_settled",
                "tool_call_id": 11,
                "inline_preview": "{\"ok\":false,\"exit_code\":1,\"output\":\"assertion failed\"}",
                "is_error": false
            },
            {
                "id": 4,
                "seq": 5,
                "kind": "tool_call_proposed",
                "tool_call_id": 12,
                "tool_name": "fs_read",
                "concrete_args_json": "{\"path\":\"src/web.rs\"}"
            },
            {
                "id": 5,
                "seq": 6,
                "kind": "tool_call_settled",
                "tool_call_id": 12,
                "inline_preview": "{\"ok\":true,\"output\":\"fn render()\"}",
                "is_error": false
            },
            {
                "id": 6,
                "seq": 7,
                "kind": "steer_injected",
                "request_id": "99",
                "content": "Focus on inline parser only"
            },
            {
                "id": 7,
                "seq": 8,
                "kind": "compaction_summary",
                "summary_text": "Compacted 14 early turns into summary.",
                "covered_through_event": 6
            },
            {
                "id": 8,
                "seq": 9,
                "kind": "assistant_message",
                "visible_text": "Fixed the inline parser.",
                "reasoning_content": "Checked delimiter scanning edge cases.",
                "interrupted": false
            },
            {
                "id": 9,
                "seq": 10,
                "kind": "evidence_published",
                "turn_id": 41,
                "title": "Grounded citations (2)",
                "summary": "fs_read · 412B verified",
                "admission": "checked",
                "exit": {"code": 0}
            }
        ]
    }"#;

    let html = render_workspace_html(true, Some(snap), Some(7));
    assert_no_duplicate_ids(&html, "rich-session");
    assert!(!html.contains("style=\""), "no inline style= allowed");

    // Per-session hydration attributes & Stop turn_id.
    for needle in [
        "data-active-turn-id=\"42\"",
        "data-model-id=\"model-beta\"",
        "data-reasoning=\"high\"",
        "data-posture=\"auto-workspace\"",
        "data-has-turns=\"1\"",
        "12450",
        "63%",
        "$0.0042",
        "data-pct=\"65\"",
        ">Streaming</span>",
    ] {
        assert!(
            html.contains(needle),
            "missing hydration `{needle}` in HTML"
        );
    }

    // [Prior Session Handoff] collapsed out of .msg-user into disclosure.
    assert!(
        html.contains("Prior Session Handoff") && html.contains("data-role=\"handoff\""),
        "handoff preamble must be rendered as a collapsed disclosure"
    );
    let user_msg_block = html
        .split("class=\"msg msg-user\"")
        .nth(1)
        .and_then(|s| s.split("</article>").next())
        .expect("user_message block");
    assert!(
        user_msg_block.contains("Fix nested bold italic parsing.")
            && !user_msg_block.contains("## Dead Ends Tried"),
        "handoff preamble leaked into .msg-user bubble: {user_msg_block}"
    );

    // Paired tool_call_proposed + tool_call_settled: real names, err-txt ✕ on ok:false, ok-txt ✓ on ok:true, ▸ chevron.
    assert!(
        html.contains("shell_exec")
            && html.contains("<span class=\"err-txt\">✕</span>")
            && html.contains("fs_read")
            && html.contains("<span class=\"ok-txt\">✓</span>")
            && html.contains("tool-chev"),
        "paired tool rows missing real tool names, err/ok glyphs, or chevron"
    );

    // Historical Thought, steer_injected, compaction_summary, and EvidencePublished (no fake dev assertions).
    for needle in [
        "Checked delimiter scanning edge cases.",
        "Inspecting module graph",
        "Focus on inline parser only",
        "Compacted 14 early turns into summary.",
        "Grounded citations (2)",
        "fs_read · 412B verified",
    ] {
        assert!(html.contains(needle), "missing SSR record `{needle}`");
    }
    assert!(
        !html.contains("Tokens contract") && !html.contains("CSP style-src"),
        "static dev assertions must be removed from Evidence tab"
    );

    // Runs tab renders active session tool runs (not global session copy).
    let runs_html = html
        .split("id=\"wb-runs-list\"")
        .nth(1)
        .and_then(|s| s.split("</div></div>").next())
        .expect("runs panel");
    assert!(
        runs_html.contains("shell_exec") && runs_html.contains("fs_read"),
        "Runs tab must display active session tool runs: {runs_html}"
    );
}

#[test]
fn ux_surfaces_home_composer_empty_session_and_pair_theme() {
    // Unauthenticated /pair includes early /theme.js?v=10 to avoid Paper FOUC.
    let pair_html = render_workspace_html(false, None, None);
    assert!(
        pair_html.contains("/theme.js?v=10"),
        "/pair gate must load /theme.js?v=10 for theme sync"
    );
    assert!(!pair_html.contains("style=\""));

    // Home view has direct prompt composer, disabled/hidden session actions, zero duplicate IDs.
    let home_html = render_workspace_html(true, None, None);
    assert_no_duplicate_ids(&home_html, "home");
    for needle in [
        "id=\"wb-home-composer\"",
        "Start a new task…",
        "data-session-actions-sec=\"1\" hidden",
        "data-open-dialog=\"dlg-palette\"",
        "data-open-dialog=\"dlg-inspector\"",
        "data-trace-field=\"tokens\"",
        "No verified citations in this session yet.",
    ] {
        assert!(home_html.contains(needle), "Home missing `{needle}`");
    }
    assert!(
        !home_html.contains("wb-sheet-handle"),
        "Home must not render fake drag pills"
    );

    // Empty 0-turn session disables Compact Context, Undo Turn, steer, follow-up, and Send button.
    let empty_snap =
        r#"{"snapshot_seq":0,"work_item_id":"3","turn_status":"idle","visible_records":[]}"#;
    let empty_html = render_workspace_html(true, Some(empty_snap), Some(3));
    assert_no_duplicate_ids(&empty_html, "empty-session");
    for needle in [
        "data-stage-view=\"stream\"",
        "data-stage-view=\"diff\"",
        "id=\"wb-mobile-title\"",
        "data-lane=\"steer\" disabled",
        "data-lane=\"followup\" disabled",
        "id=\"wb-send-btn\" class=\"btn btn-accent\" disabled",
        "No verified citations in this session yet.",
        "No tool runs in this session yet.",
        "data-compact-zone2=\"50\" disabled",
        "data-undo-turn=\"1\" disabled",
    ] {
        assert!(
            empty_html.contains(needle),
            "empty session missing `{needle}`"
        );
    }

    // CSS contracts: full-width inspector selects, Paper backdrop scrim, >=44px mobile targets.
    let css = include_str!("../assets/app.css");
    for css_needle in [
        ".wb-inspector .setting-row",
        ".wb-inspector .setting-select",
        "[data-theme=\"warm-light\"] dialog.wb-sheet::backdrop",
        ".wb-tablet-only",
        ".kv-bar-fill[data-pct=\"100\"]",
    ] {
        assert!(css.contains(css_needle), "app.css missing `{css_needle}`");
    }
}

#[test]
fn node_verifies_ui_machine_markdown_retract_and_asset_syntax() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for asset in [
        "assets/theme.js",
        "assets/ui_machine.js",
        "assets/app.js",
        "assets/sw.js",
    ] {
        let out = Command::new("node")
            .arg("--check")
            .arg(manifest_dir.join(asset))
            .output()
            .expect("run node --check");
        assert!(
            out.status.success(),
            "node --check failed for {asset}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let script = r#"
const assert = require('assert');
const path = require('path');
const SM = require(path.resolve(process.argv[1], 'assets/ui_machine.js'));

// 1. prevTurnStatus restored on TURN_SUBMIT_ERR (no permanent 'sending' wedge on 409).
let st = SM.createInitialState({ view: 'session', wid: '5', turnStatus: 'idle', hasTurns: false });
st = SM.reduce(st, { type: 'TURN_SUBMIT_START' });
assert.strictEqual(st.turnStatus, 'sending');
assert.strictEqual(st.prevTurnStatus, 'idle');
st = SM.reduce(st, { type: 'TURN_SUBMIT_ERR', message: 'HTTP 409 conflict' });
assert.strictEqual(st.turnStatus, 'idle');
assert.strictEqual(st.turnOp, 'idle');
assert.strictEqual(st.prevTurnStatus, null);

// 2. Steer / follow-up lanes forbidden while idle/sealed, permitted while active/parked.
let idleLane = SM.reduce(st, { type: 'SET_LANE', lane: 'steer' });
assert.strictEqual(idleLane.lane, 'immediate');
let fuIdle = SM.reduce(st, { type: 'SET_LANE', lane: 'followup' });
assert.strictEqual(fuIdle.lane, 'immediate');
let act = SM.reduce(st, { type: 'SSE_EVENT', event: { type: 'turn_started', turn_id: 77 } });
assert.strictEqual(act.turnStatus, 'active');
assert.strictEqual(act.activeTurnId, 77);
assert.strictEqual(act.showStop, true);
assert.strictEqual(SM.reduce(act, { type: 'SET_LANE', lane: 'followup' }).lane, 'followup');

// 3. InactiveWorkItem state transition without reload war.
let inact = SM.reduce(act, { type: 'SESSION_INACTIVE', activeWid: '9' });
assert.strictEqual(inact.inactive, true);
assert.strictEqual(inact.inactiveActiveWid, '9');
let refocused = SM.reduce(inact, { type: 'SESSION_FOCUSED' });
assert.strictEqual(refocused.inactive, false);

// 4. Home cannot select Diff tab; stage view switches cleanly and resets to stream on submit.
let home = SM.createInitialState({ view: 'home', wid: '1', turnStatus: 'home' });
assert.strictEqual(SM.reduce(home, { type: 'MOBILE_TAB_SELECT', tab: 'diff' }).mobileTab, 'home');
let sessDiff = SM.reduce(act, { type: 'STAGE_VIEW_SELECT', view: 'diff' });
assert.strictEqual(sessDiff.stageView, 'diff');
assert.strictEqual(sessDiff.mobileTab, 'diff');
let afterSubmit = SM.reduce(sessDiff, { type: 'TURN_SUBMIT_START' });
assert.strictEqual(afterSubmit.stageView, 'stream');
assert.strictEqual(afterSubmit.mobileTab, 'stream');

// 5. Undo confirmation arm/cancel.
let armed = SM.reduce(act, { type: 'UNDO_ARM' });
assert.strictEqual(armed.undoArmed, true);
assert.strictEqual(SM.reduce(armed, { type: 'UNDO_CANCEL' }).undoArmed, false);

// 6. Per-seq retract matching milieu-core (retracts strictly seq > to_seq).
assert.strictEqual(typeof SM.retractDeltas, 'function', 'SM.retractDeltas must be exported');
const chunks = [
  { turnId: 42, seq: 10, kind: 'text', text: 'Keep ' },
  { turnId: 42, seq: 11, kind: 'text', text: 'drop1 ' },
  { turnId: 42, seq: 12, kind: 'reasoning', text: 'dropR' },
  { turnId: 42, seq: 9, kind: 'reasoning', text: 'keepR' }
];
const kept = SM.retractDeltas(chunks, 42, 10);
assert.strictEqual(kept.filter(c => c.kind === 'text').map(c => c.text).join(''), 'Keep ');
assert.strictEqual(kept.filter(c => c.kind === 'reasoning').map(c => c.text).join(''), 'keepR');

// 7. Nested bold + italic inline markdown parser.
assert.strictEqual(typeof SM.parseInlineMd, 'function', 'SM.parseInlineMd must be exported');
function toHtml(nodes) {
  return nodes.map(n => {
    if (n.type === 'text') return n.value;
    if (n.type === 'code') return '<code>' + n.value + '</code>';
    if (n.type === 'strong') return '<strong>' + toHtml(n.children) + '</strong>';
    if (n.type === 'em') return '<em>' + toHtml(n.children) + '</em>';
    if (n.type === 'link') return '<a href="' + n.href + '">' + toHtml(n.children) + '</a>';
    return '';
  }).join('');
}
const nested = '**The field is already using JEPA as a *component*, not a replacement.**';
assert.strictEqual(
  toHtml(SM.parseInlineMd(nested)),
  '<strong>The field is already using JEPA as a <em>component</em>, not a replacement.</strong>'
);
assert.strictEqual(
  toHtml(SM.parseInlineMd('*italic **bold** italic*')),
  '<em>italic <strong>bold</strong> italic</em>'
);
assert.strictEqual(
  toHtml(SM.parseInlineMd('***both*** and **a** + **b**')),
  '<strong><em>both</em></strong> and <strong>a</strong> + <strong>b</strong>'
);
assert.strictEqual(
  toHtml(SM.parseInlineMd('**code `*raw*` stay** and 2 * 3 * 4')),
  '<strong>code <code>*raw*</code> stay</strong> and 2 * 3 * 4'
);
assert.strictEqual(
  toHtml(SM.parseInlineMd('[**bold** *link*](https://example.com/x)')),
  '<a href="https://example.com/x"><strong>bold</strong> <em>link</em></a>'
);
assert.strictEqual(toHtml(SM.parseInlineMd('unclosed **bold stays')), 'unclosed **bold stays');

// 8. Safe callId matching (no querySelector crash on backslashes) and cross-session / UX guards.
const fs = require('fs');
const appJs = fs.readFileSync(path.resolve(process.argv[1], 'assets/app.js'), 'utf8');
assert(!appJs.includes('querySelector(\'[data-call-id="\''), 'upsertToolCard must not build unsafe selector string');
assert(!appJs.includes('dst.innerHTML = src.innerHTML'), 'dlg-inspector must not clone duplicate DOM IDs');
assert(!appJs.includes('activeSessionWid()).then(function (r) {\n        if (r.ok) window.location.reload()'), 'Undo Turn must target viewed state.wid, not daemon-global activeSessionWid()');
assert(appJs.includes('data-resolving'), 'warrant actions must guard in-flight double-tap with data-resolving');
assert(appJs.includes('ArrowDown') && appJs.includes('ArrowUp'), 'command palette must support ArrowDown/ArrowUp keyboard nav');
assert(appJs.includes('event: inactive') || appJs.includes("'inactive'"), 'SSE client must handle inactive event without reload loop');
"#;

    let out = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(manifest_dir)
        .output()
        .expect("run node verifier");
    assert!(
        out.status.success(),
        "node JS verifier failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn home_formats_human_readable_session_titles_and_relative_time() {
    let root = TempDirGuard::short("titles");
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

    // Create a timestamp-named session matching old auto-naming format.
    let body = r#"{"name":"session-1774382910"}"#;
    let created = send_http(
        addr,
        &format!(
            "POST /api/v1/sessions/new HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            addr.port(),
            body.len()
        ),
    );
    assert_eq!(created.status, 200, "{}", created.body_str());

    let home = send_http(
        addr,
        &format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(home.status, 200);
    let html = home.body_str();
    assert_no_duplicate_ids(&html, "home-with-sessions");
    assert!(
        !html.contains(">session-1774382910<"),
        "Home must humanize cryptic Unix timestamp session names: {html}"
    );
    assert!(
        html.contains("Default Session"),
        "Home must humanize `default` session name"
    );
    assert!(
        html.contains("ago") || html.contains("just now"),
        "Home session rows must include relative activity timestamps"
    );
}
