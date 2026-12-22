//! Gateway verifier oracle for `POST /api/v1/visual/render`, SSR visual cards,
//! tool-burst folding, `#dlg-visual`, and `ui_machine.js` visual fence detection.

mod gateway_support;

use std::net::TcpListener;
use std::process::Command;

use gateway_support::{MockHexCoreDaemon, TempDirGuard, extract_session_cookie, send_http};
use milieu_gateway::{GatewayConfig, render_workspace_html, spawn_gateway};

fn free_addr() -> String {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    l.local_addr().expect("addr").to_string()
}

#[test]
fn ssr_renders_visual_evidence_fenced_blocks_and_folds_read_bursts() {
    let valid_pipe = r#"{\"title\":\"Turn Flow\",\"spec\":{\"kind\":\"pipeline\",\"steps\":[{\"id\":\"a\",\"label\":\"Plan\",\"status\":\"ok\"},{\"id\":\"b\",\"label\":\"Ship\",\"status\":\"active\"}]}}"#;
    let md = "Intro\n\n```visual\n{\"title\":\"Inline Card\",\"spec\":{\"kind\":\"pipeline\",\"steps\":[{\"id\":\"x\",\"label\":\"Parse\",\"status\":\"ok\"}]}}\n```\n\nDone";
    let mut snap = String::from(
        "{\"work_item_id\":\"1\",\"snapshot_seq\":9,\"turn_status\":\"sealed\",\"visible_records\":[",
    );
    for tid in 1..=3 {
        snap.push_str(&format!(
            "{{\"kind\":\"tool_call_proposed\",\"tool_call_id\":{tid},\"tool_name\":\"read_file\",\"concrete_args_json\":\"{{\\\"path\\\":\\\"f{tid}.rs\\\"}}\"}},"
        ));
        snap.push_str(&format!(
            "{{\"kind\":\"tool_call_settled\",\"tool_call_id\":{tid},\"inline_preview\":\"{{\\\"ok\\\":true}}\"}},"
        ));
    }
    snap.push_str(&format!(
        "{{\"kind\":\"evidence_published\",\"turn_id\":1,\"title\":\"visual · pipeline\",\"summary\":\"{valid_pipe}\",\"admission\":\"checked\"}},"
    ));
    snap.push_str(&format!(
        "{{\"kind\":\"assistant_message\",\"visible_text\":{}}}",
        serde_json::to_string(md).expect("escape md")
    ));
    snap.push_str("]}");

    let html = render_workspace_html(true, Some(&snap), Some(1));
    assert!(
        html.contains("Explored 3 workspace items"),
        "burst missing: {html}"
    );
    assert!(html.contains("Turn Flow"), "evidence visual missing");
    assert!(html.contains("Inline Card"), "fenced visual missing");
    assert!(html.contains("id=\"dlg-visual\""), "visual modal missing");
    assert!(
        html.contains("data-trace-pipeline=\"1\""),
        "trace pipeline slot missing"
    );
}

#[test]
fn visual_render_endpoint_enforces_auth_validation_and_size_limit() {
    let root = TempDirGuard::short("vis");
    let daemon_sock = root.path().join("d.sock");
    let daemon = MockHexCoreDaemon::start(daemon_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let addr = free_addr();
    let cfg = GatewayConfig {
        bind_addr: addr.clone(),
        ..GatewayConfig::new(daemon_sock, ctrl_sock.clone(), root.path().join("state"))
    };
    let mut handle = spawn_gateway(cfg).expect("spawn");
    let bound = handle.bound_addr();

    let unauth_body =
        r#"{"title":"Test","spec":{"kind":"pipeline","steps":[{"id":"a","label":"A"}]}}"#;
    let unauth = send_http(
        bound,
        &format!(
            "POST /api/v1/visual/render HTTP/1.1\r\nHost: {bound}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{unauth_body}",
            unauth_body.len()
        ),
    );
    assert_eq!(unauth.status, 401, "expected 401: {}", unauth.body_str());

    let ticket =
        milieu_gateway::mint_pair_via_control(&ctrl_sock, Some("qa-visual")).expect("mint");
    let pair_resp = send_http(
        bound,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: {bound}\r\nConnection: close\r\n\r\n",
            ticket.ticket
        ),
    );
    let cookie = extract_session_cookie(&pair_resp);

    let ok_resp = send_http(
        bound,
        &format!(
            "POST /api/v1/visual/render HTTP/1.1\r\nHost: {bound}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{unauth_body}",
            unauth_body.len()
        ),
    );
    assert_eq!(ok_resp.status, 200, "expected 200: {}", ok_resp.body_str());
    assert!(ok_resp.body_str().contains("visual-card"), "missing card");

    let bad_body = r#"{"title":"Bad","spec":{"kind":"graph","nodes":[{"id":"a","label":"A"}],"edges":[{"from":"a","to":"missing"}]}}"#;
    let bad_resp = send_http(
        bound,
        &format!(
            "POST /api/v1/visual/render HTTP/1.1\r\nHost: {bound}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_body}",
            bad_body.len()
        ),
    );
    assert_eq!(
        bad_resp.status,
        400,
        "expected 400: {}",
        bad_resp.body_str()
    );

    let huge = " ".repeat(32 * 1024 + 16);
    let huge_resp = send_http(
        bound,
        &format!(
            "POST /api/v1/visual/render HTTP/1.1\r\nHost: {bound}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{huge}",
            huge.len()
        ),
    );
    assert_eq!(
        huge_resp.status,
        413,
        "expected 413: {}",
        huge_resp.body_str()
    );

    handle.shutdown();
    drop(daemon);
}

