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
    // Unauthenticated /pair includes early /theme.js?v=20 to avoid Paper FOUC.
    let pair_html = render_workspace_html(false, None, None);
    assert!(
        pair_html.contains("/theme.js?v=20") && !pair_html.contains("?v=19"),
        "/pair gate must load /theme.js?v=20 for theme sync"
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

    // Empty 0-turn session disables Compact Context, Undo Turn, and Send button with zero lane selectors.
    let empty_snap =
        r#"{"snapshot_seq":0,"work_item_id":"3","turn_status":"idle","visible_records":[]}"#;
    let empty_html = render_workspace_html(true, Some(empty_snap), Some(3));
    assert_no_duplicate_ids(&empty_html, "empty-session");
    for needle in [
        "data-stage-view=\"stream\"",
        "data-stage-view=\"diff\"",
        "id=\"wb-mobile-title\"",
        "id=\"wb-send-btn\" class=\"btn btn-accent\" disabled aria-label=\"Send\">Send</button>",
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
    assert!(
        !empty_html.contains("data-lane=") && !empty_html.contains("lane-btn"),
        "composer must not render manual lane selector buttons"
    );

    let active_snap =
        r#"{"snapshot_seq":4,"work_item_id":"3","turn_status":"active","visible_records":[]}"#;
    let active_html = render_workspace_html(true, Some(active_snap), Some(3));
    assert!(
        active_html.contains(
            "id=\"wb-stop-btn\" class=\"btn btn-err\" aria-label=\"Stop active turn\">Stop</button>"
        ),
        "active turn must show Stop button"
    );
    assert!(
        active_html.contains("id=\"wb-send-btn\" class=\"btn btn-accent\" disabled aria-label=\"Steer active turn\">Steer</button>"),
        "active turn must default composer button to Steer"
    );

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

// 2. Auto-steer default: idle/sealed/stopped -> 'immediate', active/parked -> 'steer'; retired actions & fields removed.
assert.strictEqual(SM.defaultSubmitLane('idle'), 'immediate');
assert.strictEqual(SM.defaultSubmitLane('sealed'), 'immediate');
assert.strictEqual(SM.defaultSubmitLane('stopped'), 'immediate');
assert.strictEqual(SM.defaultSubmitLane('active'), 'steer');
assert.strictEqual(SM.defaultSubmitLane('parked'), 'steer');
assert.strictEqual(st.lane, undefined);
assert.strictEqual(st.openDialog, undefined);
assert.strictEqual(st.settingBusy, undefined);
assert.strictEqual(st.inactiveActiveWid, undefined);
assert.strictEqual(SM.reduce(st, { type: 'SET_LANE', lane: 'steer' }), st);
assert.strictEqual(SM.reduce(st, { type: 'SESSION_SWITCH_START' }), st);
assert.strictEqual(SM.reduce(st, { type: 'SESSION_SWITCH_OK', wid: '2' }), st);
assert.strictEqual(SM.reduce(st, { type: 'DIALOG_OPEN', id: 'dlg-settings' }), st);
assert.strictEqual(SM.reduce(st, { type: 'DIALOG_CLOSE', id: 'dlg-settings' }), st);
let act = SM.reduce(st, { type: 'SSE_EVENT', event: { type: 'turn_started', turn_id: 77 } });
assert.strictEqual(act.turnStatus, 'active');
assert.strictEqual(act.activeTurnId, 77);
assert.strictEqual(act.showStop, true);
let prk = SM.reduce(act, { type: 'SSE_EVENT', event: { type: 'turn_parked', turn_id: 77 } });
assert.strictEqual(prk.turnStatus, 'parked');
assert.strictEqual(prk.showStop, false);
let done = SM.reduce(prk, { type: 'SSE_EVENT', event: { type: 'turn_done', status: 'sealed' } });
assert.strictEqual(done.turnStatus, 'sealed');

// 3. InactiveWorkItem state transition without reload war.
let inact = SM.reduce(act, { type: 'SESSION_INACTIVE', activeWid: '9' });
assert.strictEqual(inact.inactive, true);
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

// 9. Semantic session classification, date bucketing, title cleaning, and filtering.
assert.strictEqual(typeof SM.cleanSessionTitle, 'function');
assert.strictEqual(typeof SM.groupSessionsForRail, 'function');
assert.strictEqual(SM.cleanSessionTitle('can you fix the auth bug please'), 'Fix the auth bug please');
assert.strictEqual(SM.classifySession({ category: 'visual', turn_count: 2 }), 'visual');
assert.strictEqual(SM.classifySession({ display_title: 'Fix auth.rs compile error', turn_count: 1 }), 'code');
assert.strictEqual(SM.classifySession({ display_title: 'What do folks say about latest papers', turn_count: 1 }), 'research');
assert.strictEqual(SM.classifySession({ turn_count: 0, turn_status: 'idle' }), 'empty');
const nowMs = Date.UTC(2026, 11, 21, 18, 0, 0);
const grouped = SM.groupSessionsForRail([
  { work_item_id: '10', display_title: 'Running task', turn_status: 'active', category: 'code', turn_count: 1, last_activity_ms: nowMs - 60000 },
  { work_item_id: '11', display_title: 'JEPA diagram', turn_status: 'sealed', category: 'visual', turn_count: 2, last_activity_ms: nowMs - 1200000 },
  { work_item_id: '12', display_title: 'Paper review', turn_status: 'sealed', category: 'research', turn_count: 3, last_activity_ms: nowMs - 86400000 },
  { work_item_id: '13', display_title: 'Old work', turn_status: 'sealed', category: 'chat', turn_count: 1, last_activity_ms: nowMs - 4 * 86400000 },
  { work_item_id: '14', display_title: 'Ancient', turn_status: 'sealed', category: 'chat', turn_count: 1, last_activity_ms: nowMs - 14 * 86400000 },
  { work_item_id: '15', display_title: 'Default Session', turn_status: 'idle', category: 'empty', turn_count: 0, last_activity_ms: nowMs - 300000 }
], nowMs, '', '', 'all');
assert.deepStrictEqual(grouped.groups.map(g => g.key), ['active', 'today', 'yesterday', 'week', 'earlier']);
assert.strictEqual(grouped.emptyItems.length, 1);
assert.strictEqual(grouped.emptyItems[0].work_item_id, '15');
const currentEmpty = SM.groupSessionsForRail([
  { work_item_id: '15', display_title: 'Default Session', turn_status: 'idle', category: 'empty', turn_count: 0, last_activity_ms: nowMs }
], nowMs, '15', '', 'all');
assert.strictEqual(currentEmpty.emptyItems.length, 0);
assert.strictEqual(currentEmpty.groups[0].key, 'today');
const vizOnly = SM.groupSessionsForRail([
  { work_item_id: '11', display_title: 'JEPA diagram', turn_status: 'sealed', category: 'visual', turn_count: 2, last_activity_ms: nowMs },
  { work_item_id: '12', display_title: 'Fix bug', turn_status: 'sealed', category: 'code', turn_count: 1, last_activity_ms: nowMs }
], nowMs, '', 'jepa', 'visual');
assert.strictEqual(vizOnly.groups.length, 1);
assert.strictEqual(vizOnly.groups[0].items[0].work_item_id, '11');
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
        html.contains("sess-cat") && html.contains("sess-group-hdr"),
        "Home session rows must include semantic category tags and date headers"
    );
    assert!(
        html.contains("2023-11-14") || html.contains("ago") || html.contains("just now"),
        "Home session rows must include formatted date/time timestamps"
    );
}

