#![forbid(unsafe_code)]

//! Independent M4.1 security & functional verifier suite for `milieu-gateway`.

mod gateway_support;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use gateway_support::{MockHexCoreDaemon, TempDirGuard, extract_session_cookie, send_http};
use milieu_gateway::{
    GatewayConfig, GatewayError, MAX_SUN_PATH_BYTES, default_gateway_control_socket_path,
    list_devices_via_control, mint_pair_via_control, resolve_gateway_state_dir,
    revoke_device_via_control, spawn_gateway, validate_loopback_bind,
};

fn base_cfg(root: &Path, daemon_sock: &Path, ctrl_sock: &Path, state_dir: &Path) -> GatewayConfig {
    let mut cfg = GatewayConfig::new(
        daemon_sock.to_path_buf(),
        ctrl_sock.to_path_buf(),
        state_dir.to_path_buf(),
    );
    cfg.bind_addr = String::from("127.0.0.1:0");
    let _ = root;
    cfg
}

#[test]
fn non_loopback_bind_and_path_hygiene_fail_closed() {
    assert!(matches!(
        validate_loopback_bind("192.0.2.10:7420"),
        Err(GatewayError::NonLoopbackBind { .. })
    ));
    let v4_unspec = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 7420).to_string();
    assert!(matches!(
        validate_loopback_bind(&v4_unspec),
        Err(GatewayError::NonLoopbackBind { .. })
    ));
    let v6_unspec = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 7420).to_string();
    assert!(matches!(
        validate_loopback_bind(&v6_unspec),
        Err(GatewayError::NonLoopbackBind { .. })
    ));
    assert!(matches!(
        validate_loopback_bind("example.com:7420"),
        Err(GatewayError::NonLoopbackBind { .. })
    ));
    assert!(validate_loopback_bind("127.0.0.1:0").is_ok());

    assert!(matches!(
        default_gateway_control_socket_path(None),
        Err(GatewayError::MissingRuntimeDir { .. })
    ));
    assert!(matches!(
        resolve_gateway_state_dir(None, None, None),
        Err(GatewayError::MissingStateDir)
    ));

    let root = TempDirGuard::short("paths");
    let long_sock = root.path().join("x".repeat(MAX_SUN_PATH_BYTES));
    assert!(matches!(
        spawn_gateway(GatewayConfig::new(
            root.path().join("d.sock"),
            long_sock,
            root.path().join("st"),
        )),
        Err(GatewayError::SocketPathTooLong { .. })
    ));

    let mut bad_bind = GatewayConfig::new(
        root.path().join("d.sock"),
        root.path().join("ctrl/gateway.sock"),
        root.path().join("st"),
    );
    bad_bind.bind_addr = String::from("192.0.2.10:7420");
    assert!(matches!(
        spawn_gateway(bad_bind),
        Err(GatewayError::NonLoopbackBind { .. })
    ));
}

