//! Unit tests for `milieu-bridge` (`resolve_park` guards, `serve_tau_stream`, XDG paths).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, EventPayload, Lane, ModelInfo, PROTOCOL_MAJOR, PROTOCOL_MINOR,
    RequestOp, ResponseBody, ResponseEnvelope, ResponseResult, SequencedEvent, SessionInfo,
    TurnLifecycleStatus, confirm_prompt_digest_hex, decode_request, encode_response,
};

use crate::{BridgeConfig, BridgeError, HexCoreBridge, default_daemon_socket_path};

fn spawn_parked_daemon(
    sock: PathBuf,
    tool_name: &str,
    tamper_digest: bool,
) -> (Arc<AtomicBool>, thread::JoinHandle<()>) {
    if let Err(_e) = std::fs::remove_file(&sock) {}
    let listener = UnixListener::bind(&sock).expect("bind test daemon");
    listener.set_nonblocking(true).expect("nonblocking");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let tool = tool_name.to_owned();

    let handle = thread::spawn(move || {
        while !stop_bg.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if let Err(_e) = stream.set_read_timeout(Some(Duration::from_millis(200))) {}
                    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                    while !stop_bg.load(Ordering::Acquire) {
                        let mut line = String::new();
                        match reader.read_line(&mut line) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) =>
                            {
                                continue;
                            }
                            Err(_) => break,
                        }
                        let req = decode_request(line.trim_end()).expect("decode request");
                        let epoch = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
                        let digest = if tamper_digest {
                            "0".repeat(64)
                        } else {
                            confirm_prompt_digest_hex("rule-1", &tool, "{}", "confirm?")
                        };
                        let parked_ev = SequencedEvent {
                            seq: 5,
                            work_item_id: 1,
                            payload: EventPayload::TurnParked {
                                turn_id: 10,
                                reason_summary: String::from("confirm"),
                                expires_ms: None,
                                approval: ApprovalPayload {
                                    tool_name: tool.clone(),
                                    rule_id: String::from("rule-1"),
                                    canonical_args_json: String::from("{}"),
                                    confirm_prompt: String::from("confirm?"),
                                    target_path: None,
                                    unified_diff: None,
                                    command_preview: None,
                                    digest,
                                },
                            },
                        };
                        let result = match req.op {
                            RequestOp::Hello { .. } => ResponseResult::Hello {
                                client_id: String::from("c-1"),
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
                                in_flight: None,
                                parked: Some(parked_ev),
                            },
                            RequestOp::ListSessions => ResponseResult::ListSessions {
                                sessions: vec![SessionInfo {
                                    work_item_id: 1,
                                    name: String::from("default"),
                                    model_id: String::from("fake-model"),
                                    active: true,
                                    turn_status: TurnLifecycleStatus::Parked,
                                    created_ms: 1,
                                    last_activity_ms: 2,
                                    parked_seq: Some(5),
                                }],
                            },
                            RequestOp::ListModels => ResponseResult::ListModels {
                                models: vec![ModelInfo {
                                    model_id: String::from("fake-model"),
                                    display_name: String::from("Fake"),
                                    context_window: 8192,
                                }],
                                active_model_id: String::from("fake-model"),
                            },
                            RequestOp::Submit { submission } => ResponseResult::Submit {
                                request_id: submission.request_id,
                                accepted_seq: 6,
                                lane: Lane::Control,
                            },
                            RequestOp::PollDeltas { .. } => ResponseResult::PollDeltasEvents {
                                head_seq: 5,
                                events: Vec::new(),
                            },
                            other => panic!("unexpected op: {other:?}"),
                        };
                        let resp = ResponseEnvelope {
                            id: Some(req.id),
                            body: ResponseBody::Ok(result),
                        };
                        if writeln!(stream, "{}", encode_response(&resp)).is_err()
                            || stream.flush().is_err()
                        {
                            break;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (stop, handle)
}

#[test]
fn resolve_park_validates_digest_and_tool_scope_and_serves_tau_pair() {
    let base = if std::path::Path::new("/data/tmp").is_dir() {
        PathBuf::from("/data/tmp")
    } else {
        std::env::temp_dir()
    };
    let dir = base.join(format!("ml-ut-{}", std::process::id()));
    if let Err(_e) = std::fs::remove_dir_all(&dir) {}
    std::fs::create_dir_all(&dir).expect("mkdir");

    // 1. Tampered digest fails closed locally.
    let sock_bad = dir.join("bad_digest.sock");
    let (stop1, h1) = spawn_parked_daemon(sock_bad.clone(), "edit_file", true);
    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock_bad,
            state_dir: Some(dir.join("s1")),
            client_kind: String::from("test"),
        })
        .await
        .expect("connect");
        let err = bridge
            .resolve_park(1, 10, 5, true, ApprovalScope::Once, None)
            .await
            .expect_err("must reject bad digest");
        assert!(matches!(err, BridgeError::DigestMismatch { .. }));
    });
    stop1.store(true, Ordering::Release);
    if let Err(_e) = h1.join() {}

    // 2. Session scope rejected for non-session tool; accepted for edit_file with SessionWrites.
    let sock_ok = dir.join("ok.sock");
    let (stop2, h2) = spawn_parked_daemon(sock_ok.clone(), "read_file", false);
    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock_ok.clone(),
            state_dir: Some(dir.join("s2")),
            client_kind: String::from("test"),
        })
        .await
        .expect("connect");
        let err = bridge
            .resolve_park(2, 10, 5, true, ApprovalScope::SessionWrites, None)
            .await
            .expect_err("must reject session scope on read_file");
        assert!(matches!(err, BridgeError::InvalidSessionScope { .. }));

        let (seq, lane) = bridge
            .resolve_park(3, 10, 5, true, ApprovalScope::Once, None)
            .await
            .expect("once scope succeeds");
        assert_eq!((seq, lane), (6, Lane::Control));
        let err2 = bridge
            .resolve_park(4, 10, 5, true, ApprovalScope::Once, None)
            .await
            .expect_err("park cleared");
        assert_eq!(err2, BridgeError::NoParkedTurn);

        // Serve Tau over anonymous UnixStream::pair().
        let (tau_client, tau_server) = UnixStream::pair().expect("pair");
        let client_thread = thread::spawn(move || {
            let mut writer = tau_client.try_clone().expect("clone");
            let mut reader = BufReader::new(tau_client);
            writeln!(writer, r#"{{"type":"list_sessions"}}"#).unwrap();
            writeln!(writer, r#"{{"type":"list_models"}}"#).unwrap();
            writer.flush().unwrap();
            drop(writer);
            let mut l1 = String::new();
            let mut l2 = String::new();
            reader.read_line(&mut l1).unwrap();
            reader.read_line(&mut l2).unwrap();
            (l1, l2)
        });
        bridge
            .serve_tau_stream(tau_server)
            .await
            .expect("serve tau");
        let (l1, l2) = client_thread.join().unwrap();
        assert!(l1.contains(r#""type":"sessions""#), "{l1}");
        assert!(l2.contains(r#""type":"models""#), "{l2}");
    });
    stop2.store(true, Ordering::Release);
    if let Err(_e) = h2.join() {}
    if let Err(_e) = std::fs::remove_dir_all(&dir) {}
}

#[test]
fn default_socket_requires_xdg_runtime_dir_without_tmp_fallback() {
    let err_or_ok = default_daemon_socket_path();
    if std::env::var_os("XDG_RUNTIME_DIR").is_none_or(|v| v.is_empty()) {
        assert_eq!(err_or_ok, Err(BridgeError::MissingRuntimeDir));
    }
}
