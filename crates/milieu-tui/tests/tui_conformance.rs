#![forbid(unsafe_code)]

//! Independent M3.1 verifier suite for `milieu-tui`:
//! - Provisional text/reasoning dimming (`Modifier::DIM`) sealing on `TurnDone`.
//! - `Retract` -> `Response::Messages` full repaint removing retracted tokens.
//! - `AppMode::Approval` overlay rendering, local SHA-256 digest verification (fail-closed),
//!   `[a]` tool-class gating & disabled state, and `stale_park` recovery.
//! - `"—"` unknown cost display (never `"$0.00"`).
//! - Archived compaction fold toggle, read-only Runs view, and `SoftInterrupt{client_id}` indicator.
//! - Zero-flag `UnixStream::pair()` bridge roundtrip with bracketed paste, clean detach, and VCR replay.

mod tui_conformance_support;

use std::path::Path;
use std::time::{Duration, Instant};

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, EventPayload, SequencedEvent, SessionInfo, SubmissionKind,
    TurnLifecycleStatus, confirm_prompt_digest_hex,
};
use milieu_bridge::vcr::{CassetteKey, VcrConfig, VcrMode, VcrStore};
use milieu_bridge::{BridgeConfig, BridgeError, MAX_SUN_PATH_BYTES};
use milieu_core::{StreamProjection, translate_hexcore_event_to_tau};
use milieu_tui::{
    ActiveView, MilieuApp, WorkItemView, resolve_config_dir, resolve_daemon_socket_path,
    spawn_in_process_bridge,
};
use ratatui::style::Modifier;
use serde::{Deserialize, Serialize};
use serde_json::json;

use tui_conformance_support::{
    ScriptedUdsDaemon, TempDirGuard, buffer_text, find_text_styles, key, render_buffer,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RecordedTranscript {
    lines: Vec<String>,
}

struct ApprovalFrameArgs<'a> {
    seq: u64,
    tool_name: &'a str,
    rule_id: &'a str,
    canonical_args_json: Option<&'a str>,
    confirm_prompt: &'a str,
    digest: &'a str,
    target_path: Option<&'a str>,
    unified_diff: Option<&'a str>,
    command_preview: Option<&'a str>,
}

fn approval_frame_json(spec: ApprovalFrameArgs<'_>) -> String {
    json!({
        "type": "approval_required",
        "seq": spec.seq,
        "turn_id": 1,
        "reason": "Action requires operator confirmation",
        "expires_ms": 1_700_000_005_000_u64,
        "tool_name": spec.tool_name,
        "rule_id": spec.rule_id,
        "confirm_prompt": spec.confirm_prompt,
        "canonical_args_json": spec.canonical_args_json,
        "target_path": spec.target_path,
        "unified_diff": spec.unified_diff,
        "command_preview": spec.command_preview,
        "digest": spec.digest,
    })
    .to_string()
}

#[test]
fn provisional_deltas_render_dim_and_seal_solid_on_turn_done() {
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

    let buf_dim = render_buffer(&app, 90, 24);
    let text_styles = find_text_styles(&buf_dim, "provisional reply");
    assert!(
        !text_styles.is_empty(),
        "expected provisional reply in buffer:\n{}",
        buffer_text(&buf_dim)
    );
    for run in &text_styles {
        assert!(
            run.iter().all(|st| st.add_modifier.contains(Modifier::DIM)),
            "expected every cell of provisional text to carry Modifier::DIM, got {run:?}"
        );
    }

    let reason_styles = find_text_styles(&buf_dim, "thinking step");
    assert!(!reason_styles.is_empty());
    for run in &reason_styles {
        assert!(
            run.iter().all(|st| st.add_modifier.contains(Modifier::DIM)),
            "expected provisional reasoning to carry Modifier::DIM, got {run:?}"
        );
    }

    app.apply_tau_line(
        r#"{"type":"turn_done","turn_id":1,"success":true,"stop_reason":"completed","status":"sealed","pending_soft_interrupts":0,"cost_label":"—"}"#,
    )
    .unwrap();

    let buf_solid = render_buffer(&app, 90, 24);
    let sealed_styles = find_text_styles(&buf_solid, "provisional reply");
    assert!(
        !sealed_styles.is_empty(),
        "expected sealed reply after TurnDone:\n{}",
        buffer_text(&buf_solid)
    );
    for run in &sealed_styles {
        assert!(
            run.iter()
                .all(|st| !st.add_modifier.contains(Modifier::DIM)),
            "expected committed text to drop Modifier::DIM after TurnDone, got {run:?}"
        );
    }
}

