//! Loopback-only TCP HTTP/1.1 + SSE listener, `0600` control UDS loop, and RAII handle.

use std::fs::{self, File};
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nix::fcntl::Flock;

use crate::auth::GatewayAuth;
use crate::control::handle_control_client;
use crate::daemon::DaemonHub;
use crate::fs_safe::prepare_private_uds_listener;
use crate::http::{ReadError, read_http_request, write_response};
use crate::policy::{AllowPolicy, parse_authority};
use crate::routes::dispatch_request;
use crate::telemetry::GatewayTelemetry;
use crate::{GatewayConfig, GatewayError, validate_loopback_bind, validate_sun_path};

/// Running loopback gateway handle owning TCP + control UDS listener threads.
/// Dropping closes listeners and the upstream daemon UDS cleanly without `AbortTurn`.
pub struct GatewayHandle {
    bound_addr: SocketAddr,
    control_socket_path: PathBuf,
    daemon_client_id: String,
    telemetry: Arc<GatewayTelemetry>,
    shutdown: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    _lock_guard: Option<Flock<File>>,
}

struct ConnSlotGuard(Arc<AtomicUsize>);

impl Drop for ConnSlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl GatewayHandle {
    /// Returns the concrete bound loopback TCP socket address.
    #[must_use]
    pub const fn bound_addr(&self) -> SocketAddr {
        self.bound_addr
    }

    /// Returns the bound local control Unix socket path.
    #[must_use]
    pub fn control_socket_path(&self) -> &Path {
        &self.control_socket_path
    }

    /// Returns the daemon-assigned `client_id` for the gateway's primary `hello` session.
    #[must_use]
    pub fn daemon_client_id(&self) -> &str {
        &self.daemon_client_id
    }

    /// Signals listener threads to stop, joins them, and removes the control socket file.
    pub fn shutdown(&mut self) {
        if self.threads.is_empty() {
            return;
        }
        self.shutdown.store(true, Ordering::Release);
        for handle in self.threads.drain(..) {
            if let Err(err) = handle.join() {
                eprintln!("milieu-gateway: listener thread panicked: {err:?}");
            }
        }
        if let Err(err) = fs::remove_file(&self.control_socket_path)
            && err.kind() != ErrorKind::NotFound
        {
            eprintln!(
                "milieu-gateway: unlink `{}`: {err}",
                self.control_socket_path.display()
            );
        }
        self.telemetry.log_event("info", "gateway_stopped", &[]);
        self.telemetry.shutdown();
        self._lock_guard = None;
    }
}

impl Drop for GatewayHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Validates loopback bind + paths, connects to HexCore UDS, and starts the gateway listeners.
pub fn spawn_gateway(cfg: GatewayConfig) -> Result<GatewayHandle, GatewayError> {
    let parsed_bind = validate_loopback_bind(&cfg.bind_addr)?;
    validate_sun_path(&cfg.daemon_socket_path)?;
    validate_sun_path(&cfg.control_socket_path)?;
    if cfg.max_connections == 0 || cfg.io_timeout.is_zero() {
        return Err(GatewayError::InvalidConfig(String::from(
            "max_connections and io_timeout must be > 0",
        )));
    }
    if let Some(ref origin) = cfg.public_origin {
        validate_public_origin(origin)?;
    }

    let telemetry = Arc::new(GatewayTelemetry::open(cfg.spindle_socket_path.as_deref()));
    let auth = Arc::new(GatewayAuth::open(&cfg.state_dir, cfg.ticket_ttl)?);
    let daemon = Arc::new(DaemonHub::connect(cfg.daemon_socket_path.clone())?);
    let daemon_client_id = daemon.client_id().to_owned();

    let (ctrl_listener, lock_guard) = prepare_private_uds_listener(&cfg.control_socket_path)?;
    let tcp_listener = TcpListener::bind(parsed_bind)
        .map_err(|e| GatewayError::Io(format!("bind TCP `{parsed_bind}`: {e}")))?;
    let bound_addr = tcp_listener
        .local_addr()
        .map_err(|e| GatewayError::Io(format!("query local_addr: {e}")))?;
    tcp_listener
        .set_nonblocking(true)
        .map_err(|e| GatewayError::Io(format!("set_nonblocking TCP: {e}")))?;

    let policy = Arc::new(AllowPolicy::new(
        bound_addr.port(),
        &cfg.allow_hosts,
        cfg.public_origin.as_deref(),
    ));
    let shutdown = Arc::new(AtomicBool::new(false));
    let mut threads = Vec::with_capacity(2);

    let (ctrl_shutdown, ctrl_auth, default_origin) = (
        Arc::clone(&shutdown),
        Arc::clone(&auth),
        cfg.public_origin.clone(),
    );
    threads.push(thread::spawn(move || {
        run_control_loop(
            ctrl_listener,
            ctrl_auth,
            bound_addr,
            default_origin,
            ctrl_shutdown,
        );
    }));

    let (tcp_shutdown, tcp_auth, tcp_daemon, tcp_tel) = (
        Arc::clone(&shutdown),
        Arc::clone(&auth),
        Arc::clone(&daemon),
        Arc::clone(&telemetry),
    );
    let (max_conns, io_timeout) = (cfg.max_connections, cfg.io_timeout);
    threads.push(thread::spawn(move || {
        run_tcp_loop(
            tcp_listener,
            policy,
            tcp_auth,
            tcp_daemon,
            tcp_tel,
            max_conns,
            io_timeout,
            tcp_shutdown,
        );
    }));

    let bind_s = bound_addr.to_string();
    telemetry.log_event(
        "info",
        "gateway_started",
        &[("bind", &bind_s), ("client_id", &daemon_client_id)],
    );

    Ok(GatewayHandle {
        bound_addr,
        control_socket_path: cfg.control_socket_path,
        daemon_client_id,
        telemetry,
        shutdown,
        threads,
        _lock_guard: Some(lock_guard),
    })
}

