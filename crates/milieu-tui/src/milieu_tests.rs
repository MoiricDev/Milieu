//! Unit tests for the first-party `milieu-tui` workbench.

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{ApprovalScope, EventPayload, SequencedEvent, confirm_prompt_digest_hex};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::{ActiveView, ApprovalOverlayState, ApprovalPrompt, MilieuApp, ThemeMode};

fn render_text(app: &MilieuApp, w: u16, h: u16) -> String {
    let backend = TestBackend::new(w, h);
    let mut term = Terminal::new(backend).expect("terminal");
    term.draw(|f| app.draw(f)).expect("draw");
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn approval_overlay_enforces_digest_and_tool_class_scope_gating() {
    let args = r#"{"rel_path":"a.rs"}"#;
    let valid_digest = confirm_prompt_digest_hex("rule-1", "read_file", args, "Read a.rs?");
    let mut ro = ApprovalOverlayState::from_prompt(ApprovalPrompt {
        seq: 1,
        turn_id: 2,
        reason: String::from("r"),
        expires_ms: None,
        tool_name: String::from("read_file"),
        rule_id: String::from("rule-1"),
        confirm_prompt: String::from("Read a.rs?"),
        canonical_args_json: Some(String::from(args)),
        target_path: Some(String::from("a.rs")),
        unified_diff: None,
        command_preview: None,
        digest_hex: valid_digest,
    });
    assert!(ro.digest_verified);
    assert!(ro.valid_session_scope.is_none());
    let (close, dec) = ro.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    assert!(!close && dec.is_none(), "[a] must be disabled on read_file");

    let mut bad = ApprovalOverlayState::from_prompt(ApprovalPrompt {
        seq: 1,
        turn_id: 2,
        reason: String::from("r"),
        expires_ms: None,
        tool_name: String::from("edit_file"),
        rule_id: String::from("rule-1"),
        confirm_prompt: String::from("Edit?"),
        canonical_args_json: Some(String::from(args)),
        target_path: None,
        unified_diff: Some(String::from("+x")),
        command_preview: None,
        digest_hex: "0".repeat(64),
    });
    assert!(!bad.digest_verified);
    assert_eq!(bad.valid_session_scope, Some(ApprovalScope::SessionWrites));
    assert_eq!(
        bad.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE)),
        (false, None)
    );
    assert!(
        bad.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE))
            .0
    );
}

#[test]
fn protocol_events_drive_provisional_retract_cost_and_theme_toggle() {
    let mut app = MilieuApp::new();
    assert_eq!(app.cost_label(), "—");
    assert_eq!(app.theme_mode(), ThemeMode::Obsidian);

    app.apply_protocol_event(&SequencedEvent {
        seq: 1,
        work_item_id: 1,
        payload: EventPayload::TurnStarted { turn_id: 7 },
    });
    app.apply_protocol_event(&SequencedEvent {
        seq: 2,
        work_item_id: 1,
        payload: EventPayload::TextDelta {
            turn_id: 7,
            delta: String::from("draft "),
        },
    });
    app.apply_protocol_event(&SequencedEvent {
        seq: 3,
        work_item_id: 1,
        payload: EventPayload::TextDelta {
            turn_id: 7,
            delta: String::from("BAD"),
        },
    });
    assert!(app.ui_state().is_provisional);
    app.apply_protocol_event(&SequencedEvent {
        seq: 4,
        work_item_id: 1,
        payload: EventPayload::Retract {
            turn_id: 7,
            to_seq: 2,
        },
    });
    let frame = render_text(&app, 80, 24);
    assert!(frame.contains("draft"), "{frame}");
    assert!(!frame.contains("BAD"), "{frame}");

    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('t'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(app.theme_mode(), ThemeMode::WarmLight);
    assert_eq!(app.active_view(), ActiveView::Chat);
}