#[test]
fn retract_via_messages_snapshot_repaints_without_retracted_text() {
    let mut projection = StreamProjection::new();
    let mut app = MilieuApp::new();

    for ev in [
        SequencedEvent {
            seq: 1,
            work_item_id: 1,
            payload: EventPayload::TurnStarted { turn_id: 1 },
        },
        SequencedEvent {
            seq: 2,
            work_item_id: 1,
            payload: EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("clean prefix "),
            },
        },
        SequencedEvent {
            seq: 3,
            work_item_id: 1,
            payload: EventPayload::TextDelta {
                turn_id: 1,
                delta: String::from("SECRET_RETRACTED_TOKEN"),
            },
        },
    ] {
        projection.apply_event(&ev).unwrap();
        for line in translate_hexcore_event_to_tau(&ev, &projection) {
            app.apply_tau_line(&line).unwrap();
        }
    }

    let before = buffer_text(&render_buffer(&app, 90, 24));
    assert!(before.contains("SECRET_RETRACTED_TOKEN"));

    let retract = SequencedEvent {
        seq: 4,
        work_item_id: 1,
        payload: EventPayload::Retract {
            turn_id: 1,
            to_seq: 2,
        },
    };
    projection.apply_event(&retract).unwrap();
    for line in translate_hexcore_event_to_tau(&retract, &projection) {
        app.apply_tau_line(&line).unwrap();
    }

    let after = buffer_text(&render_buffer(&app, 90, 24));
    assert!(
        after.contains("clean prefix"),
        "expected un-retracted prefix in buffer:\n{after}"
    );
    assert!(
        !after.contains("SECRET_RETRACTED_TOKEN"),
        "retracted text must vanish after Response::Messages repaint:\n{after}"
    );
}

