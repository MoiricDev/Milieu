//! Regression test for per-event Tau translation inside a single `poll_deltas` batch.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::atomic::Ordering;
use std::thread;

use hexcore_protocol::{
    EventPayload, PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestOp, ResponseResult, SequencedEvent,
    TurnDoneStatus, TurnLifecycleStatus, TurnStopReason,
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
                in_flight: None,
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
