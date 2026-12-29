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
use std::process::Command;
use std::time::{Duration, Instant};

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, ControlCommand, EventPayload, EvidenceAdmission, EvidenceExit,
    SequencedEvent, SessionInfo, SoftInterruptSource, SubmissionKind, TurnDoneStatus,
    TurnLifecycleStatus, TurnStopReason, WorkflowStepState, WorkflowStepStatus,
    confirm_prompt_digest_hex,
};
use milieu_bridge::{BridgeConfig, BridgeError, MAX_SUN_PATH_BYTES};
use milieu_core::StreamProjection;
use milieu_tui::{
    ActiveView, FocusPane, InspectorTab, MilieuApp, ThemeMode, WorkItemView, resolve_config_dir,
    resolve_daemon_socket_path, should_detach_on_event, spawn_in_process_bridge,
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

    let buf_100 = render_buffer(&app, 100, 30);
    let grid_100 = buffer_text(&buf_100);
    println!("=== 100x30 OBSIDIAN ===\n{grid_100}\n=======================");
    let lines_100: Vec<&str> = grid_100.lines().collect();
    assert_eq!(lines_100.len(), 30);
    let borders_100 = border_cell_count(&grid_100);
    let ratio_100 = (borders_100 as f64) / (100.0 * 30.0);
    assert!(
        ratio_100 < 0.15,
        "100x30 border ratio {ratio_100:.4} ({borders_100}/3000) exceeds 15%"
    );
    assert!(
        grid_100.contains("Sessions") && grid_100.contains("Trace"),
        "100x30 must show 3-pane split:\n{grid_100}"
    );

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
    proj.on_hello("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1);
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
    bad_proj.on_hello("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 1);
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

#[test]
fn detach_during_active_turn_never_aborts_and_ctrl_x_aborts_explicitly() {
    let root = TempDirGuard::short("detach");
    let sock_path = root.path().join("d.sock");
    let daemon = ScriptedUdsDaemon::start(sock_path.clone());
    daemon.state.lock().unwrap().sessions.push(SessionInfo {
        work_item_id: 1,
        name: String::from("default"),
        model_id: String::from("local-mock"),
        active: true,
        turn_status: TurnLifecycleStatus::Active,
        created_ms: 1,
        last_activity_ms: 2,
        parked_seq: None,
    });

    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: sock_path,
        state_dir: Some(root.path().join("state")),
        client_kind: String::from("milieu-tui"),
    })
    .expect("spawn bridge");

    let mut app = MilieuApp::new();
    app.attach_bridge(handle);
    let _ = app.pump_bridge_once().expect("initial snapshot");

    // Simulate active turn in flight.
    app.apply_protocol_event(&ev(10, EventPayload::TurnStarted { turn_id: 77 }));
    app.apply_protocol_event(&ev(
        11,
        EventPayload::TextDelta {
            turn_id: 77,
            delta: String::from("working..."),
        },
    ));
    assert!(app.ui_state().is_provisional);

    // Keybar must document ^X abort when a turn is in flight.
    let active_frame = buffer_text(&render_buffer(&app, 120, 40));
    assert!(
        active_frame.contains("^X") && active_frame.contains("abort"),
        "active turn keybar must advertise ^X abort:\n{active_frame}"
    );

    // Ctrl+D must immediately detach even during an active turn (without aborting).
    let ctrl_d = TerminalEvent::Key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
    let mut last_ctrl_c = None;
    assert!(
        should_detach_on_event(&ctrl_d, &app, &mut last_ctrl_c),
        "Ctrl+D must allow detaching during an active turn"
    );

    // Double Ctrl+C must detach on second press without aborting on first press.
    let ctrl_c = TerminalEvent::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    let mut last_cc = None;
    assert!(!should_detach_on_event(&ctrl_c, &app, &mut last_cc));
    app.handle_terminal_event(ctrl_c.clone());
    assert!(should_detach_on_event(&ctrl_c, &app, &mut last_cc));

    // Esc and Ctrl+C during active turn must NEVER send AbortTurn.
    app.handle_terminal_event(key(KeyCode::Esc));
    let _ = app.pump_bridge_once().expect("pump");
    std::thread::sleep(Duration::from_millis(60));
    assert!(
        !daemon.state.lock().unwrap().abort_seen,
        "Ctrl+C / Esc / Ctrl+D must never abort an active turn"
    );

    // Explicit Ctrl+X MUST send AbortTurn { turn_id: 77 }.
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('x'),
        KeyModifiers::CONTROL,
    )));
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = app.pump_bridge_once().expect("pump abort");
        if daemon.state.lock().unwrap().abort_seen {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        daemon.state.lock().unwrap().abort_seen,
        "Ctrl+X must emit explicit AbortTurn"
    );
}

