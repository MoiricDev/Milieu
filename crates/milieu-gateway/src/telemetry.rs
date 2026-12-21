//! Non-blocking FabricO11y Spindle v2 UDS telemetry and log forwarder.
//!
//! Uses 4-byte big-endian `u32` length-prefixed `StoredObservation` v2 JSON frames
//! (`<= 65,536 B`, zero trailing newline), matching `telemetry-fabrico11y`.

use std::env;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hexcore_protocol::push_json_escaped;

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    push_json_escaped(out, s);
    out.push('"');
}

const MAX_SPINDLE_FRAME_BYTES: usize = 65_536;
const MAX_SPINDLE_REPLY_BYTES: usize = MAX_SPINDLE_FRAME_BYTES + 8_192;
const QUEUE_CAPACITY: usize = 256;
const PRODUCER: &str = "milieu-gateway";

enum TelemetryMsg {
    Frame(Vec<u8>),
    Shutdown,
}

/// Resolves the FabricO11y Spindle Unix socket path, rejecting ephemeral directories.
#[must_use]
pub fn resolve_spindle_socket(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        if !p.as_os_str().is_empty() && validate_spindle_socket_path(p).is_ok() {
            return Some(p.to_path_buf());
        }
        return None;
    }
    if let Ok(raw) = env::var("SPINDLE_SOCKET")
        && !raw.trim().is_empty()
    {
        let p = PathBuf::from(raw.trim());
        if validate_spindle_socket_path(&p).is_ok() {
            return Some(p);
        }
    }
    if let Ok(runtime) = env::var("XDG_RUNTIME_DIR")
        && !runtime.trim().is_empty()
    {
        let candidate = PathBuf::from(runtime).join("spindle/spindle.sock");
        if candidate.exists() && validate_spindle_socket_path(&candidate).is_ok() {
            return Some(candidate);
        }
    }
    None
}

fn validate_spindle_socket_path(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(String::from("Spindle socket path must be absolute"));
    }
    let mut normalized = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    for forbidden in ["/tmp", "/dev/shm", "/run/shm"] {
        if normalized.starts_with(forbidden) {
            return Err(format!("forbidden ephemeral socket dir `{forbidden}`"));
        }
        if let Some(parent) = normalized.parent()
            && let Ok(canon) = std::fs::canonicalize(parent)
            && canon.starts_with(forbidden)
        {
            return Err(format!("socket parent resolves into `{forbidden}`"));
        }
    }
    Ok(())
}

/// Bounded, non-blocking handle forwarding `json_log` and `metric` frames to Spindle.
pub(crate) struct GatewayTelemetry {
    tx: Option<SyncSender<TelemetryMsg>>,
    seq: std::sync::atomic::AtomicU64,
    generation: String,
    handle: std::sync::Mutex<Option<thread::JoinHandle<()>>>,
}

impl GatewayTelemetry {
    #[must_use]
    pub(crate) fn open(socket_path: Option<&Path>) -> Self {
        let generation = format!("{}-{}", std::process::id(), now_unix_ms());
        let Some(path) = socket_path.filter(|p| validate_spindle_socket_path(p).is_ok()) else {
            return Self {
                tx: None,
                seq: std::sync::atomic::AtomicU64::new(1),
                generation,
                handle: std::sync::Mutex::new(None),
            };
        };
        let owned = path.to_path_buf();
        let (tx, rx) = mpsc::sync_channel::<TelemetryMsg>(QUEUE_CAPACITY);
        let handle = thread::spawn(move || run_writer(owned, rx));
        Self {
            tx: Some(tx),
            seq: std::sync::atomic::AtomicU64::new(1),
            generation,
            handle: std::sync::Mutex::new(Some(handle)),
        }
    }

    pub(crate) fn log_event(&self, level: &str, event: &str, fields: &[(&str, &str)]) {
        if self.tx.is_none() {
            return;
        }
        let mut data = String::with_capacity(192);
        data.push_str("{\"kind\":\"json_log\",\"fields\":{\"level\":");
        push_json_str(&mut data, level);
        data.push_str(",\"event\":");
        push_json_str(&mut data, event);
        for (k, v) in fields {
            if k.is_empty() || k.len() > 256 || k.contains('\0') {
                continue;
            }
            data.push(',');
            push_json_str(&mut data, k);
            data.push(':');
            push_json_str(&mut data, &v.replace('\0', " "));
        }
        data.push_str("}}");
        self.enqueue(&data);
    }

