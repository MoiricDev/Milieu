#![forbid(unsafe_code)]

//! Independent verifier suite for `milieu-bridge` (direct typed client) and `milieu_bridge::vcr`:
//! - `108`-byte `sun_path` validation error naming path and exact byte length.
//! - Direct typed `Steer`, `Retract`, `SoftInterrupt`, `list_sessions`, `switch_session`.
//! - Detach-leaves-turn-running and daemon restart (`kill -9` simulation) `seq` continuity.
//! - Full clean-room `milieu_bridge::vcr` conformance (`docs/specs/milieu-vcr.md`).

mod bridge_vcr_support;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hexcore_protocol::{
    ApprovalPayload, ControlCommand, EventPayload, SequencedEvent, SoftInterruptSource,
    SubmissionKind, TurnLifecycleStatus, confirm_prompt_digest_hex,
};
use milieu_bridge::vcr::{
    ArtifactKind, ByteLimit, CassetteKey, EscapedBytes, MAX_CASSETTE_BYTES, VcrConfig, VcrError,
    VcrMode, VcrStore, request_mismatch,
};
use milieu_bridge::{
    BridgeConfig, BridgeError, CursorState, HexCoreBridge, MAX_SUN_PATH_BYTES, XdgStateStore,
    next_request_id, validate_sun_path,
};
use serde::{Deserialize, Serialize};