#[test]
fn sessions_focus_and_drawer_navigate_and_switch_work_item() {
    let root = TempDirGuard::short("sessnav");
    let sock_path = root.path().join("d.sock");
    let daemon = ScriptedUdsDaemon::start(sock_path.clone());
    {
        let mut st = daemon.state.lock().unwrap();
        st.sessions = vec![
            SessionInfo {
                work_item_id: 1,
                name: String::from("alpha"),
                model_id: String::from("local"),
                active: true,
                turn_status: TurnLifecycleStatus::Idle,
                created_ms: 1,
                last_activity_ms: 2,
                parked_seq: None,
            },
            SessionInfo {
                work_item_id: 2,
                name: String::from("beta"),
                model_id: String::from("local"),
                active: false,
                turn_status: TurnLifecycleStatus::Idle,
                created_ms: 2,
                last_activity_ms: 3,
                parked_seq: None,
            },
        ];
    }

    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: sock_path,
        state_dir: Some(root.path().join("state")),
        client_kind: String::from("milieu-tui"),
    })
    .expect("spawn bridge");

    let mut app = MilieuApp::new();
    app.attach_bridge(handle);
    app.set_work_items(vec![
        WorkItemView {
            work_item_id: String::from("1"),
            name: String::from("alpha"),
            model_id: String::from("local"),
            active: true,
            turn_status: String::from("idle"),
        },
        WorkItemView {
            work_item_id: String::from("2"),
            name: String::from("beta"),
            model_id: String::from("local"),
            active: false,
            turn_status: String::from("idle"),
        },
    ]);

    // Cycle Tab until FocusPane::Sessions is focused.
    while app.focus_pane() != FocusPane::Sessions {
        app.handle_terminal_event(key(KeyCode::Tab));
    }
    app.handle_terminal_event(key(KeyCode::Down));
    assert_eq!(app.runs_view().selected_work_item(), 1);
    app.handle_terminal_event(key(KeyCode::Enter));

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = app.pump_bridge_once().expect("pump switch");
        if daemon.state.lock().unwrap().active_work_item_id == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(daemon.state.lock().unwrap().active_work_item_id, 2);
    assert!(
        daemon
            .state
            .lock()
            .unwrap()
            .recorded_submissions
            .iter()
            .any(|s| {
                matches!(
                    s,
                    SubmissionKind::Control {
                        command: ControlCommand::SessionSwitch { name }
                    } if name == "beta"
                )
            })
    );

    // Ctrl+B drawer navigation back to alpha via 'k' + Enter.
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('b'),
        KeyModifiers::CONTROL,
    )));
    let drawer_frame = buffer_text(&render_buffer(&app, 80, 24));
    assert!(drawer_frame.contains("Sessions"), "{drawer_frame}");
    app.handle_terminal_event(key(KeyCode::Char('k')));
    app.handle_terminal_event(key(KeyCode::Enter));
    let deadline2 = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline2 {
        let _ = app.pump_bridge_once().expect("pump switch back");
        if daemon.state.lock().unwrap().active_work_item_id == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(daemon.state.lock().unwrap().active_work_item_id, 1);
}

