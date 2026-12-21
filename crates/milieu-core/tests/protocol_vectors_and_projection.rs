#![forbid(unsafe_code)]

//! Independent M2.1 verifier suite for `milieu-core`:
//! - Replays all 183 `hexcore-protocol` codec vectors and 10 digest vectors.
//! - Tests `StreamProjection` (provisional buffers, `Retract`, `TurnDone`, `TurnParked`, dedup, unknown cost).
//! - Tests tool-class session-scope classifier and Tau <-> HexCore translation tables.
//! - Tests `BoundedJsonlReader` against 10x oversize `.jsonl` payloads without OOM.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hexcore_protocol::json::Json;
use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, ControlCommand, EventPayload, InFlightTurn, ResponseResult,
    SequencedEvent, SessionCardCount, SubmissionKind, ToolOutputTruncated, TurnDoneStatus,
    TurnLifecycleStatus, TurnStopReason, VisibleRecord, VisibleRecordKind, WorkflowStepState,
    WorkflowStepStatus, confirm_prompt_digest_hex, decode_event, decode_frame, encode_event,
    encode_frame, sha256_hex,
};
use milieu_core::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, JsonlError, ProjectionStepOutcome,
    StreamProjection, TauInbound, TranslatedTauRequest, classify_tool_scope,
    encode_tau_messages_snapshot, parse_tau_request, translate_hexcore_event_to_tau,
    translate_tau_request,
};

fn json_field<'a>(val: &'a Json, key: &str) -> Option<&'a Json> {
    match val {
        Json::Object(map) => map.get(key),
        _ => None,
    }
}

