#![cfg(test)]

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use hexcore_protocol::{
    ApprovalPayload, ControlCommand, EventPayload, InFlightTurn, ResponseResult, SequencedEvent,
    SoftInterruptSource, StopReason, ToolOutputTruncated, TurnDoneStatus, TurnLifecycleStatus,
    TurnStopReason, VisibleRecord, VisibleRecordKind, WorkflowStepState, WorkflowStepStatus,
    confirm_prompt_digest_hex,
};

use crate::{BoundedJsonlReader, JsonlError, ProjectionStepOutcome, StreamProjection};

#[test]
fn snapshot_and_control_switch_update_projection_cleanly() {
    let mut proj = StreamProjection::new();
    let args = r#"{"rel_path":"a.txt"}"#;
    let digest = confirm_prompt_digest_hex("rule-1", "edit_file", args, "Edit a.txt?");
    let parked_ev = SequencedEvent {
        seq: 5,
        work_item_id: 2,
        payload: EventPayload::TurnParked {
            turn_id: 9,
            reason_summary: String::from("confirm edit"),
            expires_ms: Some(99_000),
            approval: ApprovalPayload {
                tool_name: String::from("edit_file"),
                rule_id: String::from("rule-1"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from("Edit a.txt?"),
                target_path: Some(String::from("a.txt")),
                unified_diff: Some(String::from("+x")),
                command_preview: None,
                digest,
            },
        },
    };

    proj.apply_snapshot_response(&ResponseResult::Snapshot {
        snapshot_seq: 5,
        stream_epoch: String::from("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        work_item_id: 2,
        turn_status: TurnLifecycleStatus::Parked,
        active_head: Some(5),
        visible_records: vec![VisibleRecord {
            id: 1,
            seq: 1,
            parent_id: None,
            turn_id: Some(9),
            payload: VisibleRecordKind::UserMessage {
                content: String::from("hi"),
            },
        }],
        in_flight: Some(InFlightTurn {
            turn_id: 9,
            text: String::from("working"),
            reasoning: Some(String::from("think")),
        }),
        parked: Some(parked_ev),
    })
    .unwrap();

    assert_eq!(proj.snapshot_seq(), 5);
    assert_eq!(proj.head_seq(), 5);
    assert_eq!(proj.active_work_item_id(), Some(2));
    assert_eq!(proj.provisional_text(), "working");
    assert_eq!(proj.provisional_reasoning(), "think");
    assert!(proj.parked().is_some_and(|p| p.digest_verified));

    proj.apply_event(&SequencedEvent {
        seq: 6,
        work_item_id: 2,
        payload: EventPayload::TurnDone {
            turn_id: 9,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    })
    .unwrap();
    assert_eq!(proj.committed_turns().len(), 1);
    proj.apply_snapshot_response(&ResponseResult::Snapshot {
        snapshot_seq: 6,
        stream_epoch: String::from("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        work_item_id: 2,
        turn_status: TurnLifecycleStatus::Idle,
        active_head: None,
        visible_records: Vec::new(),
        in_flight: None,
        parked: None,
    })
    .unwrap();
    assert!(proj.committed_turns().is_empty());
    assert_eq!(proj.turn_cost_uusd(), None);

    proj.apply_event(&SequencedEvent {
        seq: 7,
        work_item_id: 2,
        payload: EventPayload::ControlApplied {
            ok: true,
            command: ControlCommand::SessionNew {
                name: String::from("s2"),
            },
            active_session: String::from("s2"),
            sessions: vec![String::from("default"), String::from("s2")],
            session_cards: Vec::new(),
            summary: String::from("switched"),
            zone2_pct: None,
            reasoning_effort: None,
            active_work_item_id: 3,
        },
    })
    .unwrap();
    assert_eq!(proj.active_work_item_id(), Some(3));
    assert!(proj.parked().is_none());
    assert!(proj.visible_records().is_empty());
    assert!(proj.committed_turns().is_empty());
    assert_eq!(proj.turn_status(), TurnLifecycleStatus::Idle);
}

#[test]
fn cost_formatting_soft_interrupt_and_workflow_events() {
    let mut proj = StreamProjection::new();
    proj.on_hello("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 1, 0);
    assert_eq!(proj.format_cost_label(), "—");

    proj.apply_event(&SequencedEvent {
        seq: 1,
        work_item_id: 1,
        payload: EventPayload::TurnStarted { turn_id: 4 },
    })
    .unwrap();
    proj.apply_event(&SequencedEvent {
        seq: 2,
        work_item_id: 1,
        payload: EventPayload::RuntimeTelemetry {
            turn_id: 4,
            total_tokens: 100,
            input_tokens: 80,
            cached_tokens: 20,
            output_tokens: 20,
            tokens_per_sec: 40,
            kv_z1_pct: 50,
            kv_z2_pct: 10,
            kv_z3_pct: 0,
            kv_total_pct: 20,
            zone2_ctx_pct: 5,
            turn_cost_uusd: Some(4250),
        },
    })
    .unwrap();
    assert_eq!(proj.format_cost_label(), "$0.0042");

    let si_ev = SequencedEvent {
        seq: 3,
        work_item_id: 1,
        payload: EventPayload::SoftInterrupt {
            source: SoftInterruptSource::UserSteer,
            client_id: Some(String::from("gw-phone")),
            note: String::from("steer"),
        },
    };
    let out = proj.apply_event(&si_ev).unwrap();
    assert!(matches!(
        out,
        ProjectionStepOutcome::SoftInterrupt {
            client_id: Some(_),
            ..
        }
    ));

    let stopped = SequencedEvent {
        seq: 4,
        work_item_id: 1,
        payload: EventPayload::TurnStopped {
            turn_id: 4,
            reason: StopReason::Aborted,
        },
    };
    proj.apply_event(&stopped).unwrap();
    let done = SequencedEvent {
        seq: 5,
        work_item_id: 1,
        payload: EventPayload::TurnDone {
            turn_id: 4,
            success: false,
            stop_reason: TurnStopReason::Aborted,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Interrupted,
        },
    };
    proj.apply_event(&done).unwrap();
    assert_eq!(proj.turn_status(), TurnLifecycleStatus::Interrupted);

    let wf_ev = SequencedEvent {
        seq: 6,
        work_item_id: 1,
        payload: EventPayload::WorkflowProgress {
            turn_id: 4,
            workflow: String::from("engineering"),
            label: String::from("Verify"),
            completed_steps: 1,
            total_steps: 3,
            steps: vec![
                WorkflowStepStatus {
                    label: String::from("Plan"),
                    state: WorkflowStepState::Done,
                },
                WorkflowStepStatus {
                    label: String::from("Patch"),
                    state: WorkflowStepState::Active,
                },
                WorkflowStepStatus {
                    label: String::from("Test"),
                    state: WorkflowStepState::Queued,
                },
            ],
        },
    };
    assert!(proj.apply_event(&wf_ev).is_ok());

    let tc_ev = SequencedEvent {
        seq: 7,
        work_item_id: 1,
        payload: EventPayload::ToolCallCard {
            turn_id: 4,
            running: false,
            call_id: String::from("c1"),
            tool_name: String::from("exec_command"),
            args_preview: String::from("{}"),
            exit_code: Some(0),
            duration_ms: Some(12),
            stdout_sha256: None,
            diff_preview: None,
            output_preview: String::from("head"),
            truncated: Some(ToolOutputTruncated {
                spilled_ref: String::from("spill/1"),
                omitted_bytes: 4096,
            }),
        },
    };
    assert!(proj.apply_event(&tc_ev).is_ok());
}

#[test]
fn bounded_jsonl_reader_handles_crlf_utf8_and_tail_mode() {
    let mut tail_reader = BoundedJsonlReader::new(64, true);
    assert_eq!(
        tail_reader
            .push_chunk(b"{\"a\":1}\r\n{\"partial\":")
            .unwrap(),
        vec![String::from("{\"a\":1}")]
    );
    assert_eq!(tail_reader.finish(), Ok(None));

    let mut utf8_reader = BoundedJsonlReader::new(64, false);
    assert_eq!(
        utf8_reader.push_chunk(b"\xff\xfe\n"),
        Err(JsonlError::InvalidUtf8)
    );
}