#[test]
fn status_notice_clears_on_next_key_and_after_timeout() {
    let mut app = MilieuApp::new();
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('t'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(app.status_notice(), Some("Theme: paper"));
    let with_notice = buffer_text(&render_buffer(&app, 80, 24));
    assert!(with_notice.contains("Theme: paper"), "{with_notice}");

    // Next key clears transient notice and restores bottom keybar.
    app.handle_terminal_event(key(KeyCode::Right));
    assert!(app.status_notice().is_none());
    let restored = buffer_text(&render_buffer(&app, 80, 24));
    assert!(restored.contains("send"), "{restored}");

    // Timeout (~3s) also clears transient notice automatically.
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('t'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(app.status_notice(), Some("Theme: obsidian"));
    assert!(app.expire_status_notice(Instant::now() + Duration::from_secs(4)));
    assert!(app.status_notice().is_none());
}

#[test]
fn wrapped_stream_preserves_bottom_lines_and_clamps_page_up() {
    let mut app = MilieuApp::new();
    for i in 1..=10 {
        let long_reason = format!("Reasoning step {i}: {}", "analysis-segment ".repeat(14));
        app.apply_protocol_event(&ev(
            i * 3 - 2,
            EventPayload::ReasoningDelta {
                turn_id: i,
                delta: long_reason,
            },
        ));
        app.apply_protocol_event(&ev(
            i * 3 - 1,
            EventPayload::SoftInterrupt {
                source: SoftInterruptSource::UserSteer,
                client_id: Some(String::from("phone-gw")),
                note: format!("Long steer note {i}: {}", "word ".repeat(30)),
            },
        ));
        app.apply_protocol_event(&ev(
            i * 3,
            EventPayload::TurnDone {
                turn_id: i,
                success: true,
                stop_reason: TurnStopReason::Completed,
                pending_soft_interrupts: 0,
                status: TurnDoneStatus::Sealed,
            },
        ));
    }
    app.handle_terminal_event(TerminalEvent::Paste(String::from("TAIL_SENTINEL_VISIBLE")));
    app.handle_terminal_event(key(KeyCode::Enter));

    let frame = buffer_text(&render_buffer(&app, 80, 24));
    assert!(
        frame.contains("TAIL_SENTINEL_VISIBLE"),
        "wrapped stream lines must not clip newest bottom row:\n{frame}"
    );

    // Hammer PageUp 60 times: scroll_from_bottom must clamp cleanly so a single PageDown scrolls back.
    for _ in 0..60 {
        app.handle_terminal_event(key(KeyCode::PageUp));
    }
    let clamped = app.scroll_from_bottom();
    assert!(
        clamped > 0 && clamped < 250,
        "unexpected clamped scroll: {clamped}"
    );
    app.handle_terminal_event(key(KeyCode::PageDown));
    assert!(
        app.scroll_from_bottom() < clamped,
        "single PageDown must move immediately after clamped PageUp"
    );
}

#[test]
fn markdown_tables_and_composer_cursor_editing_and_multiline_80x24() {
    let mut app = MilieuApp::new();
    let md_table = "| Metric | Value |\n| --- | --- |\n| Latency | 12ms |\n| Status | ok |";
    app.apply_protocol_event(&ev(1, EventPayload::TurnStarted { turn_id: 1 }));
    app.apply_protocol_event(&ev(
        2,
        EventPayload::TextDelta {
            turn_id: 1,
            delta: String::from(md_table),
        },
    ));
    app.apply_protocol_event(&ev(
        3,
        EventPayload::TurnDone {
            turn_id: 1,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    ));
    let table_frame = buffer_text(&render_buffer(&app, 80, 24));
    for needle in ["Metric", "Value", "Latency", "12ms", "Status", "ok"] {
        assert!(
            table_frame.contains(needle),
            "missing table cell `{needle}`:\n{table_frame}"
        );
    }
    assert!(
        !table_frame.contains("| --- |"),
        "raw markdown table separator must be rendered, not leaked:\n{table_frame}"
    );

    // Composer cursor editing: Left, Right, Home, End, Ctrl+W, Ctrl+U.
    app.handle_terminal_event(TerminalEvent::Paste(String::from("hello world")));
    assert_eq!(app.composer_cursor(), 11);
    app.handle_terminal_event(key(KeyCode::Home));
    assert_eq!(app.composer_cursor(), 0);
    app.handle_terminal_event(key(KeyCode::Right));
    app.handle_terminal_event(key(KeyCode::Char('X')));
    assert_eq!(app.composer_text(), "hXello world");
    app.handle_terminal_event(key(KeyCode::End));
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('w'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(app.composer_text(), "hXello ");
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(app.composer_text(), "");

    // Visible cursor when non-empty.
    app.handle_terminal_event(TerminalEvent::Paste(String::from("abc")));
    app.handle_terminal_event(key(KeyCode::Left));
    let buf_cur = render_buffer(&app, 80, 24);
    let styles_c = find_text_styles(&buf_cur, "c");
    assert!(
        styles_c
            .iter()
            .flatten()
            .any(|st| st.add_modifier.contains(Modifier::BOLD)),
        "cursor over non-empty composer character must render highlighted"
    );

    // Multiline composer expands to >= 2 rows at 80x24 while keeping < 15% border overhead.
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    app.handle_terminal_event(key(KeyCode::Delete));
    app.handle_terminal_event(TerminalEvent::Paste(String::from("first_line")));
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::SHIFT,
    )));
    app.handle_terminal_event(TerminalEvent::Paste(String::from("second_line")));
    let multi_frame = buffer_text(&render_buffer(&app, 80, 24));
    assert!(
        multi_frame.contains("first_line") && multi_frame.contains("second_line"),
        "80x24 multiline composer must display >= 2 lines:\n{multi_frame}"
    );
    let ratio = (border_cell_count(&multi_frame) as f64) / (80.0 * 24.0);
    assert!(
        ratio < 0.15,
        "multiline 80x24 border ratio {ratio:.4} >= 15%"
    );
}

#[test]
fn evidence_pane_workflow_label_and_expandable_tool_output() {
    let mut app = MilieuApp::new();
    // Switch inspector to Evidence tab.
    while app.inspector_tab() != InspectorTab::Evidence {
        app.handle_terminal_event(key(KeyCode::Tab));
    }
    let empty_evid = buffer_text(&render_buffer(&app, 120, 40));
    assert!(
        !empty_evid.contains("10/10 tokens"),
        "Evidence pane must not display static placeholder:\n{empty_evid}"
    );

    app.apply_protocol_event(&ev(
        1,
        EventPayload::EvidencePublished {
            turn_id: 4,
            title: String::from("cargo-test"),
            summary: String::from("42 passed"),
            artifact_ref: Some(String::from("art://run-4")),
            admission: EvidenceAdmission::Checked,
            exit: Some(EvidenceExit::Code(0)),
        },
    ));
    let populated_evid = buffer_text(&render_buffer(&app, 120, 40));
    assert!(
        populated_evid.contains("cargo-test")
            && populated_evid.contains("checked")
            && populated_evid.contains("exit 0"),
        "Evidence pane must render EvidencePublished entries:\n{populated_evid}"
    );

    // WorkflowRunView.label rendered in Runs view.
    app.apply_protocol_event(&ev(
        2,
        EventPayload::WorkflowProgress {
            turn_id: 4,
            workflow: String::from("release-gate"),
            label: String::from("Phase-Verify"),
            completed_steps: 1,
            total_steps: 2,
            steps: vec![WorkflowStepStatus {
                label: String::from("Audit"),
                state: WorkflowStepState::Done,
            }],
        },
    ));
    app.open_runs_view();
    let runs_frame = buffer_text(&render_buffer(&app, 100, 26));
    assert!(
        runs_frame.contains("Phase-Verify"),
        "Runs view must render WorkflowRunView.label:\n{runs_frame}"
    );
    app.handle_terminal_event(key(KeyCode::Esc));

    // ToolCall output_preview collapsed by default and expanded on Ctrl+O.
    app.apply_protocol_event(&ev(
        3,
        EventPayload::ToolCallCard {
            turn_id: 4,
            running: false,
            call_id: String::from("tc-9"),
            tool_name: String::from("read_file"),
            args_preview: String::from("src/lib.rs"),
            exit_code: Some(0),
            duration_ms: Some(7),
            stdout_sha256: None,
            diff_preview: None,
            output_preview: String::from("TOOL_OUTPUT_SECRET_DETAIL"),
            truncated: None,
        },
    ));
    let collapsed = buffer_text(&render_buffer(&app, 120, 40));
    assert!(
        !collapsed.contains("TOOL_OUTPUT_SECRET_DETAIL"),
        "Tool output_preview must start collapsed:\n{collapsed}"
    );
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('o'),
        KeyModifiers::CONTROL,
    )));
    let expanded = buffer_text(&render_buffer(&app, 120, 40));
    assert!(
        expanded.contains("TOOL_OUTPUT_SECRET_DETAIL"),
        "Ctrl+O must expand ToolCall output_preview:\n{expanded}"
    );
}