#[test]
fn approval_overlay_renders_diff_verifies_digest_gates_session_scope_and_handles_stale_park() {
    let mut app = MilieuApp::new();
    let args = r#"{"path":"src/lib.rs"}"#;
    let prompt = "Apply edit to src/lib.rs?";
    let digest = confirm_prompt_digest_hex("rule-fs-write", "patch_apply", args, prompt);

    let frame = approval_frame_json(ApprovalFrameArgs {
        seq: 7,
        tool_name: "patch_apply",
        rule_id: "rule-fs-write",
        canonical_args_json: Some(args),
        confirm_prompt: prompt,
        digest: &digest,
        target_path: Some("src/lib.rs"),
        unified_diff: Some("--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new"),
        command_preview: Some("git apply --check"),
    });
    app.apply_tau_line(&frame).unwrap();
    assert_eq!(app.active_view(), ActiveView::Approval);

    let overlay = app.approval_overlay().expect("approval overlay active");
    assert!(overlay.digest_verified);
    assert_eq!(
        overlay.valid_session_scope,
        Some(ApprovalScope::SessionWrites)
    );

    let rendered = buffer_text(&render_buffer(&app, 100, 30));
    for needle in [
        "patch_apply",
        "rule-fs-write",
        "src/lib.rs",
        "+new",
        "git apply --check",
        "1700000005000",
        "[a]",
    ] {
        assert!(
            rendered.contains(needle),
            "approval overlay missing `{needle}`:\n{rendered}"
        );
    }

    app.handle_terminal_event(key(KeyCode::Char('a')));
    let d_session = app
        .take_pending_approval_decision()
        .expect("[a] emits SessionWrites decision");
    assert!(d_session.approved);
    assert_eq!(d_session.scope, Some(ApprovalScope::SessionWrites));
    assert_eq!(d_session.expected_seq, 7);

    // Re-arm same park and verify [y] -> Once and SessionNet tool -> SessionNet.
    app.apply_tau_line(&frame).unwrap();
    app.handle_terminal_event(key(KeyCode::Char('y')));
    let d_once = app
        .take_pending_approval_decision()
        .expect("[y] emits Once decision");
    assert!(d_once.approved);
    assert_eq!(d_once.scope, Some(ApprovalScope::Once));

    let net_args = r#"{"url":"https://example.org"}"#;
    let net_prompt = "Fetch external URL?";
    let net_digest = confirm_prompt_digest_hex("rule-net", "web_verify_fact", net_args, net_prompt);
    app.apply_tau_line(&approval_frame_json(ApprovalFrameArgs {
        seq: 8,
        tool_name: "web_verify_fact",
        rule_id: "rule-net",
        canonical_args_json: Some(net_args),
        confirm_prompt: net_prompt,
        digest: &net_digest,
        target_path: None,
        unified_diff: None,
        command_preview: None,
    }))
    .unwrap();
    app.handle_terminal_event(key(KeyCode::Char('a')));
    let d_net = app
        .take_pending_approval_decision()
        .expect("[a] emits SessionNet for web_verify_fact");
    assert_eq!(d_net.scope, Some(ApprovalScope::SessionNet));

    // Unknown tool disables [a] cleanly.
    let unk_args = r#"{"target":"all"}"#;
    let unk_prompt = "Run custom tool?";
    let unk_digest = confirm_prompt_digest_hex("rule-unk", "custom_tool", unk_args, unk_prompt);
    app.apply_tau_line(&approval_frame_json(ApprovalFrameArgs {
        seq: 9,
        tool_name: "custom_tool",
        rule_id: "rule-unk",
        canonical_args_json: Some(unk_args),
        confirm_prompt: unk_prompt,
        digest: &unk_digest,
        target_path: None,
        unified_diff: None,
        command_preview: None,
    }))
    .unwrap();
    assert_eq!(
        app.approval_overlay().unwrap().valid_session_scope,
        None,
        "unknown tool must have no session scope"
    );
    let unk_rendered = buffer_text(&render_buffer(&app, 100, 30));
    assert!(
        !unk_rendered.contains("[a]"),
        "disabled [a] must not render as actionable:\n{unk_rendered}"
    );
    app.handle_terminal_event(key(KeyCode::Char('a')));
    assert!(
        app.take_pending_approval_decision().is_none(),
        "disabled [a] must not emit ApprovalDecision"
    );

    // Fail-closed on tampered digest: [y] and [a] blocked; [n] allowed.
    let bad_digest = "0".repeat(64);
    app.apply_tau_line(&approval_frame_json(ApprovalFrameArgs {
        seq: 10,
        tool_name: "patch_apply",
        rule_id: "rule-fs-write",
        canonical_args_json: Some(args),
        confirm_prompt: prompt,
        digest: &bad_digest,
        target_path: Some("src/lib.rs"),
        unified_diff: None,
        command_preview: None,
    }))
    .unwrap();
    assert!(!app.approval_overlay().unwrap().digest_verified);
    let bad_rendered = buffer_text(&render_buffer(&app, 100, 30));
    assert!(
        bad_rendered.to_ascii_lowercase().contains("mismatch"),
        "expected digest mismatch warning:\n{bad_rendered}"
    );
    app.handle_terminal_event(key(KeyCode::Char('y')));
    assert!(app.take_pending_approval_decision().is_none());
    app.handle_terminal_event(key(KeyCode::Char('a')));
    assert!(app.take_pending_approval_decision().is_none());
    app.handle_terminal_event(key(KeyCode::Char('n')));
    let deny = app
        .take_pending_approval_decision()
        .expect("[n] remains allowed on digest mismatch");
    assert!(!deny.approved);
    assert_eq!(deny.scope, None);

    // Stale/expired park notice via apply_parked_approval + handle_resolve_park_error.
    let valid_payload = ApprovalPayload {
        rule_id: String::from("rule-fs-write"),
        tool_name: String::from("patch_apply"),
        canonical_args_json: String::from(args),
        confirm_prompt: String::from(prompt),
        target_path: Some(String::from("src/lib.rs")),
        unified_diff: None,
        command_preview: None,
        digest: String::new(),
    };
    let mut projection = StreamProjection::new();
    let _ = projection.apply_event(&SequencedEvent {
        seq: 11,
        work_item_id: 1,
        payload: EventPayload::TurnParked {
            turn_id: 1,
            reason_summary: String::from("parked"),
            expires_ms: Some(12345),
            approval: ApprovalPayload {
                digest: confirm_prompt_digest_hex(
                    &valid_payload.rule_id,
                    &valid_payload.tool_name,
                    &valid_payload.canonical_args_json,
                    &valid_payload.confirm_prompt,
                ),
                ..valid_payload
            },
        },
    });
    app.apply_parked_approval(projection.parked().unwrap());
    assert_eq!(app.active_view(), ActiveView::Approval);
    app.handle_resolve_park_error("stale_park", "park sequence expired");
    assert_eq!(app.active_view(), ActiveView::Chat);
    assert!(app.approval_overlay().is_none());
    let stale_status = app.status_notice().unwrap_or("");
    assert!(
        stale_status.to_ascii_lowercase().contains("stale")
            || stale_status.to_ascii_lowercase().contains("expired"),
        "expected non-fatal stale-approval notice, got `{stale_status}`"
    );
}