#[test]
fn live_chunked_markdown_rejected_controls_and_mobile_topbar_oracles() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));

    // 1. Cache-bust consistency across sw.js, web.rs, web_sections.rs, web_pair.rs.
    let sw = include_str!("../assets/sw.js");
    assert!(
        sw.contains("milieu-workbench-v20") && !sw.contains("milieu-workbench-v19"),
        "sw.js must bump cache to milieu-workbench-v20"
    );
    let home_html = render_workspace_html(true, None, None);
    assert!(
        home_html.contains("/ui_machine.js?v=20")
            && home_html.contains("/app.js?v=20")
            && home_html.contains("/app.css?v=20")
            && home_html.contains("/tokens.css?v=20")
            && home_html.contains("/theme.js?v=20")
            && !home_html.contains("?v=19"),
        "workbench HTML must serve ?v=20 assets with zero stale ?v=19 references"
    );
    assert!(
        home_html.contains("Profile &amp; Reasoning")
            && home_html.contains("aria-label=\"Profile\"")
            && !home_html.contains("Model &amp; Reasoning"),
        "Settings must expose Profile & Reasoning and never direct Model heading"
    );
    assert!(
        home_html.contains("data-model-note=\"1\"")
            && home_html.contains("data-trace-field=\"profile\"")
            && home_html.contains("data-trace-route-list=\"1\""),
        "workbench HTML must expose profile note, active profile trace row, and Trace route attribution slot"
    );
    assert_no_duplicate_ids(&home_html, "home");

    // 1b. Vendor model_id strips `accounts/.../` prefix to opaque endpoint slug without persona coercion,
    //     while custody modes (`LOCAL-ONLY`, `EGRESS-PERMITTED`, `SOVEREIGN`) and invalid/empty slugs normalize cleanly.
    let legacy_html = render_workspace_html(
        true,
        Some(
            r#"{"model_id":"accounts/fireworks/models/deepseek-v4p1-flash-1017","visible_records":[]}"#,
        ),
        Some(1),
    );
    assert!(
        legacy_html.contains("data-model-id=\"deepseek-v4p1-flash-1017\"")
            && legacy_html.contains("<option value=\"deepseek-v4p1-flash-1017\" selected>deepseek-v4p1-flash-1017</option>")
            && !legacy_html.contains("accounts/fireworks/"),
        "rendered HTML must strip legacy vendor prefix to opaque endpoint slug without leaking accounts/fireworks/"
    );
    for (raw_id, expected_slug, expected_label) in [
        ("   ", "local-only", "Local-Only · Zero-Egress Substrate"),
        (
            "accounts/fireworks/models/",
            "local-only",
            "Local-Only · Zero-Egress Substrate",
        ),
        (
            "bad<slug>",
            "local-only",
            "Local-Only · Zero-Egress Substrate",
        ),
        (
            "  LOCAL-ONLY  ",
            "local-only",
            "Local-Only · Zero-Egress Substrate",
        ),
        (
            "  EGRESS-PERMITTED  ",
            "egress-permitted",
            "Egress-Permitted · Pooled Substrate",
        ),
        (
            "  SOVEREIGN  ",
            "sovereign",
            "Sovereign · Local Zero-Egress Funnel",
        ),
        (
            "  ep-moirai_1.0:local  ",
            "ep-moirai_1.0:local",
            "ep-moirai_1.0:local",
        ),
    ] {
        let snap = format!(r#"{{"model_id":"{raw_id}","visible_records":[]}}"#);
        let page = render_workspace_html(true, Some(&snap), Some(1));
        assert!(
            page.contains(&format!(
                "<option value=\"{expected_slug}\" selected>{expected_label}</option>"
            )),
            "expected `{expected_slug}` / `{expected_label}` for `{raw_id}`, got:\n{page}"
        );
        assert!(!page.contains("bad<slug>"));
    }

    // 2. CSS contracts: live streaming Markdown & 375px mobile topbar truncation/no-clipping.
    let css = include_str!("../assets/app.css");
    for needle in [
        ".msg-body[data-md-live=\"1\"]",
        ".md-committed",
        ".md-tail",
        ".wb-top-left",
        ".wb-top-right",
        "flex: 1 1 auto;",
        "flex-shrink: 0;",
        ".wb-mobile-title.wb-mobile-only",
        "text-overflow: ellipsis;",
        "white-space: nowrap;",
    ] {
        assert!(css.contains(needle), "app.css missing `{needle}`");
    }
    assert!(
        !css.contains(".wb-top-title") && !css.contains(".vg-svg-dot"),
        "dead CSS selectors .wb-top-title and .vg-svg-dot must be removed"
    );
    assert!(
        !css.contains("100vw"),
        "app.css must never use 100vw (causes horizontal overflow)"
    );

    // 3. Node behavioral oracle: splitStreamingMarkdownBlocks, virtualCloseFence, formatModelLabel,
    //    live DOM incremental rendering (.md-committed append-only + .md-tail), retract reset,
    //    XSS safety, and rejected control_applied { ok: false } revert + error surfacing.
    let script = r#"
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const dir = process.argv[1];
const SM = require(path.resolve(dir, 'assets/ui_machine.js'));

assert.strictEqual(typeof SM.splitStreamingMarkdownBlocks, 'function', 'SM.splitStreamingMarkdownBlocks must be exported');
assert.strictEqual(typeof SM.virtualCloseFence, 'function', 'SM.virtualCloseFence must be exported');
assert.strictEqual(typeof SM.formatModelLabel, 'function', 'SM.formatModelLabel must be exported');

// A. Headings + multi-paragraph blank-line commits + prefix monotonicity across streaming tokens.
const sample = [
  '## Architecture Guide',
  '',
  'First **bold** paragraph with `inline`.',
  '',
  '- item one',
  '- item two',
  '',
  '> quoted note',
  '',
  '---',
  '',
  '```rust',
  'fn main() {',
  '',
  '    println!("hello");',
  '}',
  '```',
  '',
  '| Col A | Col B |',
  '| --- | --- |',
  '| 1 | 2 |',
  '| 3 | 4 |',
  '',
  'Final trailing paragraph'
].join('\n');

let prevCommitted = [];
for (let len = 1; len <= sample.length; len += 1) {
  const prefix = sample.slice(0, len);
  const res = SM.splitStreamingMarkdownBlocks(prefix);
  assert(res.committedBlocks.length >= prevCommitted.length, 'committedBlocks must be monotonic at len=' + len);
  for (let i = 0; i < prevCommitted.length; i += 1) {
    assert.strictEqual(res.committedBlocks[i], prevCommitted[i], 'committed block #' + i + ' mutated at len=' + len);
  }
  prevCommitted = res.committedBlocks.slice();
}

const full = SM.splitStreamingMarkdownBlocks(sample);
assert.deepStrictEqual(full.committedBlocks, [
  '## Architecture Guide',
  'First **bold** paragraph with `inline`.',
  '- item one\n- item two',
  '> quoted note',
  '---',
  '```rust\nfn main() {\n\n    println!("hello");\n}\n```',
  '| Col A | Col B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |'
]);
assert.strictEqual(full.tail, 'Final trailing paragraph');

// B. Open code fence (``` and ~~~) NEVER splits on internal blank lines; virtualCloseFence closes it.
const openBt = '```rust\nfn a() {}\n\nfn b() {}';
const openBtRes = SM.splitStreamingMarkdownBlocks(openBt);
assert.deepStrictEqual(openBtRes.committedBlocks, []);
assert.strictEqual(openBtRes.tail, openBt);
assert.strictEqual(SM.virtualCloseFence(openBtRes.tail), openBt + '\n```');

const unnlClose = '```rust\nfn a() {}\n```';
assert.deepStrictEqual(SM.splitStreamingMarkdownBlocks(unnlClose).committedBlocks, []);
assert.strictEqual(SM.virtualCloseFence(unnlClose), unnlClose);

const nlClose = '```rust\nfn a() {}\n```\n';
assert.deepStrictEqual(SM.splitStreamingMarkdownBlocks(nlClose).committedBlocks, ['```rust\nfn a() {}\n```']);
assert.strictEqual(SM.splitStreamingMarkdownBlocks(nlClose).tail, '');

const openTilde = '~~~sh\necho 1\n\necho 2';
assert.deepStrictEqual(SM.splitStreamingMarkdownBlocks(openTilde).committedBlocks, []);
assert.strictEqual(SM.virtualCloseFence(openTilde), openTilde + '\n~~~');
const closedTilde = '~~~sh\necho 1\n~~~\nAfter';
assert.deepStrictEqual(SM.splitStreamingMarkdownBlocks(closedTilde).committedBlocks, ['~~~sh\necho 1\n~~~']);
assert.strictEqual(SM.splitStreamingMarkdownBlocks(closedTilde).tail, 'After');

// C. GFM table commits on non-table line too (not only blank line).
const tblNonBlank = '| K | V |\n|---|---|\n| a | 1 |\nSummary line\n';
const tblRes = SM.splitStreamingMarkdownBlocks(tblNonBlank);
assert.deepStrictEqual(tblRes.committedBlocks, ['| K | V |\n|---|---|\n| a | 1 |']);
assert.strictEqual(tblRes.tail, 'Summary line');

// D. Retract resets committed chunks cleanly.
const deltaChunks = [
  { turnId: 5, seq: 1, kind: 'text', text: '## Heading\n\nKeep para\n\n' },
  { turnId: 5, seq: 2, kind: 'text', text: 'Bad retracted para\n\nStill typing' }
];
const retracted = SM.retractDeltas(deltaChunks, 5, 1).map(c => c.text).join('');
const retractedSplit = SM.splitStreamingMarkdownBlocks(retracted);
assert.deepStrictEqual(retractedSplit.committedBlocks, ['## Heading', 'Keep para']);
assert.strictEqual(retractedSplit.tail, '');

// E. Profile label formatting maps custody modes & dynamic opaque endpoint slugs cleanly, defaults to local-only, and contains zero hardcoded personas.
const uiMachineSrc = fs.readFileSync(path.resolve(dir, 'assets/ui_machine.js'), 'utf8');
for (const bannedPersona of ['Runner ·', 'Tandem ·', 'Arbiter ·', "'runner'", "'tandem'", "'arbiter'"]) {
  assert(!uiMachineSrc.includes(bannedPersona), 'ui_machine.js must not contain hardcoded persona `' + bannedPersona + '`');
}
assert.strictEqual(
  SM.createInitialState({ view: 'session', wid: '1' }).modelId,
  'local-only',
  'initial state modelId must default to local-only'
);
assert.strictEqual(SM.normalizeProfileSlug(''), 'local-only');
assert.strictEqual(SM.normalizeProfileSlug('bad<slug>'), 'local-only');
assert.strictEqual(SM.normalizeProfileSlug('  EGRESS-PERMITTED '), 'egress-permitted');
assert.strictEqual(SM.normalizeProfileSlug('  ep-moirai-s '), 'ep-moirai-s');
assert.strictEqual(
  SM.formatModelLabel({ model_id: 'local-only', display_name: 'Local-Only · Zero-Egress Substrate', context_window: 983040 }),
  'Local-Only · Zero-Egress Substrate'
);
assert.strictEqual(
  SM.formatModelLabel({ model_id: 'egress-permitted', display_name: 'Egress-Permitted · Pooled Substrate', context_window: 983040 }),
  'Egress-Permitted · Pooled Substrate'
);
assert.strictEqual(
  SM.formatModelLabel({ model_id: 'ep-moirai-s', display_name: 'Moirai Small R3', context_window: 65536 }),
  'Moirai Small R3 (64k)'
);
assert.strictEqual(
  SM.formatModelLabel('local-only'),
  'Local-Only · Zero-Egress Substrate'
);
assert.strictEqual(
  SM.formatModelLabel('ep-moirai-s'),
  'ep-moirai-s'
);
assert(
  !SM.formatModelLabel({ model_id: 'accounts/fireworks/models/deepseek-v4p1-flash-1214' }).includes('accounts/fireworks/'),
  'formatModelLabel must never expose raw accounts/fireworks/ vendor prefixes'
);

// F. SETTING_APPLY_ERR reverts state fields when supplied.
let st = SM.createInitialState({ view: 'session', wid: '1', modelId: 'local-only', reasoning: 'auto' });
st = SM.reduce(st, { type: 'SETTING_APPLY_OK', setting: 'model', value: 'egress-permitted', notice: 'Saved profile: Egress-Permitted' });
assert.strictEqual(st.modelId, 'egress-permitted');
st = SM.reduce(st, { type: 'SETTING_APPLY_ERR', message: 'Profile unavailable', modelId: 'local-only' });
assert.strictEqual(st.modelId, 'local-only');
assert.strictEqual(st.settingNotice, 'Profile unavailable');
assert.strictEqual(st.error, 'Profile unavailable');

// G. Live DOM integration harness for app.js: streaming chunks, XSS safety, retract, seal, rejected control_applied.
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
        if (on) this.classList.add(c);
        else this.classList.remove(c);
      },
      contains: (c) => (this.className || '').split(/\s+/).includes(c)
    };
  }
  get id() { return this.attrs.id || ''; }
  set id(v) { this.attrs.id = String(v); }
  get className() { return this.attrs.class || ''; }
  set className(v) { this.attrs.class = String(v); }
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
    node.parentNode = this;
    this.childNodes.push(node);
    if (node.nodeType === 1) this.children.push(node);
    return node;
  }
  insertBefore(node, ref) {
    if (!ref) return this.appendChild(node);
    node.parentNode = this;
    const idx = this.childNodes.indexOf(ref);
    if (idx < 0) return this.appendChild(node);
    this.childNodes.splice(idx, 0, node);
    this.children = this.childNodes.filter(c => c.nodeType === 1);
    return node;
  }
  remove() {
    if (!this.parentNode) return;
    this.parentNode.childNodes = this.parentNode.childNodes.filter(c => c !== this);
    this.parentNode.children = this.parentNode.children.filter(c => c !== this);
    this.parentNode = null;
  }
  addEventListener(ev, fn) { (this.listeners[ev] = this.listeners[ev] || []).push(fn); }
  closest(sel) {
    let cur = this;
    while (cur) { if (matchesSel(cur, sel)) return cur; cur = cur.parentNode; }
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

const docRoot = new MiniNode('html');
docRoot.setAttribute('data-view', 'session');
docRoot.setAttribute('data-work-item-id', '1');
docRoot.setAttribute('data-turn-status', 'idle');
docRoot.setAttribute('data-model-id', 'accounts/fireworks/models/deepseek-v4p1-flash-1214');
docRoot.setAttribute('data-reasoning', 'auto');
docRoot.setAttribute('data-posture', 'ask-edits');
docRoot.setAttribute('data-cursor-seq', '0');

const streamEl = new MiniNode('div'); streamEl.id = 'wb-stream';
const errorBar = new MiniNode('div'); errorBar.id = 'wb-error-banner'; errorBar.hidden = true;
const errorTxt = new MiniNode('span'); errorTxt.id = 'wb-error-txt';
errorBar.appendChild(errorTxt);
const modelSel = new MiniNode('select'); modelSel.setAttribute('data-setting', 'model');
const modelNote = new MiniNode('div'); modelNote.setAttribute('data-model-note', '1'); modelNote.hidden = true;
const settingStatus = new MiniNode('div'); settingStatus.setAttribute('data-setting-status', '1');
docRoot.appendChild(streamEl);
docRoot.appendChild(errorBar);
docRoot.appendChild(modelSel);
docRoot.appendChild(modelNote);
docRoot.appendChild(settingStatus);

const byId = {
  'wb-stream': streamEl,
  'wb-error-banner': errorBar,
  'wb-error-txt': errorTxt
};

let sseHandlers = {};
class FakeEventSource {
  constructor(url) { this.url = url; }
  addEventListener(ev, fn) { sseHandlers[ev] = fn; }
  close() {}
}

const fetchedUrls = [];
let modelsResponse = {
  active_model_id: 'local-only',
  models: [
    { model_id: 'local-only', display_name: 'Local-Only · Zero-Egress Substrate', context_window: 983040 },
    { model_id: 'egress-permitted', display_name: 'Egress-Permitted · Pooled Substrate', context_window: 983040 },
    { model_id: 'ep-moirai-s', display_name: 'Moirai Small R3', context_window: 65536 }
  ]
};

const pendingRafs = [];
const sandbox = {
  window: null,
  document: {
    documentElement: docRoot,
    getElementById: (id) => byId[id] || null,
    querySelectorAll: (s) => docRoot.querySelectorAll(s),
    querySelector: (s) => docRoot.querySelector(s),
    createElement: (t) => new MiniNode(t),
    createTextNode: (t) => new MiniText(t),
    createDocumentFragment: () => new MiniNode('#frag'),
    addEventListener: () => {}
  },
  navigator: {},
  localStorage: { getItem: () => 'dark', setItem: () => {} },
  sessionStorage: { getItem: () => null, setItem: () => {} },
  getComputedStyle: () => ({ getPropertyValue: () => '#16181C' }),
  EventSource: FakeEventSource,
  HTMLDialogElement: { prototype: {} },
  requestAnimationFrame: (cb) => { pendingRafs.push(cb); return pendingRafs.length; },
  cancelAnimationFrame: () => {},
  setTimeout: (fn) => { fn(); return 1; },
  clearTimeout: () => {},
  fetch: (url) => {
    fetchedUrls.push(url);
    if (url === '/api/v1/models') {
      return Promise.resolve({ ok: true, json: () => Promise.resolve(modelsResponse) });
    }
    if (url === '/api/v1/sessions') {
      return Promise.resolve({ ok: true, json: () => Promise.resolve({ sessions: [{ work_item_id: '1', name: 'default', active: true, model_id: 'local-only', turn_status: 'idle' }] }) });
    }
    return Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve({ ok: true }) });
  },
  Date, Math, JSON, Set, Array, Object, String, Number, Boolean, RegExp, Promise, console
};
sandbox.window = sandbox;
sandbox.MilieuSM = SM;
sandbox.addEventListener = () => {};

