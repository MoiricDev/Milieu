//! Unit tests verifying `MilieuApp` invariants independently of `tests/tui_conformance.rs`.

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{ApprovalScope, confirm_prompt_digest_hex};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use serde_json::json;

use crate::{ActiveView, MilieuApp, WorkItemView, resolve_config_dir, resolve_daemon_socket_path};

fn render_text(app: &MilieuApp, w: u16, h: u16) -> (Buffer, String) {
    let backend = TestBackend::new(w, h);
    let mut term = Terminal::new(backend).expect("terminal");
    term.draw(|f| app.draw(f)).expect("draw");
    let buf = term.backend().buffer().clone();
    let area = buf.area();
    let mut text = String::new();
    for y in area.top()..area.bottom() {
        let mut row = String::new();
        for x in area.left()..area.right() {
            row.push_str(buf[(x, y)].symbol());
        }
        text.push_str(row.trim_end());
        text.push('\n');
    }
    (buf, text)
}

fn find_dim_flag(buf: &Buffer, needle: &str) -> Vec<bool> {
    let chars: Vec<char> = needle.chars().collect();
    let area = buf.area();
    let mut out = Vec::new();
    for y in area.top()..area.bottom() {
        let syms: Vec<char> = (area.left()..area.right())
            .map(|x| buf[(x, y)].symbol().chars().next().unwrap_or(' '))
            .collect();
        if syms.len() < chars.len() {
            continue;
        }
        for start in 0..=syms.len() - chars.len() {
            if syms[start..start + chars.len()] == chars[..] {
                let all_dim = (start..start + chars.len()).all(|i| {
                    buf[(area.left() + i as u16, y)]
                        .style()
                        .add_modifier
                        .contains(Modifier::DIM)
                });
                out.push(all_dim);
            }
        }
    }
    out
}

#[test]
fn provisional_dim_and_seal_and_retract_and_cost_and_fold_and_runs_and_soft_interrupt() {
    let mut app = MilieuApp::new();
    app.apply_tau_line(r#"{"type":"turn_started","turn_id":1}"#)
        .unwrap();
    app.apply_tau_line(
        r#"{"type":"reasoning_delta","turn_id":1,"delta":"thinking step","provisional":true}"#,
    )
    .unwrap();
    app.apply_tau_line(
        r#"{"type":"text_delta","turn_id":1,"delta":"provisional reply","provisional":true}"#,
    )
    .unwrap();
    let (buf_dim, txt_dim) = render_text(&app, 90, 24);
    assert!(txt_dim.contains('—'));
    assert!(!txt_dim.contains("$0.00"));
    assert_eq!(find_dim_flag(&buf_dim, "provisional reply"), vec![true]);
    assert_eq!(find_dim_flag(&buf_dim, "thinking step"), vec![true]);

    app.apply_tau_line(
        r#"{"type":"turn_done","turn_id":1,"success":true,"stop_reason":"completed","status":"sealed","pending_soft_interrupts":0,"cost_label":"—"}"#,
    )
    .unwrap();
    let (buf_solid, _) = render_text(&app, 90, 24);
    assert_eq!(find_dim_flag(&buf_solid, "provisional reply"), vec![false]);

    app.apply_tau_line(
        r#"{"type":"messages","messages":[{"role":"assistant","content":"clean prefix ","provisional":true}]}"#,
    )
    .unwrap();
    let (_, after_retract) = render_text(&app, 90, 24);
    assert!(after_retract.contains("clean prefix"));
    assert!(!after_retract.contains("provisional reply"));

    app.push_archived_compaction("Archived turn summary", "HIDDEN_DETAIL");
    let (_, collapsed) = render_text(&app, 90, 24);
    assert!(collapsed.contains("Archived turn summary"));
    assert!(!collapsed.contains("HIDDEN_DETAIL"));
    assert!(app.toggle_archived_fold(0));
    let (_, expanded) = render_text(&app, 90, 24);
    assert!(expanded.contains("HIDDEN_DETAIL"));

    app.apply_tau_line(
        r#"{"type":"soft_interrupt","source":"gateway","client_id":"gw-mobile-9","note":"check diff first"}"#,
    )
    .unwrap();
    let (_, with_si) = render_text(&app, 100, 24);
    assert!(with_si.contains("gw-mobile-9"));
    assert!(with_si.contains("check diff first"));

    app.set_work_items(vec![WorkItemView {
        work_item_id: String::from("1"),
        name: String::from("main-session"),
        model_id: String::from("local-mock"),
        active: true,
        turn_status: String::from("running"),
    }]);
    app.apply_tau_line(
        r#"{"type":"workflow_progress","turn_id":1,"workflow":"verify-gate","label":"Running xtask verify","completed_steps":2,"total_steps":5}"#,
    )
    .unwrap();
    app.open_runs_view();
    assert_eq!(app.active_view(), ActiveView::Runs);
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('n'),
        KeyModifiers::NONE,
    )));
    assert_eq!(app.runs_view().work_items.len(), 1);
    let (_, runs_txt) = render_text(&app, 100, 26);
    assert!(runs_txt.to_ascii_lowercase().contains("read-only"));
    app.close_runs_view();

    let args = r#"{"path":"src/lib.rs"}"#;
    let prompt = "Apply edit?";
    let digest = confirm_prompt_digest_hex("rule-fs", "patch_apply", args, prompt);
    let frame = json!({
        "type": "approval_required",
        "seq": 7,
        "turn_id": 1,
        "reason": "Confirm",
        "expires_ms": 1700000005000_u64,
        "tool_name": "patch_apply",
        "rule_id": "rule-fs",
        "confirm_prompt": prompt,
        "canonical_args_json": args,
        "target_path": "src/lib.rs",
        "unified_diff": "+new",
        "command_preview": "git apply",
        "digest": digest,
    })
    .to_string();
    app.apply_tau_line(&frame).unwrap();
    assert_eq!(app.active_view(), ActiveView::Approval);
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
    )));
    let d = app.take_pending_approval_decision().unwrap();
    assert!(d.approved);
    assert_eq!(d.scope, Some(ApprovalScope::SessionWrites));

    assert!(resolve_daemon_socket_path(None, None).is_err());
    assert!(resolve_config_dir(None, None).is_err());
}