#[test]
fn status_bar_displays_em_dash_when_cost_unknown_and_formats_known_cost() {
    let mut app = MilieuApp::new();
    app.apply_tau_line(
        r#"{"type":"telemetry","turn_id":1,"total_tokens":42,"input_tokens":20,"cached_tokens":0,"output_tokens":22,"tokens_per_sec":12.5,"zone2_ctx_pct":4,"cost_label":"—"}"#,
    )
    .unwrap();
    let unknown = buffer_text(&render_buffer(&app, 90, 24));
    assert!(unknown.contains('—'), "expected em-dash cost:\n{unknown}");
    assert!(
        !unknown.contains("$0.00"),
        "unknown cost must never render $0.00:\n{unknown}"
    );

    app.apply_tau_line(
        r#"{"type":"telemetry","turn_id":1,"total_tokens":90,"input_tokens":40,"cached_tokens":0,"output_tokens":50,"tokens_per_sec":18.0,"zone2_ctx_pct":8,"cost_label":"$0.04"}"#,
    )
    .unwrap();
    let known = buffer_text(&render_buffer(&app, 90, 24));
    assert!(known.contains("$0.04"), "expected formatted cost:\n{known}");
}

#[test]
fn archived_compaction_block_folds_by_default_and_expands_on_toggle() {
    let mut app = MilieuApp::new();
    app.push_archived_compaction(
        "Archived turn summary (3 turns)",
        "HIDDEN_ARCHIVED_DETAIL_LINE",
    );

    let collapsed = buffer_text(&render_buffer(&app, 90, 24));
    assert!(collapsed.contains("Archived turn summary (3 turns)"));
    assert!(
        !collapsed.contains("HIDDEN_ARCHIVED_DETAIL_LINE"),
        "archived block should be folded by default:\n{collapsed}"
    );

    assert!(app.toggle_archived_fold(0));
    let expanded = buffer_text(&render_buffer(&app, 90, 24));
    assert!(
        expanded.contains("HIDDEN_ARCHIVED_DETAIL_LINE"),
        "archived details should render after expand:\n{expanded}"
    );
}

#[test]
fn runs_view_displays_workflow_progress_and_rejects_task_mutations_as_read_only() {
    let mut app = MilieuApp::new();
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
    let rendered = buffer_text(&render_buffer(&app, 100, 26));
    assert!(rendered.contains("verify-gate"), "{rendered}");
    assert!(rendered.contains("Running xtask verify"), "{rendered}");
    assert!(
        rendered.contains("2/5") || rendered.contains("2 / 5"),
        "{rendered}"
    );
    assert!(rendered.contains("main-session"), "{rendered}");

    // Mutation keys must leave work_items intact and surface read-only notice.
    for ch in ['n', 'd', 'e'] {
        app.handle_terminal_event(key(KeyCode::Char(ch)));
    }
    assert_eq!(app.runs_view().work_items.len(), 1);
    let after = buffer_text(&render_buffer(&app, 100, 26)).to_ascii_lowercase();
    assert!(
        after.contains("read-only") || after.contains("read only"),
        "expected read-only notice in Runs view:\n{after}"
    );
}

#[test]
fn soft_interrupt_renders_client_id_and_note_visibly() {
    let mut app = MilieuApp::new();
    app.apply_tau_line(
        r#"{"type":"soft_interrupt","source":"gateway","client_id":"gw-mobile-9","note":"check diff first"}"#,
    )
    .unwrap();

    let rendered = buffer_text(&render_buffer(&app, 100, 24));
    assert!(rendered.contains("gw-mobile-9"), "{rendered}");
    assert!(rendered.contains("check diff first"), "{rendered}");
}