fn validate_public_origin(raw: &str) -> Result<(), GatewayError> {
    let Some((scheme, rest)) = raw.trim().split_once("://") else {
        return Err(GatewayError::InvalidConfig(format!(
            "public_origin `{raw}` must start with http:// or https://"
        )));
    };
    if !matches!(scheme, "http" | "https") {
        return Err(GatewayError::InvalidConfig(format!(
            "public_origin `{raw}` must use http or https"
        )));
    }
    if parse_authority(rest.trim_end_matches('/')).is_none() {
        return Err(GatewayError::InvalidConfig(format!(
            "public_origin `{raw}` has invalid authority"
        )));
    }
    Ok(())
}

fn run_control_loop(
    listener: UnixListener,
    auth: Arc<GatewayAuth>,
    bound_addr: SocketAddr,
    default_origin: Option<String>,
    shutdown: Arc<AtomicBool>,
) {
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let auth_c = Arc::clone(&auth);
                let origin_c = default_origin.clone();
                thread::spawn(move || {
                    handle_control_client(stream, &auth_c, bound_addr, origin_c.as_deref());
                });
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => thread::sleep(Duration::from_millis(25)),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_tcp_loop(
    listener: TcpListener,
    policy: Arc<AllowPolicy>,
    auth: Arc<GatewayAuth>,
    daemon: Arc<DaemonHub>,
    telemetry: Arc<GatewayTelemetry>,
    max_connections: usize,
    io_timeout: Duration,
    shutdown: Arc<AtomicBool>,
) {
    let active_conns = Arc::new(AtomicUsize::new(0));
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _peer)) => {
                if active_conns.fetch_add(1, Ordering::AcqRel) >= max_connections {
                    active_conns.fetch_sub(1, Ordering::AcqRel);
                    telemetry.log_event("warn", "http_connection_limit", &[]);
                    if let Err(err) = write_response(
                        &mut stream,
                        "503 Service Unavailable",
                        "application/json; charset=utf-8",
                        "",
                        b"{\"ok\":false,\"error\":{\"code\":\"connection_limit_reached\"}}",
                    ) {
                        log_non_benign(&telemetry, "503 write", err);
                    }
                    continue;
                }
                let guard = ConnSlotGuard(Arc::clone(&active_conns));
                let (p_c, a_c, d_c, t_c, s_c) = (
                    Arc::clone(&policy),
                    Arc::clone(&auth),
                    Arc::clone(&daemon),
                    Arc::clone(&telemetry),
                    Arc::clone(&shutdown),
                );
                thread::spawn(move || {
                    let _slot = guard;
                    handle_tcp_client(stream, &p_c, &a_c, &d_c, &t_c, io_timeout, &s_c);
                });
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn handle_tcp_client(
    mut stream: TcpStream,
    policy: &AllowPolicy,
    auth: &Arc<GatewayAuth>,
    daemon: &Arc<DaemonHub>,
    telemetry: &Arc<GatewayTelemetry>,
    io_timeout: Duration,
    shutdown: &Arc<AtomicBool>,
) {
    let req = match read_http_request(&mut stream, io_timeout) {
        Ok(r) => r,
        Err(ReadError::Eof) => return,
        Err(ReadError::Io(err)) => return log_non_benign(telemetry, "HTTP read", err),
        Err(err) => {
            let (status, code, body) = match err {
                ReadError::Timeout => (
                    "408 Request Timeout",
                    "request_timeout",
                    String::from("{\"ok\":false,\"error\":{\"code\":\"request_timeout\"}}"),
                ),
                ReadError::HeaderTooLarge => (
                    "431 Request Header Fields Too Large",
                    "headers_too_large",
                    String::from("{\"ok\":false,\"error\":{\"code\":\"headers_too_large\"}}"),
                ),
                ReadError::BodyTooLarge => (
                    "413 Content Too Large",
                    "payload_too_large",
                    String::from("{\"ok\":false,\"error\":{\"code\":\"payload_too_large\"}}"),
                ),
                ReadError::BadRequest(msg) => (
                    "400 Bad Request",
                    "bad_request",
                    format!(
                        "{{\"ok\":false,\"error\":{{\"code\":\"bad_request\",\"detail\":\"{msg}\"}}}}"
                    ),
                ),
                ReadError::Eof | ReadError::Io(_) => return,
            };
            telemetry.log_event("warn", "http_read_error", &[("code", code)]);
            if let Err(werr) = write_response(
                &mut stream,
                status,
                "application/json; charset=utf-8",
                "",
                body.as_bytes(),
            ) {
                log_non_benign(telemetry, code, werr);
            }
            return;
        }
    };

    if let Err(err) = dispatch_request(&mut stream, &req, policy, auth, daemon, telemetry, shutdown)
    {
        log_non_benign(telemetry, "HTTP dispatch", err);
    }
}

fn log_non_benign(telemetry: &GatewayTelemetry, tag: &str, err: std::io::Error) {
    if !matches!(
        err.kind(),
        ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::UnexpectedEof
            | ErrorKind::WouldBlock
            | ErrorKind::TimedOut
    ) {
        let msg = err.to_string();
        telemetry.log_event("error", "io_error", &[("tag", tag), ("error", &msg)]);
        eprintln!("milieu-gateway: {tag}: {msg}");
    }
}
