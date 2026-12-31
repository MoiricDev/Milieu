#![forbid(unsafe_code)]

//! M4.1 concurrent park single-winner & SSE/TUI `SoftInterrupt{client_id}` verifier suite.

mod gateway_support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use gateway_support::{MockHexCoreDaemon, TempDirGuard, extract_session_cookie, send_http};
use hexcore_protocol::{
    PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestEnvelope, RequestOp, ResponseBody, Submission,
    SubmissionKind, WireErrorKind, confirm_prompt_digest_hex, decode_event, decode_response,
    encode_request,
};
use milieu_core::StreamProjection;
use milieu_gateway::{GatewayConfig, mint_pair_via_control, spawn_gateway};

#[test]
fn concurrent_two_client_park_approval_has_exact_single_winner() {
    let root = TempDirGuard::short("race");
    let d_sock = root.path().join("d.sock");
    let daemon = MockHexCoreDaemon::start(d_sock.clone(), true);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock.clone(), ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    let pair = mint_pair_via_control(&ctrl_sock, None).unwrap();
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let cookie = extract_session_cookie(&paired);

    let digest = confirm_prompt_digest_hex(
        "rule-fs",
        "patch_apply",
        r#"{"path":"src/lib.rs"}"#,
        "Apply edit to src/lib.rs?",
    );
    let sub_body = serde_json::json!({
        "request_id": "901",
        "work_item_id": "1",
        "kind": {
            "type": "resolve_park",
            "turn_id": 1,
            "expected_seq": 5,
            "approved": true,
            "approved_digest": digest,
            "scope": "once"
        }
    })
    .to_string();

    let barrier = Arc::new(Barrier::new(2));
    let b1 = Arc::clone(&barrier);
    let cookie_c = cookie.clone();
    let t_gw = std::thread::spawn(move || {
        b1.wait();
        let reply = send_http(
            addr,
            &format!(
                "POST /api/v1/submit HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie_c}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sub_body}",
                addr.port(),
                sub_body.len()
            ),
        );
        (reply.status, reply.body_str())
    });

    let b2 = Arc::clone(&barrier);
    let d_sock_c = d_sock.clone();
    let t_uds = std::thread::spawn(move || {
        let mut uds = UnixStream::connect(&d_sock_c).expect("connect direct UDS client");
        let mut reader = BufReader::new(uds.try_clone().unwrap());
        let hello = encode_request(&RequestEnvelope {
            id: 1,
            op: RequestOp::Hello {
                client_kind: String::from("milieu-tui"),
                major: PROTOCOL_MAJOR,
                minor: PROTOCOL_MINOR,
                caps: Vec::new(),
            },
        });
        writeln!(uds, "{hello}").unwrap();
        uds.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();

        let digest_hex = confirm_prompt_digest_hex(
            "rule-fs",
            "patch_apply",
            r#"{"path":"src/lib.rs"}"#,
            "Apply edit to src/lib.rs?",
        );
        let sub = encode_request(&RequestEnvelope {
            id: 2,
            op: RequestOp::Submit {
                submission: Submission {
                    request_id: 902,
                    work_item_id: 1,
                    kind: SubmissionKind::ResolvePark {
                        turn_id: 1,
                        expected_seq: 5,
                        approved: true,
                        approved_digest: Some(digest_hex),
                        scope: Some(hexcore_protocol::ApprovalScope::Once),
                        note: None,
                    },
                },
            },
        });

        b2.wait();
        writeln!(uds, "{sub}").unwrap();
        uds.flush().unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        decode_response(line.trim_end()).unwrap()
    });

    let (gw_status, gw_body) = t_gw.join().unwrap();
    let uds_resp = t_uds.join().unwrap();

    let uds_won = matches!(uds_resp.body, ResponseBody::Ok(_));
    let gw_won = gw_status == 200;
    assert_ne!(
        gw_won, uds_won,
        "exactly one client must win expected_seq=5 (gw=({gw_status}, {gw_body}), uds={uds_resp:?})"
    );
    if !gw_won {
        assert_eq!(gw_status, 409, "gateway loser must receive 409: {gw_body}");
        assert!(
            gw_body.contains("not_parked") || gw_body.contains("stale_park"),
            "{gw_body}"
        );
    } else {
        match uds_resp.body {
            ResponseBody::Err(e) => assert!(matches!(
                e.kind,
                WireErrorKind::NotParked | WireErrorKind::StalePark { .. }
            )),
            other => panic!("expected UDS loser NotParked/StalePark, got {other:?}"),
        }
    }

    let st = daemon.state.lock().unwrap();
    assert_eq!(st.resolve_winners.len(), 1);
}

#[test]
fn gateway_steer_forwards_client_id_and_surfaces_soft_interrupt_in_sse() {
    let root = TempDirGuard::short("sse");
    let d_sock = root.path().join("d.sock");
    let daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();
    let gw_client_id = gw.daemon_client_id().to_string();
    assert!(!gw_client_id.is_empty());

    let pair = mint_pair_via_control(&ctrl_sock, None).unwrap();
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    let cookie = extract_session_cookie(&paired);

    // Open SSE stream before sending steer.
    let mut sse = TcpStream::connect(addr).unwrap();
    sse.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    sse.write_all(
        format!(
            "GET /api/v1/events?work_item_id=1&since_seq=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\n\r\n"
        )
        .as_bytes(),
    )
    .unwrap();
    sse.flush().unwrap();

    let steer_body = serde_json::json!({
        "request_id": "77",
        "work_item_id": "1",
        "kind": { "type": "steer", "text": "check diff first" }
    })
    .to_string();
    let steer_resp = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{steer_body}",
            addr.port(),
            steer_body.len()
        ),
    );
    assert_eq!(steer_resp.status, 200, "{}", steer_resp.body_str());

    let mut reader = BufReader::new(sse);
    let mut current_event = String::new();
    let mut data_line = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if let Some(ev_name) = line.strip_prefix("event: ") {
            current_event = ev_name.trim().to_string();
        } else if let Some(payload) = line.strip_prefix("data: ")
            && current_event == "surface"
        {
            data_line = Some(payload.trim().to_string());
            break;
        }
    }
    let event_json = data_line.expect("expected SoftInterrupt SSE data line");
    let ev = decode_event(&event_json).expect("decode SequencedEvent SSE");
    let mut proj = StreamProjection::new();
    proj.on_hello("0123456789abcdef0123456789abcdef", 1);
    let _ = proj.apply_event(&ev).expect("apply soft interrupt");
    assert!(matches!(
        &ev.payload,
        hexcore_protocol::EventPayload::SoftInterrupt {
            client_id: Some(cid),
            note,
            ..
        } if cid == &gw_client_id && note == "check diff first"
    ));

    // Closing SSE connection must NEVER cancel daemon turns.
    drop(reader);
    std::thread::sleep(Duration::from_millis(60));
    let st = daemon.state.lock().unwrap();
    assert!(!st.abort_seen, "closing SSE must never send AbortTurn");
    assert_eq!(st.steers.len(), 1);
    assert_eq!(st.steers[0].0, gw_client_id);
}