#[test]
fn zero_flag_unix_stream_pair_bridge_roundtrip_paste_detach_and_vcr_replay() {
    // Path resolution invariants: no /tmp fallback, sun_path < 108 check enforced.
    assert!(resolve_daemon_socket_path(None, None).is_err());
    assert!(resolve_config_dir(None, None).is_err());
    let resolved = resolve_daemon_socket_path(None, Some(Path::new("/run/user/1000"))).unwrap();
    assert_eq!(resolved, Path::new("/run/user/1000/hexcore/daemon.sock"));

    let root = TempDirGuard::short("pair");
    let too_long = root.path().join("s".repeat(MAX_SUN_PATH_BYTES));
    assert!(matches!(
        resolve_daemon_socket_path(Some(&too_long), None),
        Err(BridgeError::SocketPathTooLong { .. })
    ));

    let sock_path = root.path().join("d.sock");
    let daemon = ScriptedUdsDaemon::start(sock_path.clone());

    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: sock_path,
        state_dir: Some(root.path().join("state")),
        client_kind: String::from("milieu-tui"),
    })
    .expect("spawn in-process UnixStream::pair bridge");

    let mut app = MilieuApp::new();
    app.attach_bridge(handle).expect("attach bridge stream");
    app.handle_terminal_event(TerminalEvent::Paste(String::from("hello via paste")));
    app.handle_terminal_event(key(KeyCode::Enter));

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
        "expected streamed daemon response over UnixStream::pair():\n{rendered}"
    );
    assert!(!app.ui_state().is_provisional);

    // Verify VCR record + replay determinism over the recorded transcript.
    let vcr_dir = root.path().join("vcr");
    let key = CassetteKey::parse("tui_pair_roundtrip").unwrap();
    let transcript = RecordedTranscript {
        lines: vec![
            String::from(
                r#"{"type":"text_delta","turn_id":1,"delta":"bridge-echo:hello via paste","provisional":true}"#,
            ),
            String::from(
                r#"{"type":"turn_done","turn_id":1,"success":true,"stop_reason":"completed","status":"sealed","pending_soft_interrupts":0,"cost_label":"—"}"#,
            ),
        ],
    };
    let rec_cfg = VcrConfig {
        mode: VcrMode::RecordIfMissing,
        dir: vcr_dir.clone(),
    };
    let rec = VcrStore::open(&rec_cfg.dir).unwrap();
    rec.put(&key, &transcript).unwrap();
    let rep_cfg = VcrConfig {
        mode: VcrMode::ReplayOnly,
        dir: vcr_dir,
    };
    assert_eq!(rep_cfg.mode, VcrMode::ReplayOnly);
    let rep = VcrStore::open(&rep_cfg.dir).unwrap();
    assert_eq!(
        rep.get::<RecordedTranscript>(&key).unwrap().unwrap(),
        transcript
    );

    // Detaching / dropping MilieuApp closes UnixStream::pair() cleanly without AbortTurn.
    drop(app);
    std::thread::sleep(Duration::from_millis(60));
    let st = daemon.state.lock().expect("lock daemon state");
    assert!(!st.abort_seen, "detaching TUI must never send AbortTurn");
    assert!(
        st.recorded_submissions.iter().any(|s| matches!(
            s,
            SubmissionKind::NewTurn { text, .. } if text == "hello via paste"
        )),
        "expected NewTurn submission from pasted composer input: {:?}",
        st.recorded_submissions
    );
}