#[test]
fn in_process_resolve_park_and_cli_approve_switches_inactive_work_item() {
    let root = TempDirGuard::short("approve_e2e");
    let sock_path = root.path().join("d.sock");
    let daemon = ScriptedUdsDaemon::start(sock_path.clone());

    let args = r#"{"rel_path":"src/main.rs"}"#;
    let prompt = "Allow edit?";
    let digest = confirm_prompt_digest_hex("rule-write", "edit_file", args, prompt);

    let parked_w1 = SequencedEvent {
        seq: 5,
        work_item_id: 1,
        payload: EventPayload::TurnParked {
            turn_id: 11,
            reason_summary: String::from("parked w1"),
            expires_ms: None,
            approval: ApprovalPayload {
                rule_id: String::from("rule-write"),
                tool_name: String::from("edit_file"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from(prompt),
                target_path: Some(String::from("src/main.rs")),
                unified_diff: Some(String::from("+ok")),
                command_preview: None,
                digest: digest.clone(),
            },
        },
    };
    let parked_w2 = SequencedEvent {
        seq: 9,
        work_item_id: 2,
        payload: EventPayload::TurnParked {
            turn_id: 22,
            reason_summary: String::from("parked w2"),
            expires_ms: None,
            approval: ApprovalPayload {
                rule_id: String::from("rule-write"),
                tool_name: String::from("edit_file"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from(prompt),
                target_path: Some(String::from("src/main.rs")),
                unified_diff: Some(String::from("+ok")),
                command_preview: None,
                digest,
            },
        },
    };
    {
        let mut st = daemon.state.lock().unwrap();
        st.active_work_item_id = 1;
        st.sessions = vec![
            SessionInfo {
                work_item_id: 1,
                name: String::from("w1"),
                model_id: String::from("local"),
                active: true,
                turn_status: TurnLifecycleStatus::Parked,
                created_ms: 1,
                last_activity_ms: 2,
                parked_seq: Some(5),
            },
            SessionInfo {
                work_item_id: 2,
                name: String::from("w2"),
                model_id: String::from("local"),
                active: false,
                turn_status: TurnLifecycleStatus::Parked,
                created_ms: 2,
                last_activity_ms: 3,
                parked_seq: Some(9),
            },
        ];
        st.parked_by_wid.insert(1, parked_w1);
        st.parked_by_wid.insert(2, parked_w2);
    }

    // Part A: In-process bridge resolves approval directly via BridgeCommand::ResolvePark
    // with epoch-seeded request_id >= 1e12.
    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: sock_path.clone(),
        state_dir: Some(root.path().join("state")),
        client_kind: String::from("milieu-tui"),
    })
    .expect("spawn bridge");
    let mut app = MilieuApp::new();
    app.attach_bridge(handle);
    let _ = app
        .pump_bridge_once()
        .expect("pump initial parked snapshot");
    assert_eq!(app.active_view(), ActiveView::Approval);
    app.handle_terminal_event(key(KeyCode::Char('y')));

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = app.pump_bridge_once().expect("pump resolve");
        if !daemon.state.lock().unwrap().resolved_parks.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    {
        let st = daemon.state.lock().unwrap();
        assert!(
            st.resolved_parks.contains(&(1, 11, 5, true)),
            "in-process bridge must resolve park on wid 1: {:?}",
            st.resolved_parks
        );
        assert!(
            st.recorded_submit_ids
                .iter()
                .all(|&id| id >= 1_000_000_000_000),
            "bridge_driver request_ids must be epoch-seeded >= 1e12: {:?}",
            st.recorded_submit_ids
        );
    }
    drop(app);

    // Part B: `milieu approve --work-item 2 ...` while work_item 1 is active MUST switch & resolve!
    let output = Command::new(env!("CARGO_BIN_EXE_milieu"))
        .args([
            "approve",
            "--socket",
            sock_path.to_str().expect("utf8 sock"),
            "--work-item",
            "2",
            "--turn-id",
            "22",
            "--expected-seq",
            "9",
            "--yes",
        ])
        .output()
        .expect("run milieu approve");
    assert!(
        output.status.success(),
        "milieu approve --work-item 2 failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let st = daemon.state.lock().unwrap();
    assert_eq!(st.active_work_item_id, 2);
    assert!(
        st.resolved_parks.contains(&(2, 22, 9, true)),
        "milieu approve --work-item 2 must resolve wid 2 park: {:?}",
        st.resolved_parks
    );
}

#[test]
fn tui_renders_system_profiles_and_route_evidence_within_border_budget() {
    let mut app = MilieuApp::new();
    // Default custody/endpoint slug is `local-only` with zero persona buckets or raw vendor paths.
    assert_eq!(app.ui_state().profile_label, "local-only");

    // Apply session list carrying legacy raw vendor ID -> strips `accounts/.../` prefix to opaque slug.
    app.set_work_items(vec![WorkItemView {
        work_item_id: String::from("1"),
        name: String::from("default"),
        model_id: String::from("accounts/fireworks/models/deepseek-v4p1-flash-1017"),
        active: true,
        turn_status: String::from("idle"),
    }]);
    assert_eq!(app.ui_state().profile_label, "deepseek-v4p1-flash-1017");

    // Empty, trailing-slash, or unsafe slug characters fail closed to `local-only`; canonical custody
    // modes (`LOCAL-ONLY`, `EGRESS-PERMITTED`, `SOVEREIGN`) normalize case-insensitively while opaque
    // endpoint slugs (`ep-moirai_1.0:local`) pass through trimmed verbatim.
    for (raw_slug, expected_slug) in [
        ("   ", "local-only"),
        ("accounts/fireworks/models/", "local-only"),
        ("bad<slug>", "local-only"),
        ("bad slug", "local-only"),
        ("  LOCAL-ONLY  ", "local-only"),
        ("  SOVEREIGN  ", "sovereign"),
        ("  ep-moirai_1.0:local  ", "ep-moirai_1.0:local"),
        ("  EGRESS-PERMITTED  ", "egress-permitted"),
    ] {
        app.set_work_items(vec![WorkItemView {
            work_item_id: String::from("1"),
            name: String::from("default"),
            model_id: String::from(raw_slug),
            active: true,
            turn_status: String::from("idle"),
        }]);
        assert_eq!(
            app.ui_state().profile_label,
            expected_slug,
            "unexpected normalized slug for `{raw_slug}`"
        );
    }

    // Apply switch_model ControlApplied to opaque endpoint `ep-moirai-s` and publish route evidence.
    app.apply_protocol_event(&SequencedEvent {
        seq: 1,
        work_item_id: 1,
        payload: EventPayload::ControlApplied {
            ok: true,
            command: ControlCommand::SwitchModel {
                model_id: String::from("ep-moirai-s"),
            },
            active_session: String::from("default"),
            sessions: vec![String::from("default")],
            session_cards: vec![],
            summary: String::from("Switched active endpoint to `ep-moirai-s`"),
            zone2_pct: None,
            reasoning_effort: None,
            active_work_item_id: 1,
        },
    });
    app.apply_protocol_event(&SequencedEvent {
        seq: 2,
        work_item_id: 1,
        payload: EventPayload::EvidencePublished {
            turn_id: 1,
            title: String::from("profile · ep-moirai-s"),
            summary: String::from("endpoint=ep-moirai-s · custody=local-only · kv_hit=96%"),
            artifact_ref: None,
            admission: EvidenceAdmission::Checked,
            exit: None,
        },
    });
    assert_eq!(app.ui_state().profile_label, "ep-moirai-s");

    for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
        let buf = render_buffer(&app, w, h);
        let rendered = buffer_text(&buf);
        assert!(
            rendered.contains("ep-moirai-s"),
            "TUI {w}x{h} must render active opaque endpoint `ep-moirai-s`:\n{rendered}"
        );
        assert!(
            !rendered.contains("accounts/fireworks/"),
            "TUI {w}x{h} must never leak raw vendor paths:\n{rendered}"
        );
        let borders = border_cell_count(&rendered);
        let ratio = (borders as f64) / f64::from(u32::from(w) * u32::from(h));
        assert!(
            ratio < 0.15,
            "TUI {w}x{h} border ratio {ratio:.3} must stay < 0.15"
        );
        if w >= 100 {
            assert!(
                rendered.contains("profile") && rendered.contains("kv_hit=96%"),
                "TUI 120x40 Trace inspector must surface active endpoint and route receipt:\n{rendered}"
            );
        }
    }
}

