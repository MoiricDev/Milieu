#![forbid(unsafe_code)]

//! M4.1 resource-bounds verifier suite: Slowloris timeout, 8 KiB / 256 KiB bounds,
//! and `max_connections` `503` rejection without stalling healthy clients.

mod gateway_support;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use gateway_support::{
    MockHexCoreDaemon, TempDirGuard, extract_session_cookie, read_http_reply, send_http,
};
use milieu_gateway::{GatewayConfig, mint_pair_via_control, spawn_gateway};

#[test]
fn slowloris_timeout_header_body_bounds_and_connection_cap_enforced() {
    let root = TempDirGuard::short("lim");
    let d_sock = root.path().join("d.sock");
    let daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = GatewayConfig::new(d_sock, ctrl_sock.clone(), state_dir);
    cfg.bind_addr = String::from("127.0.0.1:0");
    cfg.io_timeout = Duration::from_millis(120);
    cfg.max_connections = 2;
    let gw = spawn_gateway(cfg).expect("spawn gw");
    let addr = gw.bound_addr();

    // Slowloris partial header times out cleanly (408 or closed) without stalling.
    let mut slow = TcpStream::connect(addr).unwrap();
    slow.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    slow.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1")
        .unwrap();
    slow.flush().unwrap();
    let mut slow_buf = Vec::new();
    let _ = slow.read_to_end(&mut slow_buf);
    if !slow_buf.is_empty() {
        let head = String::from_utf8_lossy(&slow_buf);
        assert!(head.contains("408") || head.contains("400"), "{head}");
    }
    drop(slow);

    // Oversized header > 8 KiB rejected.
    let big_hdr = "X-Pad: a\r\n".repeat(1000);
    let hdr_over = send_http(
        addr,
        &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n{big_hdr}Connection: close\r\n\r\n"),
    );
    assert!(matches!(hdr_over.status, 400 | 431), "{}", hdr_over.status);

    // Pair first so oversize body & SSE cap tests run past auth checks.
    let pair = mint_pair_via_control(&ctrl_sock, None).unwrap();
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    let cookie = extract_session_cookie(&paired);

    // Oversized body > 256 KiB rejected strictly with 413.
    let big_body = "a".repeat(270 * 1024);
    let body_over = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{big_body}",
            addr.port(),
            big_body.len()
        ),
    );
    assert_eq!(body_over.status, 413, "{}", body_over.body_str());

    // Connection cap = 2: hold 2 SSE sockets open, 3rd gets 503 immediately.
    let open_sse = || {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(
            format!(
                "GET /api/v1/events?work_item_id=1&since_seq=0 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\n\r\n"
            )
            .as_bytes(),
        )
        .unwrap();
        s.flush().unwrap();
        s
    };
    let s1 = open_sse();
    let s2 = open_sse();
    std::thread::sleep(Duration::from_millis(50));

    let mut third = TcpStream::connect(addr).unwrap();
    third
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    third
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .unwrap();
    let third_reply = read_http_reply(&mut third);
    assert_eq!(third_reply.status, 503);

    // Drop held sockets and confirm healthy client succeeds immediately.
    drop(s1);
    drop(s2);
    std::thread::sleep(Duration::from_millis(50));
    let healthy = send_http(
        addr,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(healthy.status, 200);
    assert!(!daemon.state.lock().unwrap().abort_seen);
}