#[test]
fn regression_b1_b3_b4_and_provisional_turn_id_continuity() {
    use std::process::Command;

    let root = TempDirGuard::short("treg");
    let sock_path = root.path().join("d.sock");
    let daemon = ScriptedUdsDaemon::start(sock_path.clone());
    let args = r#"{"rel_path":"src/lib.rs"}"#;
    let prompt = "Allow write?";
    let digest = confirm_prompt_digest_hex("rule-write", "write_file", args, prompt);
    {
        let mut st = daemon.state.lock().unwrap();
        st.sessions.push(SessionInfo {
            work_item_id: 1,
            name: String::from("default"),
            model_id: String::from("local-mock"),
            active: true,
            turn_status: TurnLifecycleStatus::Parked,
            created_ms: 1,
            last_activity_ms: 2,
            parked_seq: Some(5),
        });
        st.parked = Some(SequencedEvent {
            seq: 5,
            work_item_id: 1,
            payload: EventPayload::TurnParked {
                turn_id: 7,
                reason_summary: String::from("pre-parked"),
                expires_ms: Some(1_900_000_000_000),
                approval: ApprovalPayload {
                    rule_id: String::from("rule-write"),
                    tool_name: String::from("write_file"),
                    canonical_args_json: String::from(args),
                    confirm_prompt: String::from(prompt),
                    target_path: Some(String::from("src/lib.rs")),
                    unified_diff: Some(String::from("line1\nline2\nline3\nline4")),
                    command_preview: None,
                    digest: digest.clone(),
                },
            },
        });
    }

    // B3: `milieu tui --work-item nonexistent` fails cleanly before enabling raw mode.
    let bad_cli = Command::new(env!("CARGO_BIN_EXE_milieu"))
        .args([
            "tui",
            "--socket",
            sock_path.to_str().unwrap(),
            "--work-item",
            "nonexistent",
        ])
        .output()
        .expect("run milieu tui --work-item nonexistent");
    assert!(!bad_cli.status.success());
    let stderr = String::from_utf8_lossy(&bad_cli.stderr).to_ascii_lowercase();
    assert!(stderr.contains("unknown work item"), "{stderr}");

    // B1: Attaching to an already-parked daemon enters ActiveView::Approval automatically.
    let handle = spawn_in_process_bridge(BridgeConfig {
        socket_path: sock_path,
        state_dir: Some(root.path().join("state")),
        client_kind: String::from("milieu-tui-b1"),
    })
    .expect("spawn bridge for parked daemon");
    let mut app = MilieuApp::new();
    app.attach_bridge(handle).expect("attach parked bridge");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = app.pump_bridge_once().expect("pump bridge");
        if app.active_view() == ActiveView::Approval {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.active_view(), ActiveView::Approval);

    // B4.2: diff_scroll keys (j/k) scroll diff; handle_resolve_park_error queues get_messages;
    // stale snapshot clears approval_overlay back to Chat.
    app.handle_terminal_event(key(KeyCode::Char('j')));
    assert_eq!(app.approval_overlay().unwrap().diff_scroll(), 1);
    app.handle_terminal_event(key(KeyCode::Char('k')));
    assert_eq!(app.approval_overlay().unwrap().diff_scroll(), 0);

    app.handle_resolve_park_error("stale_park", "expired");
    assert_eq!(app.active_view(), ActiveView::Chat);
    assert!(app.approval_overlay().is_none());
    let out_lines = app.take_outbound_tau_lines();
    assert!(
        out_lines
            .iter()
            .any(|l| l.contains(r#""type":"get_messages""#)),
        "{out_lines:?}"
    );

    // Re-arm approval and verify stale `messages` snapshot clears it cleanly.
    app.apply_tau_line(&approval_frame_json(ApprovalFrameArgs {
        seq: 5,
        tool_name: "write_file",
        rule_id: "rule-write",
        canonical_args_json: Some(args),
        confirm_prompt: prompt,
        digest: &digest,
        target_path: Some("src/lib.rs"),
        unified_diff: Some("+ok"),
        command_preview: None,
    }))
    .unwrap();
    assert_eq!(app.active_view(), ActiveView::Approval);
    app.apply_tau_line(r#"{"type":"messages","messages":[]}"#)
        .unwrap();
    assert_eq!(app.active_view(), ActiveView::Chat);
    assert!(app.approval_overlay().is_none());

    // B4.1: CompactionSummary ("system" role in messages) -> archived fold + F3/z cycling.
    app.apply_tau_line(
        r#"{"type":"messages","messages":[{"role":"system","content":"Summary 1\nHIDDEN_COMPACT_BODY_1"},{"role":"system","content":"Summary 2\nHIDDEN_COMPACT_BODY_2"}]}"#,
    )
    .unwrap();
    assert_eq!(app.ui_state().archived_blocks.len(), 2);
    let collapsed = buffer_text(&render_buffer(&app, 100, 26));
    assert!(!collapsed.contains("HIDDEN_COMPACT_BODY_1"));
    assert!(!collapsed.contains("HIDDEN_COMPACT_BODY_2"));

    app.handle_terminal_event(key(KeyCode::F(3)));
    let exp2 = buffer_text(&render_buffer(&app, 100, 26));
    assert!(exp2.contains("HIDDEN_COMPACT_BODY_2"), "{exp2}");
    app.handle_terminal_event(key(KeyCode::F(3)));
    app.handle_terminal_event(key(KeyCode::Char('z')));
    let exp1 = buffer_text(&render_buffer(&app, 100, 26));
    assert!(exp1.contains("HIDDEN_COMPACT_BODY_1"), "{exp1}");

    // B4.3: Runs step states + Enter switches work item (sending switch_session).
    app.set_work_items(vec![
        WorkItemView {
            work_item_id: String::from("1"),
            name: String::from("default"),
            model_id: String::from("local-mock"),
            active: true,
            turn_status: String::from("idle"),
        },
        WorkItemView {
            work_item_id: String::from("2"),
            name: String::from("branch-wi"),
            model_id: String::from("local-mock"),
            active: false,
            turn_status: String::from("idle"),
        },
    ]);
    app.apply_tau_line(
        r#"{"type":"workflow_progress","turn_id":2,"workflow":"eng","label":"Step 2","completed_steps":1,"total_steps":3,"steps":[{"name":"Build","status":"done"},{"name":"Test","status":"active"},{"name":"Ship","status":"queued"}]}"#,
    )
    .unwrap();
    app.open_runs_view();
    let runs_buf = buffer_text(&render_buffer(&app, 100, 28));
    for badge in ["[done]", "[active]", "[queued]", "Build", "Test", "Ship"] {
        assert!(
            runs_buf.contains(badge),
            "Runs missing `{badge}`:\n{runs_buf}"
        );
    }
    app.handle_terminal_event(key(KeyCode::Down));
    app.handle_terminal_event(key(KeyCode::Enter));
    assert_eq!(app.active_view(), ActiveView::Chat);
    assert!(
        app.status_notice()
            .unwrap_or("")
            .contains("Switched to work item 2")
    );
    let sw_lines = app.take_outbound_tau_lines();
    assert!(
        sw_lines.iter().any(
            |l| l.contains(r#""type":"switch_session""#) && l.contains(r#""work_item_id":"2""#)
        ),
        "{sw_lines:?}"
    );

    // #3: Restored provisional turn_id continuity across deltas & Retract.
    app.apply_tau_line(
        r#"{"type":"messages","messages":[{"role":"assistant","content":"prefix ","turn_id":42,"provisional":true}]}"#,
    )
    .unwrap();
    assert_eq!(app.ui_state().active_turn_id, Some(42));
    app.apply_tau_line(r#"{"type":"text_delta","turn_id":42,"delta":"suffix","provisional":true}"#)
        .unwrap();
    let cont_buf = buffer_text(&render_buffer(&app, 100, 24));
    assert!(cont_buf.contains("prefix suffix"), "{cont_buf}");

    // B4.4: Esc / Ctrl+C while turn active emits abort + ToolCall.truncated renders cleanly.
    app.handle_terminal_event(key(KeyCode::Esc));
    let esc_lines = app.take_outbound_tau_lines();
    assert!(
        esc_lines.iter().any(|l| l.contains(r#""type":"abort""#)),
        "{esc_lines:?}"
    );
    app.handle_terminal_event(TerminalEvent::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    )));
    let ctrl_c_lines = app.take_outbound_tau_lines();
    assert!(
        ctrl_c_lines.iter().any(|l| l.contains(r#""type":"abort""#)),
        "{ctrl_c_lines:?}"
    );
    app.apply_tau_line(
        r#"{"type":"tool_call","turn_id":42,"running":false,"call_id":"tc-1","tool_name":"shell_exec","args_preview":"{}","output_preview":"head","truncated":{"spilled_ref":"spill://7","omitted_bytes":1024}}"#,
    )
    .unwrap();
    let tc_buf = buffer_text(&render_buffer(&app, 100, 24));
    assert!(
        tc_buf.contains("1024B omitted") && tc_buf.contains("spill://7"),
        "{tc_buf}"
    );
}
