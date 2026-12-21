use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use hexcore_protocol::{EventPayload, decode_event, hex_encode_lower};

use crate::auth_store::hmac_sha256;
use crate::tests_mock::MockDaemon;
use crate::{
    GatewayConfig, GatewayError, MAX_SUN_PATH_BYTES, default_gateway_control_socket_path,
    list_devices_via_control, mint_pair_via_control, render_workspace_html,
    resolve_gateway_state_dir, revoke_device_via_control, spawn_gateway, validate_loopback_bind,
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(1);
        let base = if std::path::Path::new("/data/tmp").is_dir() {
            PathBuf::from("/data/tmp")
        } else {
            std::env::temp_dir()
        };
        let p = base.join(format!(
            "mgw-ut-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        if p.exists() {
            std::fs::remove_dir_all(&p).unwrap();
        }
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        if self.0.exists() && std::fs::remove_dir_all(&self.0).is_err() {
            eprintln!("cleanup failed for {}", self.0.display());
        }
    }
}

fn http_send(addr: SocketAddr, req: &str) -> (u16, String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    if s.shutdown(std::net::Shutdown::Write).is_err() {
        eprintln!("client shutdown write failed");
    }
    let mut raw = Vec::new();
    if s.read_to_end(&mut raw).is_err() && raw.is_empty() {
        return (0, String::new(), String::new());
    }
    let pos = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..pos]).into_owned();
    let status = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let body = String::from_utf8_lossy(&raw[pos + 4..]).into_owned();
    (status, head, body)
}

#[test]
fn hmac_paths_and_html_render_invariants() {
    let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
    assert_eq!(
        hex_encode_lower(&mac),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    let unspec = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 7420).to_string();
    assert!(matches!(
        validate_loopback_bind(&unspec),
        Err(GatewayError::NonLoopbackBind { .. })
    ));
    assert!(matches!(
        default_gateway_control_socket_path(None),
        Err(GatewayError::MissingRuntimeDir { .. })
    ));
    assert!(matches!(
        resolve_gateway_state_dir(None, None, None),
        Err(GatewayError::MissingStateDir)
    ));
    let unauth = render_workspace_html(false, None, None);
    assert!(unauth.contains("not paired"));
    assert!(!unauth.contains("data-passkey-enroll"));

    let snap = r#"{"snapshot_seq":5,"work_item_id":"1","turn_status":"parked","visible_records":[],"parked":{"seq":5,"turn_id":1,"reason_summary":"run cmd","approval":{"tool_name":"unknown_tool","digest":"abc"}}}"#;
    let authed = render_workspace_html(true, Some(snap), Some(1));
    assert!(authed.contains("Allow Session"));
    assert!(authed.contains("disabled aria-disabled=\"true\""));
    assert!(!authed.contains("enrollPasskey"));
}