#[test]
fn host_origin_allowlists_csp_headers_and_zero_passkey_surface() {
    let root = TempDirGuard::short("hdr");
    let d_sock = root.path().join("d.sock");
    let daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = base_cfg(root.path(), &d_sock, &ctrl_sock, &state_dir);
    cfg.allow_hosts = vec![String::from("milieu.stage.mosoti.dev")];
    cfg.public_origin = Some(String::from("https://milieu.stage.mosoti.dev"));
    let gw = spawn_gateway(cfg).expect("spawn gateway");
    let addr = gw.bound_addr();

    // Control socket directory (0700) and socket (0600) permissions.
    let dir_mode = std::fs::metadata(ctrl_sock.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let sock_mode = std::fs::metadata(&ctrl_sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(sock_mode, 0o600);

    // DNS rebinding: foreign Host -> 403 Forbidden.
    let evil_host = send_http(
        addr,
        "GET / HTTP/1.1\r\nHost: evil.attacker.example\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(evil_host.status, 403);

    // Missing Host or duplicate Host -> 403 Forbidden.
    let no_host = send_http(addr, "GET / HTTP/1.1\r\nConnection: close\r\n\r\n");
    assert_eq!(no_host.status, 403);
    let dup_host = send_http(
        addr,
        "GET / HTTP/1.1\r\nHost: localhost\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(dup_host.status, 403);

    // Retired Tailscale *.ts.net Host -> 403 Forbidden unless explicitly configured.
    let retired_ts = send_http(
        addr,
        "GET / HTTP/1.1\r\nHost: blade.tail1234.ts.net\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(retired_ts.status, 403);

    // Configured Nomos stage Host accepted + strict CSP/security headers + zero passkey surface.
    let root_resp = send_http(
        addr,
        "GET / HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(root_resp.status, 200);
    let csp = root_resp.header("Content-Security-Policy").expect("CSP");
    assert!(csp.contains("default-src 'none'"));
    assert!(csp.contains("script-src 'self'"));
    assert!(!csp.contains("'unsafe-inline'"));
    assert_eq!(root_resp.header("X-Content-Type-Options"), Some("nosniff"));
    assert_eq!(root_resp.header("Referrer-Policy"), Some("same-origin"));
    assert_eq!(root_resp.header("Cache-Control"), Some("no-store"));

    for path in ["/", "/app.js", "/ui_machine.js", "/theme.js"] {
        let r = send_http(
            addr,
            &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        );
        assert_eq!(r.status, 200, "path {path}");
        let body = r.body_str();
        for forbidden in [
            "data-passkey-enroll",
            "enrollPasskey",
            "signWarrantHeader",
            "X-HexCore-Warrant",
        ] {
            assert!(!body.contains(forbidden), "{path} leaked `{forbidden}`");
        }
    }

    // Purged legacy Pocket Deck routes MUST return 404.
    for gone in ["/pocket", "/pocket.js"] {
        let r = send_http(
            addr,
            &format!("GET {gone} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        );
        assert_eq!(r.status, 404, "legacy route {gone} must be purged");
    }

    // Legacy passkey/device HTTP endpoints MUST NOT exist.
    for (m, p) in [
        ("POST", "/api/v1/passkey/register"),
        ("POST", "/api/v1/warrant/challenge"),
        ("GET", "/api/v1/devices"),
        ("POST", "/api/v1/devices/revoke"),
    ] {
        let r = send_http(
            addr,
            &format!(
                "{m} {p} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        );
        assert!(matches!(r.status, 404 | 405), "{m} {p} -> {}", r.status);
    }

    // Unauthenticated API calls fail closed with 401.
    let unauth_snap = send_http(
        addr,
        "GET /api/v1/snapshot?work_item_id=1 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(unauth_snap.status, 401);

    // Pair over HTTPS public_origin -> Secure HttpOnly SameSite=Lax Max-Age=2592000 cookie; test CSRF Origin.
    let pair = mint_pair_via_control(&ctrl_sock, Some("https://milieu.stage.mosoti.dev")).unwrap();
    let paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nConnection: close\r\n\r\n",
            pair.ticket
        ),
    );
    assert_eq!(paired.status, 302);
    let set_cookie = paired.header("Set-Cookie").unwrap();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Max-Age=2592000"));
    assert!(set_cookie.contains("Secure"));
    let cookie = extract_session_cookie(&paired);

    // Already-authenticated GET /pair?ticket=old short-circuits cleanly to 302 /.
    let already_paired = send_http(
        addr,
        &format!(
            "GET /pair?ticket=stale-old-ticket HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(already_paired.status, 302);
    assert_eq!(already_paired.header("Location"), Some("/"));

    // Prefetch-safe GET /?code=ABCD-EFGH prefills pairing gate without consuming the code,
    // and rendered HTML contains zero inline `style=` attributes.
    let p2 = mint_pair_via_control(&ctrl_sock, Some("https://milieu.stage.mosoti.dev")).unwrap();
    assert!(p2.pair_url.contains("/?code="), "{}", p2.pair_url);
    let prefill = send_http(
        addr,
        &format!(
            "GET /?code={} HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nAccept: text/html\r\nConnection: close\r\n\r\n",
            p2.pair_code
        ),
    );
    assert_eq!(prefill.status, 200);
    let prefill_html = prefill.body_str();
    assert!(prefill_html.contains(&p2.pair_code), "{prefill_html}");
    assert!(!prefill_html.contains("style=\""), "{prefill_html}");

    // POST /pair with '+'-encoded space still consumes the code cleanly.
    let plus_code = p2.pair_code.replace('-', "+");
    let form_body = format!("code={plus_code}");
    let post_ok = send_http(
        addr,
        &format!(
            "POST /pair HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nOrigin: https://milieu.stage.mosoti.dev\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form_body}",
            form_body.len()
        ),
    );
    assert_eq!(post_ok.status, 302, "{}", post_ok.body_str());

    // Authenticated workspace HTML also has zero inline `style=` attributes.
    let authed_html = send_http(
        addr,
        &format!(
            "GET / HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(authed_html.status, 200);
    assert!(!authed_html.body_str().contains("style=\""));

    // Cross-origin and null-Origin POST -> 403 Forbidden; matching public-origin POST (with or without default :443) -> 200 OK.
    let body = r#"{"request_id":"1","work_item_id":"1","kind":{"type":"steer","text":"hi"}}"#;
    let bad_origin = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: localhost\r\nOrigin: https://evil.example\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert_eq!(bad_origin.status, 403);

    let null_origin = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nOrigin: null\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert_eq!(null_origin.status, 403);

    let ok_origin = send_http(
        addr,
        &format!(
            "POST /api/v1/submit HTTP/1.1\r\nHost: milieu.stage.mosoti.dev\r\nOrigin: https://milieu.stage.mosoti.dev:443\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert_eq!(ok_origin.status, 200);
    assert_eq!(daemon.state.lock().unwrap().steers.len(), 1);
}

#[test]
fn single_use_ticket_expiry_restart_replay_and_device_revocation() {
    let root = TempDirGuard::short("pair");
    let d_sock = root.path().join("d.sock");
    let _daemon = MockHexCoreDaemon::start(d_sock.clone(), false);
    let ctrl_sock = root.path().join("rt/gateway.sock");
    let state_dir = root.path().join("state");

    let mut cfg = base_cfg(root.path(), &d_sock, &ctrl_sock, &state_dir);
    cfg.ticket_ttl = Duration::from_millis(80);
    let mut gw1 = spawn_gateway(cfg).expect("spawn gw1");
    let addr1 = gw1.bound_addr();

    // Ticket replay rejected.
    let t1 = mint_pair_via_control(&ctrl_sock, None).unwrap();
    let first = send_http(
        addr1,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            t1.ticket
        ),
    );
    assert_eq!(first.status, 302);
    let cookie = extract_session_cookie(&first);
    let replay = send_http(
        addr1,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            t1.ticket
        ),
    );
    assert_eq!(replay.status, 403);

    // Expired ticket rejected.
    let t_exp = mint_pair_via_control(&ctrl_sock, None).unwrap();
    std::thread::sleep(Duration::from_millis(120));
    let expired = send_http(
        addr1,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            t_exp.ticket
        ),
    );
    assert_eq!(expired.status, 403);

    // Mint unused ticket before restart, then restart gateway -> ticket MUST fail across restart.
    let t_pre_restart = mint_pair_via_control(&ctrl_sock, None).unwrap();
    let devices_before = list_devices_via_control(&ctrl_sock).unwrap();
    assert_eq!(devices_before.len(), 1);
    assert!(
        devices_before[0].label.starts_with("Milieu Device #"),
        "default device label must use Milieu branding, got `{}`",
        devices_before[0].label
    );
    let subject = devices_before[0].subject.clone();

    gw1.shutdown();
    drop(gw1);

    let ctrl_sock2 = root.path().join("rt/gateway2.sock");
    let gw2 =
        spawn_gateway(base_cfg(root.path(), &d_sock, &ctrl_sock2, &state_dir)).expect("spawn gw2");
    let addr2 = gw2.bound_addr();

    let cross_boot = send_http(
        addr2,
        &format!(
            "GET /pair?ticket={} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            t_pre_restart.ticket
        ),
    );
    assert_eq!(cross_boot.status, 403);

    // Previously paired device cookie still works after restart until revoked.
    let snap_ok = send_http(
        addr2,
        &format!(
            "GET /api/v1/snapshot?work_item_id=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(snap_ok.status, 200);

    assert!(revoke_device_via_control(&ctrl_sock2, &subject).unwrap());
    assert!(list_devices_via_control(&ctrl_sock2).unwrap().is_empty());
    let after_revoke = send_http(
        addr2,
        &format!(
            "GET /api/v1/snapshot?work_item_id=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(after_revoke.status, 401);

    // HTML error recovery on Accept: text/html, and 429 lockout after 5 total failed exchanges
    // (1 cross-boot failure above + 4 bad POSTs = 5; next attempt must return 429).
    for _ in 0..4 {
        let bad = send_http(
            addr2,
            "POST /pair HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/html\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 14\r\nConnection: close\r\n\r\ncode=ZZZZ-ZZZZ",
        );
        assert_eq!(bad.status, 403);
        assert!(bad.body_str().contains("banner-err"), "{}", bad.body_str());
    }
    let locked = send_http(
        addr2,
        "POST /pair HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/html\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: 14\r\nConnection: close\r\n\r\ncode=ZZZZ-ZZZZ",
    );
    assert_eq!(locked.status, 429, "{}", locked.body_str());
    assert!(locked.header("Retry-After").is_some());
    assert!(
        locked.body_str().contains("Too many failed"),
        "{}",
        locked.body_str()
    );
}