#[test]
fn tui_composer_auto_steers_based_on_live_turn_state() {
    let root = TempDirGuard::short("autosteer");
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
    .expect("spawn bridge");

    let mut app = MilieuApp::new();
    app.attach_bridge(handle);
    let idle_grid = buffer_text(&render_buffer(&app, 80, 24));
    assert!(
        idle_grid.contains("prompt · ready"),
        "idle composer must show prompt · ready:\n{idle_grid}"
    );
    app.handle_terminal_event(TerminalEvent::Paste(String::from("first")));
    app.handle_terminal_event(key(KeyCode::Enter));
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = app.pump_bridge_once().expect("pump");
        if daemon
            .state
            .lock()
            .unwrap()
            .recorded_submissions
            .iter()
            .any(|s| matches!(s, SubmissionKind::NewTurn { text, .. } if text == "first"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    app.apply_protocol_event(&ev(10, EventPayload::TurnStarted { turn_id: 7 }));
    let active_grid = buffer_text(&render_buffer(&app, 80, 24));
    assert!(
        active_grid.contains("prompt · steer"),
        "active composer must show prompt · steer:\n{active_grid}"
    );
    app.handle_terminal_event(TerminalEvent::Paste(String::from("nudge")));
    app.handle_terminal_event(key(KeyCode::Enter));
    let deadline2 = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline2 {
        let _ = app.pump_bridge_once().expect("pump");
        if daemon
            .state
            .lock()
            .unwrap()
            .recorded_submissions
            .iter()
            .any(|s| matches!(s, SubmissionKind::Steer { text } if text == "nudge"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let st = daemon.state.lock().unwrap();
    assert!(
        st.recorded_submissions
            .iter()
            .any(|s| matches!(s, SubmissionKind::NewTurn { text, .. } if text == "first")),
        "idle submit must emit NewTurn: {:?}",
        st.recorded_submissions
    );
    assert!(
        st.recorded_submissions
            .iter()
            .any(|s| matches!(s, SubmissionKind::Steer { text } if text == "nudge")),
        "active submit must auto-steer: {:?}",
        st.recorded_submissions
    );
}