    pub(crate) fn record_metric(&self, name: &str, unit: &str, value: f64, metric_type: &str) {
        if self.tx.is_none() || !value.is_finite() {
            return;
        }
        if metric_type == "counter" && value < 0.0 {
            return;
        }
        let mut data = String::with_capacity(128);
        data.push_str("{\"kind\":\"metric\",\"name\":");
        push_json_str(&mut data, name);
        data.push_str(",\"unit\":");
        push_json_str(&mut data, unit);
        data.push_str(&format!(",\"value\":{value},\"metric_type\":"));
        push_json_str(&mut data, metric_type);
        data.push_str(",\"reset\":false}");
        self.enqueue(&data);
    }

    pub(crate) fn shutdown(&self) {
        let handle = match self.handle.lock() {
            Ok(mut slot) => slot.take(),
            Err(_) => None,
        };
        let Some(h) = handle else {
            return;
        };
        if let Some(ref tx) = self.tx
            && let Err(err) = tx.try_send(TelemetryMsg::Shutdown)
        {
            eprintln!("milieu-gateway: telemetry shutdown enqueue: {err}");
        }
        if h.join().is_err() {
            eprintln!("milieu-gateway: telemetry thread panicked");
        }
    }

    fn enqueue(&self, data_json: &str) {
        let Some(ref tx) = self.tx else {
            return;
        };
        let seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ts_ns = now_unix_ns();
        let mut frame = String::with_capacity(data_json.len() + 192);
        frame.push_str("{\"version\":2,\"registry\":\"fabrico11y/2\",\"identity\":{\"producer\":");
        push_json_str(&mut frame, PRODUCER);
        frame.push_str(",\"generation\":");
        push_json_str(&mut frame, &self.generation);
        frame.push_str(&format!(
            ",\"sequence\":{seq}}},\"timestamp_ns\":{ts_ns},\"resource\":"
        ));
        push_json_str(&mut frame, PRODUCER);
        frame.push_str(",\"data\":");
        frame.push_str(data_json.trim_end());
        frame.push('}');
        if frame.len() > MAX_SPINDLE_FRAME_BYTES || frame.ends_with('\n') {
            return;
        }
        if tx
            .try_send(TelemetryMsg::Frame(frame.into_bytes()))
            .is_err()
        {
            // Drop under backpressure rather than stalling HTTP request threads.
        }
    }
}

fn run_writer(socket: PathBuf, rx: mpsc::Receiver<TelemetryMsg>) {
    let mut stream: Option<UnixStream> = None;
    let timeout = Duration::from_secs(2);
    for msg in rx {
        let payload = match msg {
            TelemetryMsg::Frame(b) => b,
            TelemetryMsg::Shutdown => break,
        };
        match exchange(&socket, &mut stream, &payload, timeout) {
            Ok(()) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof
                ) =>
            {
                stream = None;
                if let Err(e2) = exchange(&socket, &mut stream, &payload, timeout) {
                    eprintln!("milieu-gateway: spindle send retry failed: {e2}");
                }
            }
            Err(_) => {
                stream = None;
            }
        }
    }
}

fn exchange(
    socket: &Path,
    slot: &mut Option<UnixStream>,
    payload: &[u8],
    timeout: Duration,
) -> std::io::Result<()> {
    if slot.is_none() {
        let s = UnixStream::connect(socket)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        *slot = Some(s);
    }
    let Some(stream) = slot.as_mut() else {
        return Err(std::io::Error::new(
            ErrorKind::NotConnected,
            "spindle stream missing",
        ));
    };
    let len = u32::try_from(payload.len())
        .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, "frame too large"))?;
    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(payload)?;
    stream.flush()?;

    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr)?;
    let reply_len = u32::from_be_bytes(hdr) as usize;
    if reply_len == 0 || reply_len > MAX_SPINDLE_REPLY_BYTES {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "spindle reply length out of bounds",
        ));
    }
    let mut reply = vec![0u8; reply_len];
    stream.read_exact(&mut reply)?;
    Ok(())
}

fn now_unix_ns() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => u64::try_from(d.as_nanos()).unwrap_or(u64::MAX),
        Err(_) => 1,
    }
}

fn now_unix_ms() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => u64::try_from(d.as_millis()).unwrap_or(u64::MAX),
        Err(_) => 1,
    }
}