const appJs = fs.readFileSync(path.resolve(dir, 'assets/app.js'), 'utf8');
assert(!appJs.includes('innerHTML'), 'app.js must never use innerHTML (XSS safety)');
assert(
  !appJs.includes("'Saved ' + settingLabel + ': ' + SM.formatModelLabel(value)"),
  'app.js must only pass model/profile values to SM.formatModelLabel, not reasoning/posture'
);
vm.runInNewContext(appJs, sandbox);

function flushRafs() {
  while (pendingRafs.length) {
    const fn = pendingRafs.shift();
    fn();
  }
}

function emitSurface(seq, payload) {
  sseHandlers.surface({ data: JSON.stringify({ seq, payload }) });
  flushRafs();
}

// 1. Stream heading + paragraph + open code fence + XSS payload BEFORE turn_done!
emitSurface(1, { type: 'turn_started', turn_id: 10 });
emitSurface(2, { type: 'text_delta', turn_id: 10, delta: '## Live Title\n\nHello **world** <img src=x onerror=alert(1)>\n\n```rust\nlet x = 1;' });

const art = streamEl.querySelector('.msg-asst[data-streaming="true"]');
assert(art, 'streaming article must exist');
const body = art.querySelector('[data-role="body"]');
assert.strictEqual(body.getAttribute('data-md-live'), '1', 'streaming body must set data-md-live="1"');
const committed = body.querySelector('.md-committed');
const tail = body.querySelector('.md-tail');
assert(committed && tail, 'streaming body must have .md-committed and .md-tail');
const h2Node = committed.querySelector('h2');
assert(h2Node && h2Node.textContent === 'Live Title', 'heading must render live in .md-committed before turn_done');
assert(committed.querySelector('strong') && committed.querySelector('strong').textContent === 'world', 'bold must render live');
assert.strictEqual(body.querySelector('img'), null, 'XSS <img> tag must NEVER be parsed as HTML element');
assert(committed.textContent.includes('<img src=x onerror=alert(1)>'), 'XSS payload must stay escaped literal text');
const livePre = tail.querySelector('pre');
assert(livePre && livePre.textContent.includes('let x = 1;'), 'open code fence must render styled in .md-tail via virtualCloseFence');