use bridge_vcr_support::{
    MockDaemon, sample_initial_state, sample_restarted_state, short_test_root,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SampleCassette {
    id: u64,
    payload: EscapedBytes,
}

#[test]
fn sun_path_length_108_fails_with_path_and_byte_length() {
    let dir = short_test_root("sun");
    let mut path_str = dir.to_string_lossy().into_owned();
    path_str.push('/');
    let needed = MAX_SUN_PATH_BYTES.saturating_sub(path_str.len());
    path_str.push_str(&"s".repeat(needed));
    let exact_108 = PathBuf::from(&path_str);
    assert_eq!(exact_108.as_os_str().len(), 108);

    let err = validate_sun_path(&exact_108).unwrap_err();
    match &err {
        BridgeError::SocketPathTooLong { path, len } => {
            assert_eq!(path, &exact_108);
            assert_eq!(*len, 108);
        }
        other => panic!("expected SocketPathTooLong, got {other:?}"),
    }
    let msg = err.to_string();
    assert!(msg.contains("108"), "{msg}");
    assert!(msg.contains(&path_str), "{msg}");

    let err_connect = smol::block_on(HexCoreBridge::connect(BridgeConfig {
        socket_path: exact_108.clone(),
        state_dir: Some(dir.join("state")),
        client_kind: String::from("milieu-bridge-test"),
    }))
    .err()
    .expect("connect must reject 108-byte sun_path");
    assert!(matches!(
        err_connect,
        BridgeError::SocketPathTooLong { len: 108, .. }
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn typed_steer_retract_and_soft_interrupt_preserve_client_id() {
    let root = short_test_root("typed");
    let sock = root.join("daemon.sock");
    let state_dir = root.join("state");
    let epoch = "0123456789abcdef0123456789abcdef";
    let mock = MockDaemon::start(sock.clone(), sample_initial_state(epoch));

    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-bridge-test"),
        })
        .await
        .expect("connect bridge");

        let evs = bridge.poll_once(64, Some(100)).await.expect("poll_once");
        assert_eq!(evs.len(), 2);
        assert_eq!(bridge.projection().provisional_text(), "hello ");

        let _ = bridge
            .submit_kind(
                99,
                SubmissionKind::Steer {
                    text: String::from("keep it crisp"),
                },
            )
            .await
            .expect("submit steer");

        {
            let st = mock.state.lock().expect("lock");
            assert!(!st.abort_seen);
            assert!(st.recorded_submissions.iter().any(|s| {
                matches!(s, SubmissionKind::Steer { text } if text == "keep it crisp")
            }));
        }

        {
            let mut st = mock.state.lock().expect("lock");
            st.events.push(SequencedEvent {
                seq: 3,
                work_item_id: 1,
                payload: EventPayload::TextDelta {
                    turn_id: 10,
                    delta: String::from("RETRACTED"),
                },
            });
            st.events.push(SequencedEvent {
                seq: 4,
                work_item_id: 1,
                payload: EventPayload::Retract {
                    turn_id: 10,
                    to_seq: 2,
                },
            });
            st.events.push(SequencedEvent {
                seq: 5,
                work_item_id: 1,
                payload: EventPayload::SoftInterrupt {
                    source: SoftInterruptSource::UserSteer,
                    client_id: Some(String::from("gw-1")),
                    note: String::from("phone steer"),
                },
            });
        }

        let delta_evs = bridge.poll_once(64, Some(100)).await.expect("poll deltas");
        assert_eq!(delta_evs.len(), 3);
        assert_eq!(bridge.projection().provisional_text(), "hello ");
        assert!(matches!(
            &delta_evs[2].payload,
            EventPayload::SoftInterrupt {
                client_id: Some(cid),
                note,
                ..
            } if cid == "gw-1" && note == "phone steer"
        ));
    });

    mock.kill_and_drop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn detach_leaves_turn_running_and_restart_recovers_with_zero_gaps_or_dups() {
    let root = short_test_root("restart");
    let sock = root.join("daemon.sock");
    let state_dir = root.join("state");
    let epoch_1 = "11111111111111111111111111111111";
    let epoch_2 = "22222222222222222222222222222222";

    let mock1 = MockDaemon::start(sock.clone(), sample_initial_state(epoch_1));
    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-bridge-test"),
        })
        .await
        .expect("connect phase 1");
        let evs = bridge.poll_once(64, Some(100)).await.expect("poll phase 1");
        assert_eq!(evs.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2]);
        // Drop bridge (simulates detach): must NOT send abort_turn.
    });
    assert!(
        !mock1.state.lock().expect("lock").abort_seen,
        "detach must never emit abort_turn"
    );
    // Simulate kill -9 daemon restart with new stream_epoch and snapshot_seq = 2.
    mock1.kill_and_drop();

    let mock2 = MockDaemon::start(sock.clone(), sample_restarted_state(epoch_2));
    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-bridge-test"),
        })
        .await
        .expect("connect phase 2");
        assert_eq!(bridge.stream_epoch(), epoch_2);
        // After epoch change, connect/sync_snapshot establishes snapshot_seq = 2.
        bridge.sync_snapshot().await.expect("sync snapshot");
        assert_eq!(bridge.projection().snapshot_seq(), 2);

        let resumed = bridge.poll_once(64, Some(100)).await.expect("poll phase 2");
        let seqs: Vec<u64> = resumed.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![3, 4], "expected contiguous seqs after snapshot");
    });

    // Verify XdgStateStore cursor atomic persistence with 0700/0600 modes.
    let store = XdgStateStore::open_dir(state_dir.clone()).expect("open state dir");
    let dir_mode = fs::metadata(&state_dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    let cursor = CursorState {
        work_item_id: 1,
        stream_epoch: String::from(epoch_2),
        after_seq: 4,
    };
    store.save_cursor(&cursor).expect("save cursor");
    assert_eq!(store.load_cursor().expect("load cursor"), Some(cursor));

    mock2.kill_and_drop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn vcr_modes_env_keys_paths_limits_locks_and_escaped_bytes_conform() {
    // 1. Mode & env parsing (zero-panic, strict InvalidEnv/InvalidMode/MissingDir).
    assert_eq!(VcrConfig::from_env_values(None, None).unwrap(), None);
    assert_eq!(
        VcrConfig::from_env_values(Some(OsStr::new("  OFF ")), None).unwrap(),
        None
    );
    assert_eq!(
        VcrConfig::from_env_values(
            Some(OsStr::new("Record-If-Missing")),
            Some(OsStr::new("/tmp/vcr"))
        )
        .unwrap(),
        Some(VcrConfig {
            mode: VcrMode::RecordIfMissing,
            dir: PathBuf::from("/tmp/vcr"),
        })
    );
    assert_eq!(
        VcrConfig::from_env_values(
            Some(OsStr::new("replay-only")),
            Some(OsStr::new("/tmp/vcr"))
        )
        .unwrap(),
        Some(VcrConfig {
            mode: VcrMode::ReplayOnly,
            dir: PathBuf::from("/tmp/vcr"),
        })
    );
    assert!(matches!(
        VcrConfig::from_env_values(Some(OsStr::new("bogus")), Some(OsStr::new("/tmp/vcr"))),
        Err(VcrError::InvalidMode(_))
    ));
    assert!(matches!(
        VcrConfig::from_env_values(Some(OsStr::new("replay-only")), Some(OsStr::new("  "))),
        Err(VcrError::MissingDir)
    ));
    let bad_os = OsString::from_vec(vec![0xFF, 0xFE]);
    assert!(matches!(
        VcrConfig::from_env_values(Some(&bad_os), None),
        Err(VcrError::InvalidEnv)
    ));
    assert!(VcrConfig::from_env().is_ok());

    assert!(CassetteKey::parse("valid_key-01").is_ok());
    for bad_key in ["", "../escape", "a/b", "a\\b", "a.b", "a b", "k\n"] {
        assert!(
            matches!(CassetteKey::parse(bad_key), Err(VcrError::InvalidKey(_))),
            "expected InvalidKey for {bad_key:?}"
        );
    }
    assert!(ArtifactKind::parse("stdout-log").is_ok());
    for bad_kind in ["", "a_b", "a.b", "a/b", "kind 1"] {
        assert!(
            matches!(
                ArtifactKind::parse(bad_kind),
                Err(VcrError::InvalidArtifactKind(_))
            ),
            "expected InvalidArtifactKind for {bad_kind:?}"
        );
    }

    // 2. EscapedBytes lossless roundtrip.
    let raw = b"ok\\slash\x80\xFFend".to_vec();
    let eb = EscapedBytes(raw.clone());
    let encoded = eb.encode_str();
    assert_eq!(encoded, "ok\\\\slash\\uDC80\\uDCFFend");
    assert_eq!(EscapedBytes::decode_str(&encoded).unwrap().0, raw);
    let json = serde_json::to_string(&eb).unwrap();
    let back: EscapedBytes = serde_json::from_str(&json).unwrap();
    assert_eq!(back.0, raw);
    assert!(EscapedBytes::decode_str("\\uDC41").is_err());
    assert!(EscapedBytes::decode_str("\\uDCZZ").is_err());

    // 3. Redacted request_mismatch never leaks secrets.
    let key = CassetteKey::parse("auth_probe").unwrap();
    let err = request_mismatch(&key, b"Bearer SECRET_TOKEN_123", b"Bearer SECRET_TOKEN_456");
    let msg = err.to_string();
    assert!(msg.contains("<redacted payload>"), "{msg}");
    assert!(!msg.contains("SECRET_TOKEN_123"), "{msg}");
    assert!(!msg.contains("SECRET_TOKEN_456"), "{msg}");

    // 4. Store permissions, symlink & non-regular file confinement, ByteLimit, exclusive put_with_side.
    let root = short_test_root("vcr");
    let store_dir = root.join("cassettes");
    let store = VcrStore::open(&store_dir).expect("open store");
    assert_eq!(
        fs::metadata(&store_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );

    // Symlink target rejected as UnsafePath.
    let sym_key = CassetteKey::parse("symlink_case").unwrap();
    let outside = root.join("outside.json");
    fs::write(&outside, "{}").unwrap();
    symlink(&outside, store_dir.join("symlink_case.json")).unwrap();
    assert!(matches!(
        store.get::<SampleCassette>(&sym_key),
        Err(VcrError::UnsafePath(_))
    ));

    // Non-regular file (bound Unix socket) rejected as UnsafePath.
    let sock_key = CassetteKey::parse("socket_case").unwrap();
    let _sock_guard = UnixListener::bind(store_dir.join("socket_case.json")).unwrap();
    assert!(matches!(
        store.get::<SampleCassette>(&sock_key),
        Err(VcrError::UnsafePath(_))
    ));

    // NotFound returns Ok(None).
    let missing = CassetteKey::parse("missing_key").unwrap();
    assert_eq!(store.get::<SampleCassette>(&missing).unwrap(), None);

    // TooLarge (> MAX_CASSETTE_BYTES = 1 MiB).
    let big_key = CassetteKey::parse("oversize").unwrap();
    let big_payload = format!(
        "{{\"id\":1,\"payload\":\"{}\"}}",
        "x".repeat(MAX_CASSETTE_BYTES as usize + 1)
    );
    fs::write(store_dir.join("oversize.json"), big_payload).unwrap();
    assert!(matches!(
        store.get::<SampleCassette>(&big_key),
        Err(VcrError::TooLarge {
            limit: MAX_CASSETTE_BYTES,
            ..
        })
    ));
    let _ = ByteLimit(MAX_CASSETTE_BYTES);

    // put_with_side enforces max_side_bytes upfront before creating files.
    let k1 = CassetteKey::parse("cassette_1").unwrap();
    let kind = ArtifactKind::parse("side").unwrap();
    let val = SampleCassette {
        id: 42,
        payload: EscapedBytes(b"hello\xfe".to_vec()),
    };
    assert!(matches!(
        store.put_with_side(&k1, &kind, &val, &[1, 2, 3], 2),
        Err(VcrError::TooLarge { limit: 2, .. })
    ));
    assert!(!store_dir.join("cassette_1.bundle.lock").exists());

    // Valid put_with_side succeeds, sets 0600, and second put returns AlreadyExists leaving files intact.
    store
        .put_with_side(&k1, &kind, &val, b"side-bytes", 64)
        .expect("put_with_side");
    assert_eq!(
        fs::metadata(store_dir.join("cassette_1.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(store.get::<SampleCassette>(&k1).unwrap(), Some(val.clone()));
    assert_eq!(
        store.read_side(&k1, &kind, 64).unwrap(),
        Some(b"side-bytes".to_vec())
    );
    assert!(matches!(
        store.put_with_side(&k1, &kind, &val, b"other", 64),
        Err(VcrError::AlreadyExists(_))
    ));
    assert_eq!(
        store.read_side(&k1, &kind, 64).unwrap(),
        Some(b"side-bytes".to_vec())
    );

    // Also verify no leftover .stage files.
    for entry in fs::read_dir(&store_dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".stage."), "stale staging file: {name}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn live_hexcore_daemon_smoke_when_hexcore_bin_set() {
    let Some(hexcore_bin) = std::env::var_os("HEXCORE_BIN").filter(|v| !v.is_empty()) else {
        return;
    };
    let root = short_test_root("live");
    let runtime_dir = root.join("r");
    let state_dir = root.join("s");
    let home_dir = root.join("h");
    for d in [&runtime_dir, &state_dir, &home_dir] {
        fs::create_dir_all(d).unwrap();
    }
    fs::set_permissions(&runtime_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let sock_path = runtime_dir.join("hexcore/daemon.sock");
    assert!(sock_path.as_os_str().len() < 108);

    let spawn_daemon = || {
        let mut child = Command::new(&hexcore_bin)
            .args([
                "daemon",
                "--bind",
                "127.0.0.1:0",
                "--llm-fake",
                "--no-fabric",
                "--no-hierarchy",
            ])
            .env("XDG_RUNTIME_DIR", &runtime_dir)
            .env("HEXCORE_STATE_DIR", &state_dir)
            .env("HEXCORE_CONFIG_PATH", root.join("cfg.toml"))
            .env("HEXCORE_CREDENTIALS_PATH", root.join("creds.json"))
            .env("HEXCORE_AGENT_HOME", &home_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn HEXCORE_BIN daemon");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if UnixStream::connect(&sock_path).is_ok() {
                return child;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("timed out waiting for HEXCORE_BIN daemon socket");
    };

    let mut d1 = spawn_daemon();
    let epoch_1 = smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock_path.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-bridge-live"),
        })
        .await
        .expect("connect live daemon 1");
        bridge
            .submit_kind(
                9001,
                SubmissionKind::NewTurn {
                    text: String::from("Hello"),
                    workflow: None,
                },
            )
            .await
            .expect("submit turn");
        let _ = bridge.poll_once(64, Some(500)).await.expect("poll");
        bridge.stream_epoch().to_owned()
    });
    let _ = d1.kill();
    let _ = d1.wait();

    let mut d2 = spawn_daemon();
    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock_path.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-bridge-live"),
        })
        .await
        .expect("connect live daemon 2");
        assert_ne!(bridge.stream_epoch(), epoch_1);
        bridge.sync_snapshot().await.expect("sync snapshot");
        let _ = bridge.poll_once(64, Some(100)).await.expect("poll resumed");
    });
    let _ = d2.kill();
    let _ = d2.wait();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn regression_typed_park_switch_abort_and_reconnect_backoff() {
    let root = short_test_root("reg");
    let sock = root.join("daemon.sock");
    let state_dir = root.join("state");
    let epoch_1 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let args = r#"{"rel_path":"src/lib.rs"}"#;
    let prompt = "Allow write?";
    let digest = confirm_prompt_digest_hex("rule-write", "write_file", args, prompt);
    let parked_ev = SequencedEvent {
        seq: 5,
        work_item_id: 1,
        payload: EventPayload::TurnParked {
            turn_id: 10,
            reason_summary: String::from("parked write"),
            expires_ms: Some(1_900_000_000_000),
            approval: ApprovalPayload {
                rule_id: String::from("rule-write"),
                tool_name: String::from("write_file"),
                canonical_args_json: String::from(args),
                confirm_prompt: String::from(prompt),
                target_path: Some(String::from("src/lib.rs")),
                unified_diff: Some(String::from("+ok")),
                command_preview: None,
                digest,
            },
        },
    };

    let state = sample_initial_state(epoch_1);
    {
        let mut st = state.lock().unwrap();
        st.turn_status = TurnLifecycleStatus::Parked;
        st.snapshot_seq = 5;
        st.parked = Some(parked_ev);
        st.events.push(SequencedEvent {
            seq: 5,
            work_item_id: 1,
            payload: EventPayload::TurnStarted { turn_id: 10 },
        });
    }
    let mock1 = MockDaemon::start(sock.clone(), Arc::clone(&state));

    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-bridge-reg"),
        })
        .await
        .expect("connect pre-parked");
        assert!(bridge.projection().parked().is_some());

        let _ = bridge
            .submit_kind(101, SubmissionKind::AbortTurn { turn_id: 10 })
            .await
            .expect("abort");
        bridge.switch_session("1").await.expect("switch_session");
        assert!(bridge.projection().parked().is_some());
    });
    {
        let st = state.lock().unwrap();
        assert!(st.abort_seen);
        assert!(st.recorded_submissions.iter().any(|s| matches!(
            s,
            SubmissionKind::Control {
                command: ControlCommand::SessionSwitch { name }
            } if name == "1"
        )));
    }

    let mut bridge = smol::block_on(HexCoreBridge::connect(BridgeConfig {
        socket_path: sock.clone(),
        state_dir: Some(state_dir),
        client_kind: String::from("milieu-bridge-backoff"),
    }))
    .expect("connect before restart");
    mock1.kill_and_drop();

    let sock_delayed = sock.clone();
    let delayed_daemon = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(220));
        MockDaemon::start(
            sock_delayed,
            sample_restarted_state("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
        )
    });
    let reconnected = smol::block_on(async {
        bridge.poll_once(16, Some(10)).await?;
        bridge.sync_snapshot().await
    });
    let mock2 = delayed_daemon.join().unwrap();
    assert!(reconnected.is_ok(), "{reconnected:?}");
    assert_eq!(bridge.stream_epoch(), "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    mock2.kill_and_drop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cursor_json_resumes_same_epoch_without_duplicate_replay_and_ignores_stale_epoch() {
    let root = short_test_root("cursor");
    let sock = root.join("daemon.sock");
    let state_dir = root.join("state");
    let epoch_1 = "33333333333333333333333333333333";
    let state = sample_initial_state(epoch_1);
    let mock = MockDaemon::start(sock.clone(), Arc::clone(&state));

    smol::block_on(async {
        let mut bridge1 = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-cursor-1"),
        })
        .await
        .expect("connect 1");
        let first = bridge1.poll_once(64, Some(50)).await.expect("poll 1");
        assert_eq!(first.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2]);
    });

    // Add events 3 and 4 under the SAME stream_epoch while snapshot_seq stays 0.
    {
        let mut st = state.lock().unwrap();
        st.events.push(SequencedEvent {
            seq: 3,
            work_item_id: 1,
            payload: EventPayload::TextDelta {
                turn_id: 10,
                delta: String::from("resumed"),
            },
        });
        st.events.push(SequencedEvent {
            seq: 4,
            work_item_id: 1,
            payload: EventPayload::TurnDone {
                turn_id: 10,
                success: true,
                stop_reason: hexcore_protocol::TurnStopReason::Completed,
                pending_soft_interrupts: 0,
                status: hexcore_protocol::TurnDoneStatus::Sealed,
            },
        });
    }

    smol::block_on(async {
        let mut bridge2 = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-cursor-2"),
        })
        .await
        .expect("connect 2");
        assert_eq!(
            bridge2.projection().head_seq(),
            2,
            "same-epoch connect must load persisted cursor.json"
        );
        let second = bridge2.poll_once(64, Some(50)).await.expect("poll 2");
        assert_eq!(
            second.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![3, 4],
            "resumed bridge must not replay already-persisted seq 1..=2"
        );
    });

    // Change epoch: stale cursor must be ignored cleanly.
    {
        let mut st = state.lock().unwrap();
        st.stream_epoch = String::from("44444444444444444444444444444444");
    }
    smol::block_on(async {
        let bridge3 = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-cursor-3"),
        })
        .await
        .expect("connect 3");
        assert_eq!(
            bridge3.projection().head_seq(),
            0,
            "stale-epoch cursor.json must not override fresh snapshot_seq"
        );
    });

    mock.kill_and_drop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn vcr_records_and_replays_bridge_session_offline_without_daemon() {
    let root = short_test_root("vcr_e2e");
    let sock = root.join("daemon.sock");
    let vcr_dir = root.join("cassettes");
    let state_dir = root.join("state");
    let epoch = "55555555555555555555555555555555";
    let key = CassetteKey::parse("bridge_replay_session").expect("key");

    // Phase 1: Record from live mock daemon.
    let mock = MockDaemon::start(sock.clone(), sample_initial_state(epoch));
    smol::block_on(async {
        let mut rec_bridge = HexCoreBridge::connect_with_vcr(
            BridgeConfig {
                socket_path: sock.clone(),
                state_dir: Some(state_dir.clone()),
                client_kind: String::from("milieu-vcr-rec"),
            },
            VcrConfig {
                mode: VcrMode::RecordIfMissing,
                dir: vcr_dir.clone(),
            },
            key.clone(),
        )
        .await
        .expect("record connect");
        let evs = rec_bridge.poll_once(64, Some(50)).await.expect("rec poll");
        assert_eq!(evs.len(), 2);
        assert_eq!(rec_bridge.projection().provisional_text(), "hello ");
        rec_bridge.flush_vcr().expect("flush cassette");
    });
    mock.kill_and_drop();
    assert!(!sock.exists(), "daemon socket must be gone before replay");

    // Phase 2: Replay strictly offline with NO daemon and a non-existent socket path.
    let missing_sock = root.join("no_daemon_running.sock");
    smol::block_on(async {
        let mut replay_bridge = HexCoreBridge::connect_with_vcr(
            BridgeConfig {
                socket_path: missing_sock.clone(),
                state_dir: None,
                client_kind: String::from("milieu-vcr-replay"),
            },
            VcrConfig {
                mode: VcrMode::ReplayOnly,
                dir: vcr_dir.clone(),
            },
            key.clone(),
        )
        .await
        .expect("offline replay connect");
        assert_eq!(replay_bridge.stream_epoch(), epoch);
        let evs = replay_bridge
            .poll_once(32, Some(10))
            .await
            .expect("replay poll");
        assert_eq!(evs.len(), 2);
        assert_eq!(replay_bridge.projection().provisional_text(), "hello ");

        // Once cassette is exhausted, subsequent polls return empty cleanly (keeping TUI alive).
        let idle = replay_bridge
            .poll_once(32, Some(1))
            .await
            .expect("post-replay idle poll");
        assert!(idle.is_empty());

        // Unexpected non-poll op after exhaustion fails cleanly.
        let err = replay_bridge
            .list_sessions()
            .await
            .expect_err("exhausted non-poll op must fail");
        assert!(matches!(err, BridgeError::Protocol(_)), "{err:?}");
    });

    // Missing cassette in ReplayOnly fails cleanly without touching a socket.
    let missing_key = CassetteKey::parse("does_not_exist").expect("key");
    let missing_res = smol::block_on(HexCoreBridge::connect_with_vcr(
        BridgeConfig {
            socket_path: missing_sock,
            state_dir: None,
            client_kind: String::from("milieu-vcr-missing"),
        },
        VcrConfig {
            mode: VcrMode::ReplayOnly,
            dir: vcr_dir,
        },
        missing_key,
    ));
    assert!(missing_res.is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn epoch_seeded_request_ids_idle_reconnect_and_inactive_work_item_recovery() {
    let id1 = next_request_id();
    let id2 = next_request_id();
    assert!(
        id1 >= 1_000_000_000_000,
        "request_id must be epoch-seeded >= 1e12, got {id1}"
    );
    assert!(id2 > id1, "request_id must advance monotonically");

    let root = short_test_root("edge");
    let sock = root.join("daemon.sock");
    let state_dir = root.join("state");
    let epoch = "66666666666666666666666666666666";
    let state = sample_initial_state(epoch);
    let mock = MockDaemon::start(sock.clone(), Arc::clone(&state));

    smol::block_on(async {
        let mut bridge = HexCoreBridge::connect(BridgeConfig {
            socket_path: sock.clone(),
            state_dir: Some(state_dir.clone()),
            client_kind: String::from("milieu-edge"),
        })
        .await
        .expect("connect");

        // All wire envelope IDs sent by HexCoreBridge must be >= 1e12.
        {
            let st = state.lock().unwrap();
            assert!(!st.recorded_req_ids.is_empty());
            assert!(
                st.recorded_req_ids
                    .iter()
                    .all(|&id| id >= 1_000_000_000_000),
                "expected all req ids >= 1e12, got {:?}",
                st.recorded_req_ids
            );
        }

        // Simulate 300s idle socket close right before a command (`submit_kind`):
        // bridge must transparently reconnect and complete the submission!
        state.lock().unwrap().drop_next_request = true;
        let submit_id = u128::from(next_request_id());
        let (_seq, _lane) = bridge
            .submit_kind(
                submit_id,
                SubmissionKind::Steer {
                    text: String::from("after idle close"),
                },
            )
            .await
            .expect("submit_kind must recover from broken pipe / idle timeout");
        assert!(
            state
                .lock()
                .unwrap()
                .recorded_submissions
                .iter()
                .any(|s| matches!(s, SubmissionKind::Steer { text } if text == "after idle close"))
        );

        // Simulate another client switching the daemon to work_item 2 while bridge is on 1:
        // poll_once must handle WireErrorKind::InactiveWorkItem cleanly by switching & resyncing!
        {
            let mut st = state.lock().unwrap();
            st.active_work_item_id = 2;
            st.snapshot_seq = 0;
            st.events.push(SequencedEvent {
                seq: 1,
                work_item_id: 2,
                payload: EventPayload::TurnStarted { turn_id: 20 },
            });
            st.events.push(SequencedEvent {
                seq: 2,
                work_item_id: 2,
                payload: EventPayload::TextDelta {
                    turn_id: 20,
                    delta: String::from("from wid 2"),
                },
            });
        }
        let wid2_evs = bridge
            .poll_once(64, Some(50))
            .await
            .expect("poll_once must recover from InactiveWorkItem");
        assert_eq!(bridge.active_work_item_id(), 2);
        assert_eq!(wid2_evs.len(), 2);
        assert_eq!(bridge.projection().provisional_text(), "from wid 2");
    });

    mock.kill_and_drop();
    let _ = fs::remove_dir_all(&root);
}