#[test]
fn gateway_pairing_security_limits_sse_and_park_end_to_end() {
    let dir = TempDir::new("e2e");
    let d_sock = dir.0.join("d.sock");
    let daemon = MockDaemon::start(d_sock.clone(), true);
    let ctrl = dir.0.join("rt/gateway.sock");
    let state = dir.0.join("st");

    let mut cfg = GatewayConfig::new(d_sock, ctrl.clone(), state.clone());
    cfg.bind_addr = String::from("127.0.0.1:0");
    cfg.allow_hosts = vec![String::from("blade.tail1.ts.net")];
    cfg.public_origin = Some(String::from("https://blade.tail1.ts.net"));
    cfg.max_connections = 2;
    cfg.io_timeout = Duration::from_millis(120);
    let gw = spawn_gateway(cfg).unwrap();
    let addr = gw.bound_addr();

    assert_eq!(
        std::fs::metadata(state.join("gateway_hmac.key"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        http_send(addr, "GET / HTTP/1.1\r\nHost: evil.test\r\n\r\n").0,
        403
    );
    assert_eq!(
        http_send(
            addr,
            "GET /api/v1/snapshot HTTP/1.1\r\nHost: localhost\r\n\r\n"
        )
        .0,
        401
    );
    assert!(ctrl.as_os_str().len() < MAX_SUN_PATH_BYTES);

    let t = mint_pair_via_control(&ctrl, Some("https://blade.tail1.ts.net")).unwrap();
    let (st, hdrs, _) = http_send(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: blade.tail1.ts.net\r\n\r\n",
            t.ticket
        ),
    );
    assert_eq!(st, 302);
    assert!(hdrs.contains("Secure"));
    let cookie = hdrs
        .lines()
        .find(|l| l.starts_with("Set-Cookie:"))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("Set-Cookie:")
        .trim()
        .to_owned();
    assert_eq!(
        http_send(
            addr,
            &format!(
                "GET /pair?ticket={} HTTP/1.1\r\nHost: localhost\r\n\r\n",
                t.ticket
            )
        )
        .0,
        403
    );

    let mut sse = TcpStream::connect(addr).unwrap();
    sse.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    sse.write_all(
        format!("GET /api/v1/events?work_item_id=1&since_seq=0 HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie}\r\n\r\n").as_bytes(),
    ).unwrap();
    let steer = r#"{"request_id":"1","work_item_id":"1","kind":{"type":"steer","text":"hi"}}"#;
    assert_eq!(
        http_send(
            addr,
            &format!(
                "POST /api/v1/submit HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost:{}\r\nCookie: {cookie}\r\nContent-Length: {}\r\n\r\n{steer}",
                addr.port(),
                steer.len()
            )
        ).0,
        200
    );
    let mut r = BufReader::new(sse);
    let mut got = None;
    for _ in 0..64 {
        let mut l = String::new();
        let n = match r.read_line(&mut l) {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 {
            break;
        }
        if let Some(d) = l.strip_prefix("data: ")
            && d.contains("soft_interrupt")
        {
            got = Some(d.trim().to_owned());
            break;
        }
    }
    let ev = decode_event(&got.unwrap()).unwrap();
    assert!(matches!(ev.payload, EventPayload::SoftInterrupt { .. }));
    drop(r);
    thread::sleep(Duration::from_millis(40));
    assert!(!daemon.state.lock().unwrap().abort_seen);

    let big_body = "a".repeat(270 * 1024);
    assert_eq!(
        http_send(
            addr,
            &format!(
                "POST /api/v1/submit HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost:{}\r\nCookie: {cookie}\r\nContent-Length: {}\r\n\r\n{big_body}",
                addr.port(),
                big_body.len()
            )
        ).0,
        413
    );

    let devs = list_devices_via_control(&ctrl).unwrap();
    assert_eq!(devs.len(), 1);
    assert!(revoke_device_via_control(&ctrl, &devs[0].subject).unwrap());
    assert_eq!(
        http_send(
            addr,
            &format!(
                "GET /api/v1/snapshot HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie}\r\n\r\n"
            )
        )
        .0,
        401
    );

    // Unauthenticated `/` exposes the code-entry pairing form.
    let (gate_st, _, gate_body) = http_send(addr, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert_eq!(gate_st, 200);
    assert!(gate_body.contains("<form method=\"post\" action=\"/pair\""));

    // Short pairing code works via POST /pair (lowercase, no hyphen), and is single-use.
    let t2 = mint_pair_via_control(&ctrl, None).unwrap();
    assert_eq!(t2.pair_code.len(), 9);
    assert_eq!(&t2.pair_code[4..5], "-");
    let compact = t2.pair_code.replace('-', "").to_ascii_lowercase();
    let form = format!("code={compact}");
    let (pst, phdrs, _) = http_send(
        addr,
        &format!(
            "POST /pair HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        ),
    );
    assert_eq!(pst, 302);
    assert!(phdrs.contains("Set-Cookie: milieu_session="));
    let (replay_st, _, _) = http_send(
        addr,
        &format!(
            "POST /pair HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        ),
    );
    assert_eq!(replay_st, 403);
}

#[test]
fn pure_rust_qr_renders_pair_url_and_rejects_oversize() {
    let url = "https://fedora-blade.tail4d5631.ts.net/pair?ticket=0b0f3d8e478541744f09ed669be3fbfc";
    let qr = crate::render_terminal_qr(url).expect("83-byte pair URL fits in QR V5-L");
    let lines: Vec<&str> = qr.lines().collect();
    // Version 5 is 37x37 modules + 2 quiet zone on each side = 41 -> 21 half-block rows.
    assert_eq!(lines.len(), 21);
    assert!(lines[0].chars().count() == 41);
    assert!(lines.iter().all(|l| l.chars().count() == 41));
    assert!(qr.contains('▀') || qr.contains('▄') || qr.contains(' '));
    assert!(crate::render_terminal_qr(&"a".repeat(140)).is_none());
}
