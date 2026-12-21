#![forbid(unsafe_code)]

//! Verifier suite for first-party `milieu-tui` workbench:
//! - Provisional text/reasoning dimming (`Modifier::DIM`) sealing on `TurnDone`.
//! - `Retract` repaint removing retracted tokens.
//! - Approval overlay digest fail-closed check, `[a]` tool-class gating, `stale_park` recovery.
//! - `"—"` unknown cost display (never `"$0.00"`).
//! - Archived compaction fold, read-only Runs view, `SoftInterrupt{client_id}` indicator.
//! - Direct typed `mpsc` bridge roundtrip, bracketed paste, clean detach.
//! - Populated high-cardinality `TestBackend` geometry & `< 15%` border-cell oracles at `80×24` & `120×40`.

mod tui_conformance_support;

use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, EventPayload, SequencedEvent, SessionInfo, SubmissionKind,
    TurnDoneStatus, TurnLifecycleStatus, TurnStopReason, WorkflowStepState, WorkflowStepStatus,
    confirm_prompt_digest_hex,
};
use milieu_bridge::{BridgeConfig, BridgeError, MAX_SUN_PATH_BYTES};
use milieu_core::StreamProjection;
use milieu_tui::{
    ActiveView, MilieuApp, ThemeMode, WorkItemView, resolve_config_dir, resolve_daemon_socket_path,
    spawn_in_process_bridge,
};
use ratatui::style::Modifier;

use tui_conformance_support::{
    ScriptedUdsDaemon, TempDirGuard, buffer_text, find_text_styles, key, render_buffer,
};

fn ev(seq: u64, payload: EventPayload) -> SequencedEvent {
    SequencedEvent {
        seq,
        work_item_id: 1,
        payload,
    }
}

fn border_cell_count(text: &str) -> usize {
    text.chars()
        .filter(|c| {
            matches!(
                c,
                '─' | '│' | '┴' | '┬' | '├' | '┤' | '┌' | '┐' | '└' | '┘' | '┼'
            )
        })
        .count()
}

#[test]
fn tui_geometry_and_border_ratio_oracles_at_80x24_and_120x40() {
    let mut app = MilieuApp::fixture_populated();

    let buf_80 = render_buffer(&app, 80, 24);
    let grid_80 = buffer_text(&buf_80);
    println!("=== 80x24 OBSIDIAN ===\n{grid_80}\n======================");
    let lines_80: Vec<&str> = grid_80.lines().collect();
    assert_eq!(lines_80.len(), 24);
    let borders_80 = border_cell_count(&grid_80);
    let ratio_80 = (borders_80 as f64) / (80.0 * 24.0);
    assert!(
        ratio_80 < 0.15,
        "80x24 border ratio {ratio_80:.4} ({borders_80}/1920) exceeds 15%"
    );
    // At < 100 cols, Sessions rail and right Inspector are auto-hidden.
    assert!(
        !grid_80.contains("Sessions"),
        "80x24 should collapse Sessions rail:\n{grid_80}"
    );
    assert!(grid_80.contains("prompt ·"), "{grid_80}");

    let buf_120 = render_buffer(&app, 120, 40);
    let grid_120 = buffer_text(&buf_120);
    println!("=== 120x40 OBSIDIAN ===\n{grid_120}\n=======================");
    let lines_120: Vec<&str> = grid_120.lines().collect();
    assert_eq!(lines_120.len(), 40);
    let borders_120 = border_cell_count(&grid_120);
    let ratio_120 = (borders_120 as f64) / (120.0 * 40.0);
    assert!(
        ratio_120 < 0.15,
        "120x40 border ratio {ratio_120:.4} ({borders_120}/4800) exceeds 15%"
    );
    assert!(
        grid_120.contains("Sessions"),
        "120x40 must show Sessions rail:\n{grid_120}"
    );
    assert!(
        grid_120.contains("Trace"),
        "120x40 must show Inspector Trace tab:\n{grid_120}"
    );
    assert!(grid_120.contains("ui-overhaul"), "{grid_120}");

    // Warm-Light Paper parity check.
    app.set_theme_mode(ThemeMode::WarmLight);
    let light_120 = buffer_text(&render_buffer(&app, 120, 40));
    assert!(light_120.contains("paper"), "{light_120}");
}