// 2. Append closing fence + new paragraph: earlier h2Node MUST keep exact DOM identity (append-only, zero flicker)!
emitSurface(3, { type: 'text_delta', turn_id: 10, delta: '\n```\nNext tail' });
assert.strictEqual(committed.querySelector('h2'), h2Node, '.md-committed earlier DOM nodes must NOT be rebuilt');
assert(committed.querySelector('pre') && committed.querySelector('pre').textContent.includes('let x = 1;'), 'closed code block must commit into .md-committed');
assert.strictEqual(tail.textContent, 'Next tail');

// 3. Retract back to seq 2: committed blocks and tail must reset cleanly!
emitSurface(4, { type: 'retract', turn_id: 10, to_seq: 2 });
assert.strictEqual(committed.querySelector('pre'), null, 'retract must clear retracted committed code block');
assert(tail.querySelector('pre'), 'retract must re-render remaining open code fence in .md-tail');

// 4. Turn done seals cleanly with data-md-done="1" and removes data-md-live / .md-committed / .md-tail.
emitSurface(5, { type: 'turn_done', turn_id: 10, status: 'sealed' });
assert.strictEqual(body.getAttribute('data-md-done'), '1', 'sealed body must have data-md-done="1"');
assert.strictEqual(body.getAttribute('data-md-live'), null, 'sealed body must remove data-md-live');
assert.strictEqual(body.querySelector('.md-committed'), null, 'sealed body must remove .md-committed wrapper');
assert.strictEqual(body.querySelector('.md-tail'), null, 'sealed body must remove .md-tail wrapper');

