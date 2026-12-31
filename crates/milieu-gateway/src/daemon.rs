//! Synchronous `hexcore-protocol` v1 UDS client for primary ops and dedicated SSE pollers.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Epoch-seeded monotonic `request_id` generator so gateway restarts never collide with WAL IDs.
pub(crate) fn next_request_id() -> u64 {
    static NEXT_REQ_ID: OnceLock<AtomicU64> = OnceLock::new();
    NEXT_REQ_ID
        .get_or_init(|| {
            let seed = match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(d) => u64::try_from(d.as_micros()).unwrap_or(1_000_000_000_000),
                Err(_) => 1_000_000_000_000,
            };
            AtomicU64::new(seed.max(1_000_000_000_000))
        })
        .fetch_add(1, Ordering::Relaxed)
}

use hexcore_protocol::{
    CAP_LATENT_MEMORY, CAP_SOFT_INTERRUPT, MAX_REQUEST_LINE_BYTES, MAX_RESPONSE_LINE_BYTES,
    PROTOCOL_MAJOR, PROTOCOL_MINOR, RequestEnvelope, RequestOp, ResponseBody, ResponseEnvelope,
    ResponseResult, decode_response, encode_request,
};

use crate::session_meta::SessionMetaStore;
use crate::{GatewayError, validate_sun_path};

pub(crate) struct DaemonConn {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
    pub(crate) client_id: String,
    pub(crate) stream_epoch: String,
    pub(crate) active_work_item_id: u128,
}

impl DaemonConn {
    pub(crate) fn connect(socket_path: &Path, client_kind: &str) -> Result<Self, GatewayError> {
        validate_sun_path(socket_path)?;
        let stream = UnixStream::connect(socket_path).map_err(|e| {
            GatewayError::DaemonConnect(format!("connect `{}`: {e}", socket_path.display()))
        })?;
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .map_err(|e| GatewayError::DaemonConnect(format!("set_read_timeout: {e}")))?;
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| GatewayError::DaemonConnect(format!("set_write_timeout: {e}")))?;
        let reader_stream = stream
            .try_clone()
            .map_err(|e| GatewayError::DaemonConnect(format!("clone stream: {e}")))?;
        let mut conn = Self {
            stream,
            reader: BufReader::new(reader_stream),
            next_id: 1,
            client_id: String::new(),
            stream_epoch: String::new(),
            active_work_item_id: 1,
        };
        conn.handshake(client_kind)?;
        Ok(conn)
    }

    fn handshake(&mut self, client_kind: &str) -> Result<(), GatewayError> {
        let (_raw, env) = self.roundtrip_raw(RequestOp::Hello {
            major: PROTOCOL_MAJOR,
            minor: PROTOCOL_MINOR,
            client_kind: String::from(client_kind),
            caps: vec![
                String::from(CAP_SOFT_INTERRUPT),
                String::from(CAP_LATENT_MEMORY),
            ],
        })?;
        match env.body {
            ResponseBody::Ok(ResponseResult::Hello {
                client_id,
                stream_epoch,
                active_work_item_id,
                ..
            }) => {
                self.client_id = client_id;
                self.stream_epoch = stream_epoch;
                self.active_work_item_id = active_work_item_id;
                Ok(())
            }
            ResponseBody::Err(err) => Err(GatewayError::DaemonConnect(format!(
                "hello rejected: {} ({:?})",
                err.code().as_str(),
                err.detail
            ))),
            ResponseBody::Ok(_) => Err(GatewayError::DaemonConnect(String::from(
                "unexpected response to hello",
            ))),
        }
    }

    pub(crate) fn roundtrip_raw(
        &mut self,
        op: RequestOp,
    ) -> Result<(String, ResponseEnvelope), GatewayError> {
        let req_id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let req = RequestEnvelope { id: req_id, op };
        let mut wire = encode_request(&req);
        if wire.len() > MAX_REQUEST_LINE_BYTES {
            return Err(GatewayError::Io(format!(
                "request line {} bytes exceeds limit {MAX_REQUEST_LINE_BYTES}",
                wire.len()
            )));
        }
        wire.push('\n');
        self.stream
            .write_all(wire.as_bytes())
            .map_err(|e| GatewayError::Io(format!("daemon UDS write: {e}")))?;
        self.stream
            .flush()
            .map_err(|e| GatewayError::Io(format!("daemon UDS flush: {e}")))?;

        let raw_line = read_bounded_uds_line(&mut self.reader)?;
        let env = decode_response(&raw_line)
            .map_err(|e| GatewayError::Io(format!("invalid daemon response: {e}")))?;
        if env.id.is_some() && env.id != Some(req_id) {
            return Err(GatewayError::Io(format!(
                "daemon response id mismatch: expected {req_id}, got {:?}",
                env.id
            )));
        }
        Ok((raw_line, env))
    }
}

pub(crate) struct DaemonHub {
    socket_path: PathBuf,
    primary: Mutex<DaemonConn>,
    initial_client_id: String,
    initial_active_work_item_id: u128,
    meta: SessionMetaStore,
}

impl DaemonHub {
    pub(crate) fn connect(socket_path: PathBuf) -> Result<Self, GatewayError> {
        let conn = DaemonConn::connect(&socket_path, "milieu-gateway")?;
        let initial_client_id = conn.client_id.clone();
        let initial_active_work_item_id = conn.active_work_item_id;
        Ok(Self {
            socket_path,
            primary: Mutex::new(conn),
            initial_client_id,
            initial_active_work_item_id,
            meta: SessionMetaStore::new(),
        })
    }

    pub(crate) fn meta(&self) -> &SessionMetaStore {
        &self.meta
    }

    pub(crate) fn client_id(&self) -> &str {
        &self.initial_client_id
    }

    pub(crate) fn default_work_item_id(&self) -> u128 {
        self.initial_active_work_item_id
    }

    pub(crate) fn open_sse_conn(&self) -> Result<DaemonConn, GatewayError> {
        DaemonConn::connect(&self.socket_path, "milieu-gateway-sse")
    }

    pub(crate) fn send_primary(
        &self,
        op: RequestOp,
    ) -> Result<(String, ResponseEnvelope), GatewayError> {
        let mut guard = self.primary.lock().unwrap_or_else(|e| e.into_inner());
        match guard.roundtrip_raw(op.clone()) {
            Ok(res) => Ok(res),
            Err(GatewayError::Io(_)) => {
                let fresh = DaemonConn::connect(&self.socket_path, "milieu-gateway")?;
                *guard = fresh;
                guard.roundtrip_raw(op)
            }
            Err(err) => Err(err),
        }
    }
}

fn read_bounded_uds_line(reader: &mut BufReader<UnixStream>) -> Result<String, GatewayError> {
    let mut raw = String::new();
    let limit = (MAX_RESPONSE_LINE_BYTES as u64).saturating_add(1);
    let n = reader
        .by_ref()
        .take(limit)
        .read_line(&mut raw)
        .map_err(|e| GatewayError::Io(format!("daemon UDS read: {e}")))?;
    if n == 0 {
        return Err(GatewayError::Io(String::from("daemon UDS closed")));
    }
    if n > MAX_RESPONSE_LINE_BYTES && !raw.ends_with('\n') {
        return Err(GatewayError::Io(format!(
            "daemon response exceeds {MAX_RESPONSE_LINE_BYTES} bytes"
        )));
    }
    while raw.ends_with('\n') || raw.ends_with('\r') {
        raw.pop();
    }
    Ok(raw)
}