#[test]
fn provisional_deltas_render_dim_and_seal_solid_on_turn_done() {
    let mut app = MilieuApp::new();
    app.apply_protocol_event(&ev(1, EventPayload::TurnStarted { turn_id: 1 }));
    app.apply_protocol_event(&ev(
        2,
        EventPayload::ReasoningDelta {
            turn_id: 1,
            delta: String::from("thinking step"),
        },
    ));
    app.apply_protocol_event(&ev(
        3,
        EventPayload::TextDelta {
            turn_id: 1,
            delta: String::from("provisional reply"),
        },
    ));

    let buf_dim = render_buffer(&app, 90, 24);
    for run in find_text_styles(&buf_dim, "provisional reply") {
        assert!(run.iter().all(|st| st.add_modifier.contains(Modifier::DIM)));
    }
    for run in find_text_styles(&buf_dim, "thinking step") {
        assert!(run.iter().all(|st| st.add_modifier.contains(Modifier::DIM)));
    }

    app.apply_protocol_event(&ev(
        4,
        EventPayload::TurnDone {
            turn_id: 1,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    ));
    let buf_solid = render_buffer(&app, 90, 24);
    let sealed_styles = find_text_styles(&buf_solid, "provisional reply");
    assert!(!sealed_styles.is_empty());
    for run in sealed_styles {
        assert!(
            run.iter()
                .all(|st| !st.add_modifier.contains(Modifier::DIM))
        );
    }
}

#[test]
fn retract_repaints_without_retracted_text() {
    let mut app = MilieuApp::new();
    app.apply_protocol_event(&ev(1, EventPayload::TurnStarted { turn_id: 1 }));
    app.apply_protocol_event(&ev(
        2,
        EventPayload::TextDelta {
            turn_id: 1,
            delta: String::from("clean prefix "),
        },
    ));
    app.apply_protocol_event(&ev(
        3,
        EventPayload::TextDelta {
            turn_id: 1,
            delta: String::from("SECRET_RETRACTED_TOKEN"),
        },
    ));
    assert!(buffer_text(&render_buffer(&app, 90, 24)).contains("SECRET_RETRACTED_TOKEN"));

    app.apply_protocol_event(&ev(
        4,
        EventPayload::Retract {
            turn_id: 1,
            to_seq: 2,
        },
    ));
    let after = buffer_text(&render_buffer(&app, 90, 24));
    assert!(after.contains("clean prefix"), "{after}");
    assert!(!after.contains("SECRET_RETRACTED_TOKEN"), "{after}");
}

#[test]
fn approval_overlay_verifies_digest_gates_scope_and_handles_stale_park() {
    let mut app = MilieuApp::new();
    let args = r#"{"path":"src/lib.rs"}"#;
    let prompt = "Apply edit to src/lib.rs?";
    let digest = confirm_prompt_digest_hex("rule-fs-write", "patch_apply", args, prompt);

    let mut proj = StreamProjection::new();
    proj.on_hello("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1, 0);
    let _ = proj.apply_event(&ev(
        7,
        EventPayload::TurnParked {
            turn_id: 1,
            reason_summary: String::from("confirm"),
            expires_ms: Some(1_700_000_005_000),
            approval: ApprovalPayload {
                tool_name: String::from("patch_apply"),
                rule_id: String::from("rule-fs-write"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from(prompt),
                target_path: Some(String::from("src/lib.rs")),
                unified_diff: Some(String::from("@@ -1 +1 @@\n-old\n+new")),
                command_preview: Some(String::from("git apply --check")),
                digest,
            },
        },
    ));
    app.apply_parked_approval(proj.parked().unwrap());
    assert_eq!(app.active_view(), ActiveView::Approval);

    let rendered = buffer_text(&render_buffer(&app, 100, 30));
    for needle in [
        "patch_apply",
        "rule-fs-write",
        "src/lib.rs",
        "+new",
        "session_writes",
    ] {
        assert!(rendered.contains(needle), "missing `{needle}`:\n{rendered}");
    }
    app.handle_terminal_event(key(KeyCode::Char('a')));
    let dec = app.take_pending_approval_decision().expect("SessionWrites");
    assert_eq!(dec.scope, Some(ApprovalScope::SessionWrites));
    assert_eq!(dec.expected_seq, 7);

    // Tampered digest blocks [y] and [a]; [n] still allowed.
    let mut bad_proj = StreamProjection::new();
    bad_proj.on_hello("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 1, 0);
    let _ = bad_proj.apply_event(&ev(
        9,
        EventPayload::TurnParked {
            turn_id: 2,
            reason_summary: String::from("tampered"),
            expires_ms: None,
            approval: ApprovalPayload {
                tool_name: String::from("patch_apply"),
                rule_id: String::from("rule-fs-write"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from(prompt),
                target_path: None,
                unified_diff: None,
                command_preview: None,
                digest: "0".repeat(64),
            },
        },
    ));
    app.apply_parked_approval(bad_proj.parked().unwrap());
    app.handle_terminal_event(key(KeyCode::Char('y')));
    assert!(app.take_pending_approval_decision().is_none());
    app.handle_terminal_event(key(KeyCode::Char('a')));
    assert!(app.take_pending_approval_decision().is_none());
    app.handle_terminal_event(key(KeyCode::Char('n')));
    assert!(!app.take_pending_approval_decision().unwrap().approved);

    // Stale park clears overlay and shows status notice.
    app.apply_parked_approval(proj.parked().unwrap());
    app.handle_resolve_park_error("stale_park", "expired");
    assert_eq!(app.active_view(), ActiveView::Chat);
    assert!(app.approval_overlay().is_none());
    assert!(app.status_notice().unwrap_or("").contains("stale_park"));
}

#[test]
fn cost_em_dash_archived_fold_runs_read_only_and_soft_interrupt() {
    let mut app = MilieuApp::new();
    assert!(buffer_text(&render_buffer(&app, 90, 24)).contains('—'));
    assert!(!buffer_text(&render_buffer(&app, 90, 24)).contains("$0.00"));

    app.push_archived_compaction("Archived summary", "HIDDEN_ARCHIVE_BODY");
    assert!(!buffer_text(&render_buffer(&app, 90, 24)).contains("HIDDEN_ARCHIVE_BODY"));
    assert!(app.toggle_archived_fold(0));
    assert!(buffer_text(&render_buffer(&app, 90, 24)).contains("HIDDEN_ARCHIVE_BODY"));

    app.apply_protocol_event(&ev(
        1,
        EventPayload::SoftInterrupt {
            source: hexcore_protocol::SoftInterruptSource::UserSteer,
            client_id: Some(String::from("gw-mobile-9")),
            note: String::from("check diff first"),
        },
    ));
    let si = buffer_text(&render_buffer(&app, 100, 24));
    assert!(
        si.contains("gw-mobile-9") && si.contains("check diff first"),
        "{si}"
    );

    app.set_work_items(vec![WorkItemView {
        work_item_id: String::from("1"),
        name: String::from("main-session"),
        model_id: String::from("local-mock"),
        active: true,
        turn_status: String::from("live"),
    }]);
    app.apply_protocol_event(&ev(
        2,
        EventPayload::WorkflowProgress {
            turn_id: 1,
            workflow: String::from("verify-gate"),
            label: String::from("Running xtask"),
            completed_steps: 2,
            total_steps: 5,
            steps: vec![WorkflowStepStatus {
                label: String::from("Build"),
                state: WorkflowStepState::Done,
            }],
        },
    ));
    app.open_runs_view();
    let runs_buf = buffer_text(&render_buffer(&app, 100, 26));
    assert!(
        runs_buf.contains("verify-gate") && runs_buf.contains("2/5"),
        "{runs_buf}"
    );
    app.handle_terminal_event(key(KeyCode::Char('d')));
    assert_eq!(app.runs_view().work_items.len(), 1);
    assert!(
        buffer_text(&render_buffer(&app, 100, 26))
            .to_ascii_lowercase()
            .contains("read-only")
    );
}

#[test]
fn direct_bridge_roundtrip_paste_detach_and_park_entry() {
    assert!(resolve_daemon_socket_path(None, None).is_err());
    assert!(resolve_config_dir(None, None).is_err());
    assert_eq!(
        resolve_daemon_socket_path(None, Some(Path::new("/run/user/1000"))).unwrap(),
        Path::new("/run/user/1000/hexcore/daemon.sock")
    );
    let root = TempDirGuard::short("pair");
    let too_long = root.path().join("s".repeat(MAX_SUN_PATH_BYTES));
    assert!(matches!(
        resolve_daemon_socket_path(Some(&too_long), None),
        Err(BridgeError::SocketPathTooLong { .. })
    ));

    let sock_path = root.path().join("d.sock");
    let daemon = ScriptedUdsDaemon::start(sock_path.clone());
    daemon.state.lock().unwrap().sessions.push(SessionInfo {
        work_item_id: 1,
        name: String::from("default"),
        model_id: String::from("local-mock"),
        active: true,
        turn_status: TurnLifecycleStatus::Idle,
        created_ms: 1,
        last_activity_ms: 2,
        parked_seq: None,
    });

    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: sock_path,
        state_dir: Some(root.path().join("state")),
        client_kind: String::from("milieu-tui"),
    })
    .expect("spawn direct bridge");

    let mut app = MilieuApp::new();
    app.attach_bridge(handle);
    app.handle_terminal_event(TerminalEvent::Paste(String::from("hello via paste")));
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut rendered = String::new();
    while Instant::now() < deadline {
        let _ = app.pump_bridge_once().expect("pump bridge");
        rendered = buffer_text(&render_buffer(&app, 100, 24));
        if rendered.contains("bridge-echo:hello via paste") && !app.ui_state().is_provisional {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        rendered.contains("bridge-echo:hello via paste"),
        "{rendered}"
    );
    drop(app);
    std::thread::sleep(Duration::from_millis(50));
    let st = daemon.state.lock().unwrap();
    assert!(!st.abort_seen);
    assert!(st.recorded_submissions.iter().any(|s| matches!(
        s,
        SubmissionKind::NewTurn { text, .. } if text == "hello via paste"
    )));
}