#[test]
fn ssr_renders_settled_emit_visual_tool_calls_as_visual_cards() {
    let inner = r#"{"title":"Turn Lifecycle","spec":{"kind":"pipeline","direction":"lr","steps":[{"id":"i","label":"Ingress","status":"ok"},{"id":"v","label":"Verify","status":"active"}]}}"#;
    let outer = serde_json::json!({
        "ok": true,
        "kind": "pipeline",
        "title": "Turn Lifecycle",
        "count": 2,
        "visual_json": inner,
    });
    let snap = serde_json::json!({
        "work_item_id": "42",
        "snapshot_seq": 5,
        "turn_status": "sealed",
        "visible_records": [
            {
                "kind": "tool_call_proposed",
                "tool_call_id": 7,
                "tool_name": "emit_visual",
                "concrete_args_json": inner
            },
            {
                "kind": "tool_call_settled",
                "tool_call_id": 7,
                "inline_preview": outer.to_string()
            }
        ]
    });
    let html = render_workspace_html(true, Some(&snap.to_string()), Some(42));
    assert!(
        html.contains("class=\"visual-card\""),
        "card missing: {html}"
    );
    assert!(html.contains("data-vg-seed=\""), "seed missing: {html}");
    assert!(html.contains("Turn Lifecycle"), "title missing");
    assert!(
        !html.contains("visual_json"),
        "raw visual_json leaked into SSR HTML"
    );
}

#[test]
fn ui_machine_detects_open_visual_fence() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("manifest");
    let script = format!(
        "const sm = require('{manifest}/assets/ui_machine.js');\n\
         const f = sm.matchFenceOpen('```visual');\n\
         if (!f || f.lang !== 'visual') process.exit(1);\n\
         if (!sm.isVisualFenceOpen('```visual\\n{{\"title\":\"x\"')) process.exit(2);\n\
         if (sm.isVisualFenceOpen('```visual\\n{{}}\\n```')) process.exit(3);\n\
         if (sm.isVisualFenceOpen('```rust\\nfn main(){{}}')) process.exit(4);"
    );
    let out = Command::new("node").args(["-e", &script]).output();
    if let Ok(res) = out {
        assert!(res.status.success(), "node check failed: {res:?}");
    }
}

#[test]
fn visual_modal_tools_and_zero_scroll_trap_css_invariants() {
    let html = render_workspace_html(true, None, None);
    for needle in [
        "id=\"wb-visual-modal-tools\"",
        "data-vg-orient=\"tb\"",
        "data-vg-orient=\"lr\"",
        "data-vg-zoom=\"out\"",
        "data-vg-zoom=\"fit\"",
        "data-vg-zoom=\"one\"",
        "data-vg-zoom=\"in\"",
    ] {
        assert!(html.contains(needle), "modal HTML missing `{needle}`");
    }

    let css = include_str!("../assets/app.css");
    assert!(
        !css.contains(
            ".vg-body {\n  padding: 10px;\n  background: var(--bg-canvas);\n  overflow-x: auto;"
        ),
        ".vg-body must not create a nested scroll trap via overflow-x: auto"
    );
    assert!(
        !css.contains(".vg-graph-wrap {\n  width: 100%;\n  overflow-x: auto;"),
        ".vg-graph-wrap must not create a nested scroll trap via overflow-x: auto"
    );
    for needle in [
        "touch-action: pan-y;",
        ".vg-metrics {",
        ".vg-graph-outline {",
        "data-vg-dense-mobile=\"1\"",
        "dialog.wb-sheet.wb-sheet-visual {",
        "height: 100dvh;",
        "overflow-y: hidden;",
        "width: 16px;\n  height: 16px;",
        ".vg-group-hdr-bg {",
        ".vg-node-rail",
        ".vg-grid-dot {",
        ".vg-port-dot {",
        ".wb-rail-filter {",
        ".sess-group-hdr {",
        ".sess-cat-visual {",
        ".sess-empty-fold {",
    ] {
        assert!(css.contains(needle), "app.css missing `{needle}`");
    }
    assert!(
        !css.contains(".lane-btn") && !css.contains(".wb-lanes"),
        "retired lane selector CSS must be removed"
    );
    assert!(
        !css.contains("data-vg-mode=\"tier1\"") && css.contains("data-vg-mode=\"conceptual\""),
        "app.css must use evergreen data-vg-mode=\"conceptual\""
    );
}