// 5. Rejected control_applied { ok: false } surfaces error, reverts model, and refreshes /api/v1/models & /api/v1/sessions.
const beforeFetchLen = fetchedUrls.length;
emitSurface(6, {
  type: 'control_applied',
  ok: false,
  summary: 'Model nonexistent-fake-model unavailable',
  command: { op: 'switch_model', model_id: 'nonexistent-fake-model' }
});
assert.strictEqual(errorBar.hidden, false, 'rejected control_applied must reveal error banner');
assert(errorTxt.textContent.includes('nonexistent-fake-model'), 'error banner must surface rejection summary');
assert(settingStatus.textContent.includes('nonexistent-fake-model'), 'setting status must surface rejection summary instead of Saved');
const afterFetches = fetchedUrls.slice(beforeFetchLen);
assert(afterFetches.includes('/api/v1/models'), 'rejected control_applied must reload /api/v1/models');
assert(afterFetches.includes('/api/v1/sessions'), 'rejected control_applied must reload /api/v1/sessions');

// 6. Wait for initial + reload fetch promises, verify custody/opaque endpoint options and Trace route receipt.
const traceRouteList = new MiniNode('div');
traceRouteList.setAttribute('data-trace-route-list', '1');
docRoot.appendChild(traceRouteList);
emitSurface(7, {
  type: 'evidence_published',
  turn_id: 10,
  title: 'profile · ep-moirai-s',
  summary: 'endpoint=ep-moirai-s · custody=local-only · kv_hit=96%',
  admission: 'checked'
});
assert(
  traceRouteList.textContent.includes('profile · ep-moirai-s') && traceRouteList.textContent.includes('kv_hit=96%'),
  'Trace route attribution container must render profile · ep-moirai-s receipt: ' + traceRouteList.textContent
);
setImmediate(() => {
  assert.strictEqual(modelSel.children.length, 3, 'profile selector must list custody modes and dynamic endpoint');
  assert.strictEqual(modelSel.children[0].textContent, 'Local-Only · Zero-Egress Substrate');
  assert.strictEqual(modelSel.children[1].textContent, 'Egress-Permitted · Pooled Substrate');
  assert.strictEqual(modelSel.children[2].textContent, 'Moirai Small R3 (64k)');
});
"#;

    let out = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(manifest_dir)
        .output()
        .expect("run live markdown & polish node verifier");
    assert!(
        out.status.success(),
        "live markdown & polish verifier failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
