#![cfg(test)]

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use hexcore_protocol::json::Json;
use hexcore_protocol::{
    ApprovalPayload, ControlCommand, EventPayload, InFlightTurn, ResponseResult, SequencedEvent,
    SoftInterruptSource, StopReason, SubmissionKind, TurnDoneStatus, TurnLifecycleStatus,
    TurnStopReason, VisibleRecord, VisibleRecordKind, confirm_prompt_digest_hex,
};

use crate::{
    BoundedJsonlReader, JsonlError, ProjectionStepOutcome, StreamProjection, TauInbound,
    TauQueryKind, TranslatedTauRequest, encode_tau_error, encode_tau_messages_snapshot,
    encode_tau_ok, parse_tau_request, translate_hexcore_event_to_tau, translate_tau_request,
};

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
        parked: Some(parked_ev.clone()),
    })
    .unwrap();

    let tau_parked = translate_hexcore_event_to_tau(&parked_ev, &proj);
    assert_eq!(tau_parked.len(), 1);
    let parked_json = Json::parse(&tau_parked[0]).expect("valid approval_required JSON");
    assert_eq!(
        parked_json.field("type").and_then(Json::as_str),
        Some("approval_required")
    );
    assert_eq!(
        parked_json
            .field("canonical_args_json")
            .and_then(Json::as_str),
        Some(args)
    );
    let recomputed = confirm_prompt_digest_hex(
        parked_json.field("rule_id").and_then(Json::as_str).unwrap(),
        parked_json
            .field("tool_name")
            .and_then(Json::as_str)
            .unwrap(),
        parked_json
            .field("canonical_args_json")
            .and_then(Json::as_str)
            .unwrap(),
        parked_json
            .field("confirm_prompt")
            .and_then(Json::as_str)
            .unwrap(),
    );
    assert_eq!(
        Some(recomputed.as_str()),
        parked_json.field("digest").and_then(Json::as_str)
    );

    assert_eq!(proj.snapshot_seq(), 5);
    assert_eq!(proj.head_seq(), 5);
    assert_eq!(proj.active_work_item_id(), Some(2));
    assert_eq!(proj.provisional_text(), "working");
    assert_eq!(proj.provisional_reasoning(), "think");
    assert!(proj.parked().is_some_and(|p| p.digest_verified));

    let snap_msg = encode_tau_messages_snapshot(&proj);
    assert!(snap_msg.contains("working"));
    assert!(snap_msg.contains("think"));

    // ControlApplied switching work item clears parked and volatile state.
    proj.apply_event(&SequencedEvent {
        seq: 6,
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
    assert_eq!(proj.turn_status(), TurnLifecycleStatus::Idle);
}

#[test]
fn cost_formatting_and_tau_roundtrips() {
    let mut proj = StreamProjection::new();
    proj.on_hello("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 1, 0);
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
    let tau_si = translate_hexcore_event_to_tau(&si_ev, &proj);
    assert!(tau_si[0].contains("gw-phone"));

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

    assert_eq!(encode_tau_ok(), r#"{"type":"ok"}"#);
    assert!(encode_tau_error("bad").contains(r#""type":"error""#));

    let chat = parse_tau_request(r#"{"type":"chat","session_id":"1","text":"hi"}"#).unwrap();
    assert_eq!(
        translate_tau_request(&chat, None, "s2"),
        TranslatedTauRequest::Submit(SubmissionKind::NewTurn {
            text: String::from("hi"),
            workflow: None
        })
    );
    let cancel = parse_tau_request(r#"{"type":"cancel_chat","session_id":"1"}"#).unwrap();
    assert_eq!(
        translate_tau_request(&cancel, Some(4), "s2"),
        TranslatedTauRequest::Submit(SubmissionKind::AbortTurn { turn_id: 4 })
    );
    assert!(matches!(
        translate_tau_request(&cancel, None, "s2"),
        TranslatedTauRequest::Reject { .. }
    ));
    let get_msgs = parse_tau_request(r#"{"type":"get_messages","session_id":"1"}"#).unwrap();
    assert_eq!(
        translate_tau_request(&get_msgs, None, "s2"),
        TranslatedTauRequest::Query(TauQueryKind::GetMessages)
    );
    assert!(matches!(
        parse_tau_request(r#"{"type":"create_session"}"#),
        Ok(TauInbound::CreateSession)
    ));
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
