//! Regression test for per-event Tau translation inside a single `poll_deltas` batch.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::thread;

use hexcore_protocol::{
    ApprovalPayload, ControlCommand, EventPayload, InFlightTurn, Lane, PROTOCOL_MAJOR,
    PROTOCOL_MINOR, RequestOp, ResponseResult, SequencedEvent, SessionInfo, SubmissionKind,
    TurnDoneStatus, TurnLifecycleStatus, TurnStopReason, confirm_prompt_digest_hex,
};

use super::{seq_ev, spawn_test_daemon, test_root};
use crate::{BridgeConfig, HexCoreBridge};

#[test]
fn retract_inside_single_poll_batch_does_not_leak_post_retract_text_delta() {
    let dir = test_root("retract");
    let sock = dir.join("retract.sock");
    let (stop, handle) = spawn_test_daemon(sock.clone(), |op| {
        let epoch = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        match op {
            RequestOp::Hello { .. } => ResponseResult::Hello {
                client_id: String::from("c-retract"),
                server_major: PROTOCOL_MAJOR,
                server_minor: PROTOCOL_MINOR,
                stream_epoch: String::from(epoch),
                server_caps: vec![String::from("soft_interrupt")],
                active_work_item_id: 1,
                head_seq: BTreeMap::from([(1u128, 0)]),
            },
            RequestOp::Snapshot { work_item_id } => ResponseResult::Snapshot {
                snapshot_seq: 0,
                stream_epoch: String::from(epoch),
                work_item_id,
                turn_status: TurnLifecycleStatus::Active,
                active_head: None,
                visible_records: Vec::new(),
                in_flight: Some(InFlightTurn {
                    turn_id: 10,
                    text: String::new(),
                    reasoning: None,
                }),
                parked: None,
            },
            RequestOp::PollDeltas { since_seq, .. } => {
                let events: Vec<SequencedEvent> = if since_seq == 0 {
                    vec![
                        seq_ev(
                            1,
                            EventPayload::TextDelta {
                                turn_id: 10,
                                delta: String::from("DRAFT"),
                            },
                        ),
                        seq_ev(
                            2,
                            EventPayload::Retract {
                                turn_id: 10,
                                to_seq: 0,
                            },
                        ),
                        seq_ev(
                            3,
                            EventPayload::TextDelta {
                                turn_id: 10,
                                delta: String::from("FINAL"),
                            },
                        ),
                        seq_ev(
                            4,
                            EventPayload::TurnDone {
                                turn_id: 10,
                                success: true,
                                stop_reason: TurnStopReason::Completed,
                                pending_soft_interrupts: 0,
                                status: TurnDoneStatus::Sealed,
                            },
                        ),
                    ]
                } else {
                    Vec::new()
                };
                ResponseResult::PollDeltasEvents {
                    head_seq: 4,
                    events,
                }
            }
            other => panic!("unexpected op: {other:?}"),
        }
    });

    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock,
            state_dir: Some(dir.join("state")),
            client_kind: String::from("test"),
        })
        .await
        .expect("connect");

        let (tau_client, tau_server) = UnixStream::pair().expect("pair");
        let client_thread = thread::spawn(move || {
            let mut reader = BufReader::new(tau_client);
            let mut lines = Vec::new();
            for _ in 0..4 {
                let mut line = String::new();
                reader.read_line(&mut line).expect("read tau frame");
                lines.push(line);
            }
            lines
        });
        bridge.serve_tau_stream(tau_server).await.expect("serve");
        let frames = client_thread.join().expect("join tau client");

        assert!(
            frames[0].contains(r#""type":"text_delta""#),
            "{}",
            frames[0]
        );
        assert!(frames[0].contains("DRAFT"), "{}", frames[0]);
        assert!(frames[1].contains(r#""type":"messages""#), "{}", frames[1]);
        assert!(
            !frames[1].contains("DRAFT") && !frames[1].contains("FINAL"),
            "Retract snapshot must not contain DRAFT or FINAL: {}",
            frames[1]
        );
        assert!(
            frames[2].contains(r#""type":"text_delta""#),
            "{}",
            frames[2]
        );
        assert!(frames[2].contains("FINAL"), "{}", frames[2]);
        assert!(frames[3].contains(r#""type":"turn_done""#), "{}", frames[3]);
    });

    stop.store(true, Ordering::Release);
    if let Err(_e) = handle.join() {}
    if let Err(_e) = std::fs::remove_dir_all(&dir) {}
}

#[test]
fn subscribe_get_messages_and_switch_session_emit_parked_approval_and_abort() {
    let dir = test_root("b1");
    let sock = dir.join("b1.sock");
    let seen_abort = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen_switch = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen_abort_bg = std::sync::Arc::clone(&seen_abort);
    let seen_switch_bg = std::sync::Arc::clone(&seen_switch);

    let (stop, handle) = spawn_test_daemon(sock.clone(), move |op| {
        let epoch = "cccccccccccccccccccccccccccccccc";
        let digest = confirm_prompt_digest_hex("r1", "edit_file", "{}", "Apply?");
        let parked_ev = seq_ev(
            5,
            EventPayload::TurnParked {
                turn_id: 22,
                reason_summary: String::from("confirm"),
                expires_ms: None,
                approval: ApprovalPayload {
                    tool_name: String::from("edit_file"),
                    rule_id: String::from("r1"),
                    canonical_args_json: String::from("{}"),
                    confirm_prompt: String::from("Apply?"),
                    target_path: None,
                    unified_diff: None,
                    command_preview: None,
                    digest,
                },
            },
        );
        match op {
            RequestOp::Hello { .. } => ResponseResult::Hello {
                client_id: String::from("c-b1"),
                server_major: PROTOCOL_MAJOR,
                server_minor: PROTOCOL_MINOR,
                stream_epoch: String::from(epoch),
                server_caps: vec![String::from("soft_interrupt")],
                active_work_item_id: 1,
                head_seq: BTreeMap::from([(1u128, 5)]),
            },
            RequestOp::Snapshot { work_item_id } => ResponseResult::Snapshot {
                snapshot_seq: 5,
                stream_epoch: String::from(epoch),
                work_item_id,
                turn_status: TurnLifecycleStatus::Parked,
                active_head: None,
                visible_records: Vec::new(),
                in_flight: Some(InFlightTurn {
                    turn_id: 22,
                    text: String::from("editing"),
                    reasoning: None,
                }),
                parked: Some(parked_ev),
            },
            RequestOp::ListSessions => ResponseResult::ListSessions {
                sessions: vec![SessionInfo {
                    work_item_id: 2,
                    name: String::from("s2"),
                    model_id: String::from("fake"),
                    active: false,
                    turn_status: TurnLifecycleStatus::Parked,
                    created_ms: 1,
                    last_activity_ms: 2,
                    parked_seq: Some(5),
                }],
            },
            RequestOp::Submit { submission } => {
                match submission.kind {
                    SubmissionKind::AbortTurn { turn_id: 22 } => {
                        seen_abort_bg.store(true, Ordering::Release);
                    }
                    SubmissionKind::Control {
                        command: ControlCommand::SessionSwitch { ref name },
                    } if name == "s2" => {
                        seen_switch_bg.store(true, Ordering::Release);
                    }
                    other => panic!("unexpected submission: {other:?}"),
                }
                ResponseResult::Submit {
                    request_id: submission.request_id,
                    accepted_seq: 6,
                    lane: Lane::Control,
                }
            }
            RequestOp::PollDeltas { .. } => ResponseResult::PollDeltasEvents {
                head_seq: 5,
                events: Vec::new(),
            },
            other => panic!("unexpected op: {other:?}"),
        }
    });

    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock,
            state_dir: Some(dir.join("state")),
            client_kind: String::from("test"),
        })
        .await
        .expect("connect");

        let sub = bridge
            .handle_tau_line(r#"{"type":"subscribe","session_id":"active"}"#)
            .await;
        assert_eq!(sub.len(), 3, "{sub:?}");
        assert!(sub[0].contains(r#""type":"ok""#), "{}", sub[0]);
        assert!(sub[1].contains(r#""type":"messages""#), "{}", sub[1]);
        assert!(sub[1].contains(r#""turn_id":22"#), "{}", sub[1]);
        assert!(
            sub[2].contains(r#""type":"approval_required""#),
            "{}",
            sub[2]
        );

        let msgs = bridge
            .handle_tau_line(r#"{"type":"get_messages","session_id":"active"}"#)
            .await;
        assert_eq!(msgs.len(), 2, "{msgs:?}");
        assert!(
            msgs[1].contains(r#""type":"approval_required""#),
            "{}",
            msgs[1]
        );

        let abort_out = bridge.handle_tau_line(r#"{"type":"abort"}"#).await;
        assert_eq!(abort_out, vec![r#"{"type":"ok"}"#]);
        assert!(seen_abort.load(Ordering::Acquire));

        let sw_out = bridge
            .handle_tau_line(r#"{"type":"switch_session","session_id":"2"}"#)
            .await;
        assert_eq!(sw_out.len(), 3, "{sw_out:?}");
        assert!(
            sw_out[2].contains(r#""type":"approval_required""#),
            "{}",
            sw_out[2]
        );
        assert_eq!(bridge.active_work_item_id(), 2);
        assert!(seen_switch.load(Ordering::Acquire));
    });

    stop.store(true, Ordering::Release);
    if let Err(_e) = handle.join() {}
    if let Err(_e) = std::fs::remove_dir_all(&dir) {}
}
