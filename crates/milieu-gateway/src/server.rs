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
use crate::{GatewayConfig, GatewayError, validate_loopback_bind, validate_sun_path};

/// Running loopback gateway handle owning TCP + control UDS listener threads.
/// Dropping closes listeners and the upstream daemon UDS cleanly without `AbortTurn`.
pub struct GatewayHandle {
    bound_addr: SocketAddr,
    control_socket_path: PathBuf,
    daemon_client_id: String,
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
        self.shutdown.store(true, Ordering::Release);
        for handle in self.threads.drain(..) {
            if let Err(err) = handle.join() {
                eprintln!("milieu-gateway: listener thread panicked: {err:?}");
            }
        }
        match fs::remove_file(&self.control_socket_path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                eprintln!(
                    "milieu-gateway: unlink `{}` failed: {err}",
                    self.control_socket_path.display()
                );
            }
        }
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
    if cfg.max_connections == 0 {
        return Err(GatewayError::InvalidConfig(String::from(
            "max_connections must be >= 1",
        )));
    }
    if cfg.io_timeout.is_zero() {
        return Err(GatewayError::InvalidConfig(String::from(
            "io_timeout must be > 0",
        )));
    }
    if let Some(ref origin) = cfg.public_origin {
        validate_public_origin(origin)?;
    }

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

    let ctrl_shutdown = Arc::clone(&shutdown);
    let ctrl_auth = Arc::clone(&auth);
    let default_origin = cfg.public_origin.clone();
    threads.push(thread::spawn(move || {
        run_control_loop(
            ctrl_listener,
            ctrl_auth,
            bound_addr,
            default_origin,
            ctrl_shutdown,
        );
    }));

    let tcp_shutdown = Arc::clone(&shutdown);
    let tcp_auth = Arc::clone(&auth);
    let tcp_daemon = Arc::clone(&daemon);
    let max_conns = cfg.max_connections;
    let io_timeout = cfg.io_timeout;
    threads.push(thread::spawn(move || {
        run_tcp_loop(
            tcp_listener,
            policy,
            tcp_auth,
            tcp_daemon,
            max_conns,
            io_timeout,
            tcp_shutdown,
        );
    }));

    Ok(GatewayHandle {
        bound_addr,
        control_socket_path: cfg.control_socket_path,
        daemon_client_id,
        shutdown,
        threads,
        _lock_guard: Some(lock_guard),
    })
}

fn validate_public_origin(raw: &str) -> Result<(), GatewayError> {
    let trimmed = raw.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(GatewayError::InvalidConfig(format!(
            "public_origin `{raw}` must start with http:// or https://"
        )));
    };
    if !matches!(scheme, "http" | "https") {
        return Err(GatewayError::InvalidConfig(format!(
            "public_origin `{raw}` must use http or https"
        )));
    }
    let clean_auth = rest.trim_end_matches('/');
    if parse_authority(clean_auth).is_none() {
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

fn run_tcp_loop(
    listener: TcpListener,
    policy: Arc<AllowPolicy>,
    auth: Arc<GatewayAuth>,
    daemon: Arc<DaemonHub>,
    max_connections: usize,
    io_timeout: Duration,
    shutdown: Arc<AtomicBool>,
) {
    let active_conns = Arc::new(AtomicUsize::new(0));
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _peer)) => {
                let prev = active_conns.fetch_add(1, Ordering::AcqRel);
                if prev >= max_connections {
                    active_conns.fetch_sub(1, Ordering::AcqRel);
                    if let Err(err) = write_response(
                        &mut stream,
                        "503 Service Unavailable",
                        "application/json; charset=utf-8",
                        "",
                        b"{\"ok\":false,\"error\":{\"code\":\"connection_limit_reached\"}}",
                    ) {
                        log_non_benign("503 write", err);
                    }
                    continue;
                }
                let guard = ConnSlotGuard(Arc::clone(&active_conns));
                let p_c = Arc::clone(&policy);
                let a_c = Arc::clone(&auth);
                let d_c = Arc::clone(&daemon);
                let s_c = Arc::clone(&shutdown);
                thread::spawn(move || {
                    let _slot = guard;
                    handle_tcp_client(stream, &p_c, &a_c, &d_c, io_timeout, &s_c);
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
    io_timeout: Duration,
    shutdown: &Arc<AtomicBool>,
) {
    let req = match read_http_request(&mut stream, io_timeout) {
        Ok(r) => r,
        Err(ReadError::Eof) => return,
        Err(ReadError::Timeout) => {
            if let Err(err) = write_response(
                &mut stream,
                "408 Request Timeout",
                "application/json; charset=utf-8",
                "",
                b"{\"ok\":false,\"error\":{\"code\":\"request_timeout\"}}",
            ) {
                log_non_benign("408 write", err);
            }
            return;
        }
        Err(ReadError::HeaderTooLarge) => {
            if let Err(err) = write_response(
                &mut stream,
                "431 Request Header Fields Too Large",
                "application/json; charset=utf-8",
                "",
                b"{\"ok\":false,\"error\":{\"code\":\"headers_too_large\"}}",
            ) {
                log_non_benign("431 write", err);
            }
            return;
        }
        Err(ReadError::BodyTooLarge) => {
            if let Err(err) = write_response(
                &mut stream,
                "413 Content Too Large",
                "application/json; charset=utf-8",
                "",
                b"{\"ok\":false,\"error\":{\"code\":\"payload_too_large\"}}",
            ) {
                log_non_benign("413 write", err);
            }
            return;
        }
        Err(ReadError::BadRequest(msg)) => {
            let body = format!(
                "{{\"ok\":false,\"error\":{{\"code\":\"bad_request\",\"detail\":\"{msg}\"}}}}"
            );
            if let Err(err) = write_response(
                &mut stream,
                "400 Bad Request",
                "application/json; charset=utf-8",
                "",
                body.as_bytes(),
            ) {
                log_non_benign("400 write", err);
            }
            return;
        }
        Err(ReadError::Io(err)) => {
            log_non_benign("HTTP read", err);
            return;
        }
    };

    if let Err(err) = dispatch_request(&mut stream, &req, policy, auth, daemon, shutdown) {
        log_non_benign("HTTP dispatch", err);
    }
}

fn log_non_benign(tag: &str, err: std::io::Error) {
    if !matches!(
        err.kind(),
        ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::UnexpectedEof
            | ErrorKind::WouldBlock
            | ErrorKind::TimedOut
    ) {
        eprintln!("milieu-gateway: {tag}: {err}");
    }
}