fn json_str(val: &Json) -> Option<&str> {
    match val {
        Json::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn json_arr(val: &Json) -> Option<&[Json]> {
    match val {
        Json::Array(arr) => Some(arr.as_slice()),
        _ => None,
    }
}

fn host_target_triple() -> String {
    if let Ok(out) = Command::new("rustc").arg("-vV").output()
        && out.status.success()
        && let Ok(text) = String::from_utf8(out.stdout)
        && let Some(host) = text
            .lines()
            .find_map(|line| line.strip_prefix("host:"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return host.to_owned();
    }
    match (std::env::consts::ARCH, std::env::consts::OS) {
        (arch, "linux") => format!("{arch}-unknown-linux-gnu"),
        (arch, "macos") => format!("{arch}-apple-darwin"),
        _ => String::from("x86_64-unknown-linux-gnu"),
    }
}

fn locate_hexcore_vectors_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HEXCORE_VECTORS_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let host = host_target_triple();
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let out = Command::new("cargo")
        .args([
            "metadata",
            "--format-version=1",
            "--offline",
            "--locked",
            "--filter-platform",
            &host,
        ])
        .current_dir(&manifest_dir)
        .output()
        .expect("run cargo metadata --offline --locked --filter-platform");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let raw = String::from_utf8(out.stdout).expect("valid utf8 metadata");
    let meta = Json::parse(&raw).expect("parse cargo metadata JSON");
    let packages = json_field(&meta, "packages")
        .and_then(json_arr)
        .expect("metadata.packages");
    for pkg in packages {
        if json_field(pkg, "name").and_then(json_str) == Some("hexcore-protocol") {
            let manifest = json_field(pkg, "manifest_path")
                .and_then(json_str)
                .expect("hexcore-protocol manifest_path");
            return Path::new(manifest)
                .parent()
                .expect("manifest parent")
                .join("vectors");
        }
    }
    panic!("hexcore-protocol package not found in cargo metadata");
}

#[test]
fn replays_all_hexcore_protocol_digest_and_codec_vectors() {
    let vectors_dir = locate_hexcore_vectors_dir();
    assert!(vectors_dir.join("digest.json").is_file());

    let digest_raw = fs::read_to_string(vectors_dir.join("digest.json")).expect("read digest.json");
    let digest_doc = Json::parse(&digest_raw).expect("parse digest.json");

    let refs = json_field(&digest_doc, "sha256_reference")
        .and_then(json_arr)
        .expect("sha256_reference");
    assert_eq!(refs.len(), 3);
    for entry in refs {
        let input = json_field(entry, "input")
            .and_then(json_str)
            .expect("input");
        let expected = json_field(entry, "digest")
            .and_then(json_str)
            .expect("digest");
        assert_eq!(sha256_hex(input.as_bytes()), expected);
    }

    let digest_cases = json_field(&digest_doc, "cases")
        .and_then(json_arr)
        .expect("digest cases");
    assert_eq!(digest_cases.len(), 7);
    for entry in digest_cases {
        let rule_id = json_field(entry, "rule_id").and_then(json_str).unwrap();
        let tool = json_field(entry, "tool_name").and_then(json_str).unwrap();
        let args = json_field(entry, "canonical_args_json")
            .and_then(json_str)
            .unwrap();
        let prompt = json_field(entry, "confirm_prompt")
            .and_then(json_str)
            .unwrap();
        let expected = json_field(entry, "digest").and_then(json_str).unwrap();
        assert_eq!(
            confirm_prompt_digest_hex(rule_id, tool, args, prompt),
            expected
        );
    }

    let mut total_codec = 0usize;
    for file_name in [
        "device_admin.json",
        "envelope.json",
        "errors.json",
        "hello.json",
        "queries.json",
        "resolve_park.json",
        "submit.json",
    ] {
        let raw = fs::read_to_string(vectors_dir.join("codec").join(file_name)).expect(file_name);
        let doc = Json::parse(&raw).expect("parse codec file");
        let cases = json_field(&doc, "cases").and_then(json_arr).expect("cases");
        for case in cases {
            total_codec += 1;
            let name = json_field(case, "name").and_then(json_str).unwrap();
            let line = json_field(case, "json").and_then(json_str).unwrap();
            match json_field(case, "expect").and_then(json_str).unwrap() {
                "roundtrip" => {
                    let expected = json_field(case, "canonical")
                        .and_then(json_str)
                        .unwrap_or(line);
                    let frame = decode_frame(line)
                        .unwrap_or_else(|e| panic!("{file_name}::{name} failed: {e}"));
                    assert_eq!(encode_frame(&frame), expected, "{file_name}::{name}");
                }
                "reject" => {
                    let code = json_field(case, "error_code").and_then(json_str).unwrap();
                    let err = decode_frame(line).unwrap_err();
                    assert_eq!(err.code.as_str(), code, "{file_name}::{name}");
                }
                other => panic!("unexpected expect `{other}`"),
            }
        }
    }

    let ev_raw = fs::read_to_string(vectors_dir.join("codec/events.json")).expect("events.json");
    let ev_doc = Json::parse(&ev_raw).expect("parse events.json");
    for case in json_field(&ev_doc, "cases").and_then(json_arr).unwrap() {
        total_codec += 1;
        let name = json_field(case, "name").and_then(json_str).unwrap();
        let line = json_field(case, "json").and_then(json_str).unwrap();
        match json_field(case, "expect").and_then(json_str).unwrap() {
            "roundtrip" => {
                let expected = json_field(case, "canonical")
                    .and_then(json_str)
                    .unwrap_or(line);
                let ev = decode_event(line).unwrap_or_else(|e| panic!("events::{name}: {e}"));
                assert_eq!(encode_event(&ev), expected, "events::{name}");
            }
            "reject" => {
                let code = json_field(case, "error_code").and_then(json_str).unwrap();
                assert_eq!(decode_event(line).unwrap_err().code.as_str(), code);
            }
            other => panic!("unexpected expect `{other}`"),
        }
    }
    assert_eq!(total_codec, 183, "expected all 183 codec vectors");
}

#[test]
fn stream_projection_handles_provisional_retract_dedup_park_and_turn_done() {
    let mut proj = StreamProjection::new();
    assert_eq!(proj.format_cost_label(), "—");

    assert!(proj.on_hello("0123456789abcdef0123456789abcdef", 1, 0));
    assert!(!proj.on_hello("0123456789abcdef0123456789abcdef", 1, 0));

    let ev = |seq: u64, payload: EventPayload| SequencedEvent {
        seq,
        work_item_id: 1,
        payload,
    };

    proj.apply_event(&ev(1, EventPayload::TurnStarted { turn_id: 7 }))
        .unwrap();
    assert_eq!(proj.turn_status(), TurnLifecycleStatus::Active);
    assert!(proj.is_provisional());

    proj.apply_event(&ev(
        2,
        EventPayload::TextDelta {
            turn_id: 7,
            delta: String::from("Keep "),
        },
    ))
    .unwrap();
    proj.apply_event(&ev(
        3,
        EventPayload::TextDelta {
            turn_id: 7,
            delta: String::from("DROP_ME"),
        },
    ))
    .unwrap();
    assert_eq!(proj.provisional_text(), "Keep DROP_ME");

    // Duplicate seq <= head_seq is ignored idempotently.
    assert_eq!(
        proj.apply_event(&ev(
            3,
            EventPayload::TextDelta {
                turn_id: 7,
                delta: String::from("DUP"),
            },
        ))
        .unwrap(),
        ProjectionStepOutcome::IgnoredDuplicate { seq: 3 }
    );
    assert_eq!(proj.provisional_text(), "Keep DROP_ME");

    // Retract seq > 2 strips "DROP_ME".
    let retract_ev = ev(
        4,
        EventPayload::Retract {
            turn_id: 7,
            to_seq: 2,
        },
    );
    assert_eq!(
        proj.apply_event(&retract_ev).unwrap(),
        ProjectionStepOutcome::Retracted {
            turn_id: 7,
            to_seq: 2,
        }
    );
    assert_eq!(proj.provisional_text(), "Keep ");

    let tau_retract = translate_hexcore_event_to_tau(&retract_ev, &proj);
    assert_eq!(tau_retract.len(), 1);
    assert!(tau_retract[0].contains(r#""type":"messages""#));
    assert!(tau_retract[0].contains("Keep "));
    assert!(!tau_retract[0].contains("DROP_ME"));

    // TurnParked verifies confirm_prompt_digest and tool-class scope.
    let args = r#"{"rel_path":"src/lib.rs","content":"ok\n"}"#;
    let valid_digest =
        confirm_prompt_digest_hex("confirm-workspace-write", "write_file", args, "Allow?");
    let parked_ev = ev(
        5,
        EventPayload::TurnParked {
            turn_id: 7,
            reason_summary: String::from("confirm"),
            expires_ms: None,
            approval: ApprovalPayload {
                tool_name: String::from("write_file"),
                rule_id: String::from("confirm-workspace-write"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from("Allow?"),
                target_path: Some(String::from("src/lib.rs")),
                unified_diff: None,
                command_preview: None,
                digest: valid_digest,
            },
        },
    );
    match proj.apply_event(&parked_ev).unwrap() {
        ProjectionStepOutcome::TurnParked(p) => {
            assert!(p.digest_verified);
            assert_eq!(p.valid_session_scope, Some(ApprovalScope::SessionWrites));
        }
        other => panic!("expected TurnParked, got {other:?}"),
    }
    assert_eq!(proj.turn_status(), TurnLifecycleStatus::Parked);

    // Unknown cost stays "—", never "$0.00".
    proj.apply_event(&ev(
        6,
        EventPayload::RuntimeTelemetry {
            turn_id: 7,
            total_tokens: 10,
            input_tokens: 8,
            cached_tokens: 0,
            output_tokens: 2,
            tokens_per_sec: 50,
            kv_z1_pct: 100,
            kv_z2_pct: 10,
            kv_z3_pct: 0,
            kv_total_pct: 20,
            zone2_ctx_pct: 5,
            turn_cost_uusd: None,
        },
    ))
    .unwrap();
    assert_eq!(proj.format_cost_label(), "—");

    // TurnDone seals provisional text.
    proj.apply_event(&ev(
        7,
        EventPayload::TurnDone {
            turn_id: 7,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 1,
            status: TurnDoneStatus::Sealed,
        },
    ))
    .unwrap();
    assert!(!proj.is_provisional());
    assert_eq!(proj.turn_status(), TurnLifecycleStatus::Sealed);
    assert_eq!(proj.committed_turns().len(), 1);
    assert_eq!(proj.committed_turns()[0].text, "Keep ");
    assert!(proj.parked().is_none());
}

#[test]
fn tool_scope_classifier_and_tau_translation_tables() {
    for net_tool in ["web_verify_fact", "web_fetch_external"] {
        assert_eq!(
            classify_tool_scope(net_tool),
            Some(ApprovalScope::SessionNet)
        );
    }
    for write_tool in [
        "patch_apply",
        "edit_file",
        "write_file",
        "exec_command",
        "profile_probe",
        "shell_exec",
    ] {
        assert_eq!(
            classify_tool_scope(write_tool),
            Some(ApprovalScope::SessionWrites)
        );
    }
    for untyped in ["read_file", "search_files", "workspace_manifest", "unknown"] {
        assert_eq!(classify_tool_scope(untyped), None);
    }

    let steer = parse_tau_request(r#"{"type":"steer","session_id":"1","text":"focus"}"#).unwrap();
    assert_eq!(
        translate_tau_request(&steer, Some(7), "s1"),
        TranslatedTauRequest::Submit(SubmissionKind::Steer {
            text: String::from("focus"),
        })
    );

    for forbidden in [
        r#"{"type":"login","provider":"openai"}"#,
        r#"{"type":"execute_tool","session_id":"1","tool_name":"bash","arguments":{}}"#,
        r#"{"type":"fire_hook","name":"h","data":{}}"#,
        r#"{"type":"reload_plugins","session_id":"1"}"#,
        r#"{"type":"task_create","project_name":"p","title":"t"}"#,
    ] {
        let parsed = parse_tau_request(forbidden).unwrap();
        assert!(matches!(parsed, TauInbound::Unsupported { .. }));
        assert!(matches!(
            translate_tau_request(&parsed, None, "s1"),
            TranslatedTauRequest::Reject { .. }
        ));
    }
}

#[test]
fn bounded_jsonl_reader_rejects_10x_oversize_without_oom() {
    let mut reader = BoundedJsonlReader::new(DEFAULT_MAX_DECODED_BYTES, false);
    // Feed 10 * DEFAULT_MAX_DECODED_BYTES (80 MiB) in 1 MiB chunks without '\n'.
    // Must trip LineTooLong on the 9th chunk before allocating anywhere near 80 MiB.
    let one_mib = vec![b'a'; 1_048_576];
    let mut tripped = None;
    for chunk_idx in 0..80 {
        match reader.push_chunk(&one_mib) {
            Ok(lines) => assert!(lines.is_empty(), "chunk {chunk_idx}"),
            Err(e) => {
                tripped = Some((chunk_idx, e));
                break;
            }
        }
    }
    match tripped {
        Some((idx, JsonlError::LineTooLong { limit, .. })) => {
            assert!(idx <= 8, "reader buffered too far before rejecting: {idx}");
            assert_eq!(limit, DEFAULT_MAX_DECODED_BYTES);
        }
        other => panic!("expected LineTooLong on oversize stream, got {other:?}"),
    }

    let mut strict_reader = BoundedJsonlReader::new(1024, false);
    assert_eq!(
        strict_reader.push_chunk(b"{\"a\":1}\n{\"b\":").unwrap(),
        vec![String::from("{\"a\":1}")]
    );
    assert_eq!(strict_reader.finish(), Err(JsonlError::IncompleteLine));
}

#[test]
fn regression_b2_b4_and_provisional_turn_id_snapshot_invariants() {
    let epoch = String::from("0123456789abcdef0123456789abcdef");
    let mut proj = StreamProjection::new();
    let ev = |seq: u64, work_item_id: u128, payload: EventPayload| SequencedEvent {
        seq,
        work_item_id,
        payload,
    };

    proj.apply_event(&ev(1, 1, EventPayload::TurnStarted { turn_id: 1 }))
        .unwrap();
    proj.apply_event(&ev(
        2,
        1,
        EventPayload::TextDelta {
            turn_id: 1,
            delta: String::from("turn one"),
        },
    ))
    .unwrap();
    proj.apply_event(&ev(
        3,
        1,
        EventPayload::RuntimeTelemetry {
            turn_id: 1,
            total_tokens: 10,
            input_tokens: 4,
            cached_tokens: 0,
            output_tokens: 6,
            tokens_per_sec: 10,
            kv_z1_pct: 1,
            kv_z2_pct: 1,
            kv_z3_pct: 0,
            kv_total_pct: 1,
            zone2_ctx_pct: 1,
            turn_cost_uusd: Some(25_000),
        },
    ))
    .unwrap();
    proj.apply_event(&ev(
        4,
        1,
        EventPayload::TurnDone {
            turn_id: 1,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    ))
    .unwrap();
    assert_eq!(proj.committed_turns().len(), 1);
    assert_eq!(proj.format_cost_label(), "$0.02");

    // B2a: Same-epoch snapshot clears prior committed_turns and turn_cost_uusd + #3 turn_id in provisional snapshot.
    proj.apply_snapshot_response(&ResponseResult::Snapshot {
        snapshot_seq: 10,
        stream_epoch: epoch.clone(),
        work_item_id: 1,
        turn_status: TurnLifecycleStatus::Active,
        active_head: None,
        visible_records: vec![VisibleRecord {
            id: 1,
            seq: 10,
            parent_id: None,
            turn_id: Some(2),
            payload: VisibleRecordKind::UserMessage {
                content: String::from("hi"),
            },
        }],
        in_flight: Some(InFlightTurn {
            turn_id: 9,
            text: String::from("draft"),
            reasoning: Some(String::from("plan")),
        }),
        parked: None,
    })
    .unwrap();
    assert!(proj.committed_turns().is_empty());
    assert_eq!(proj.format_cost_label(), "—");
    let snap_msg = encode_tau_messages_snapshot(&proj);
    assert!(
        snap_msg.contains(r#""turn_id":9"#) && snap_msg.contains(r#""provisional":true"#),
        "{snap_msg}"
    );

    // B2b: ControlApplied switching active_work_item_id clears prior visible_records and committed_turns.
    proj.apply_event(&ev(
        11,
        1,
        EventPayload::TurnDone {
            turn_id: 9,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    ))
    .unwrap();
    assert_eq!(proj.committed_turns().len(), 1);
    proj.apply_event(&ev(
        12,
        2,
        EventPayload::ControlApplied {
            command: ControlCommand::SessionSwitch {
                name: String::from("other"),
            },
            ok: true,
            active_session: String::from("other"),
            sessions: vec![String::from("other")],
            session_cards: vec![SessionCardCount {
                name: String::from("other"),
                cards: 0,
            }],
            summary: String::from("switched"),
            zone2_pct: None,
            reasoning_effort: None,
            active_work_item_id: 2,
        },
    ))
    .unwrap();
    assert!(proj.visible_records().is_empty());
    assert!(proj.committed_turns().is_empty());

    // B4: ToolCallCard.truncated and WorkflowProgress.steps serialization.
    let tc_frames = translate_hexcore_event_to_tau(
        &ev(
            13,
            2,
            EventPayload::ToolCallCard {
                turn_id: 3,
                running: false,
                call_id: String::from("c-1"),
                tool_name: String::from("shell_exec"),
                args_preview: String::from("{}"),
                exit_code: Some(0),
                duration_ms: Some(5),
                stdout_sha256: None,
                diff_preview: None,
                output_preview: String::from("out"),
                truncated: Some(ToolOutputTruncated {
                    spilled_ref: String::from("spill://9"),
                    omitted_bytes: 2048,
                }),
            },
        ),
        &proj,
    );
    assert!(
        tc_frames[0].contains(r#""truncated":{"spilled_ref":"spill://9","omitted_bytes":2048}"#),
        "{}",
        tc_frames[0]
    );

    let wf_frames = translate_hexcore_event_to_tau(
        &ev(
            14,
            2,
            EventPayload::WorkflowProgress {
                turn_id: 3,
                workflow: String::from("eng"),
                label: String::from("Verify"),
                completed_steps: 1,
                total_steps: 3,
                steps: vec![
                    WorkflowStepStatus {
                        label: String::from("Build"),
                        state: WorkflowStepState::Done,
                    },
                    WorkflowStepStatus {
                        label: String::from("Test"),
                        state: WorkflowStepState::Active,
                    },
                    WorkflowStepStatus {
                        label: String::from("Sign"),
                        state: WorkflowStepState::Queued,
                    },
                ],
            },
        ),
        &proj,
    );
    assert!(
        wf_frames[0].contains(
            r#""steps":[{"name":"Build","status":"done"},{"name":"Test","status":"active"},{"name":"Sign","status":"queued"}]"#
        ),
        "{}",
        wf_frames[0]
    );
}
