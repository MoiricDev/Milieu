//! Local `0600` control UDS protocol (`milieu pair`, `milieu devices list|revoke`).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::auth::GatewayAuth;
use crate::fs_safe::verify_same_euid;
use crate::{DeviceSummary, GatewayError, PairTicketInfo, validate_sun_path};

const MAX_CTRL_LINE_BYTES: usize = 16 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ControlRequest {
    MintTicket { public_origin: Option<String> },
    ListDevices,
    RevokeDevice { subject: String },
}

#[derive(Debug, Serialize, Deserialize)]
struct ControlResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ticket: Option<PairTicketInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    devices: Option<Vec<DeviceSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revoked: Option<bool>,
}

/// Mints a single-use pairing ticket via the running gateway control UDS.
pub fn mint_pair_via_control(
    control_socket: &Path,
    public_origin: Option<&str>,
) -> Result<PairTicketInfo, GatewayError> {
    let req = ControlRequest::MintTicket {
        public_origin: public_origin.map(str::to_owned),
    };
    let resp = send_control_request(control_socket, &req)?;
    resp.ticket
        .ok_or_else(|| GatewayError::Control(String::from("missing ticket in control response")))
}

/// Lists all currently paired browser device sessions via the running gateway control UDS.
pub fn list_devices_via_control(control_socket: &Path) -> Result<Vec<DeviceSummary>, GatewayError> {
    let resp = send_control_request(control_socket, &ControlRequest::ListDevices)?;
    resp.devices
        .ok_or_else(|| GatewayError::Control(String::from("missing devices in control response")))
}

/// Revokes a paired device session by `subject` via the running gateway control UDS.
pub fn revoke_device_via_control(
    control_socket: &Path,
    subject: &str,
) -> Result<bool, GatewayError> {
    let req = ControlRequest::RevokeDevice {
        subject: subject.to_owned(),
    };
    let resp = send_control_request(control_socket, &req)?;
    resp.revoked
        .ok_or_else(|| GatewayError::Control(String::from("missing revoked flag in response")))
}

fn send_control_request(
    control_socket: &Path,
    req: &ControlRequest,
) -> Result<ControlResponse, GatewayError> {
    validate_sun_path(control_socket)?;
    let mut stream = UnixStream::connect(control_socket).map_err(|e| {
        GatewayError::Control(format!("connect `{}`: {e}", control_socket.display()))
    })?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| GatewayError::Control(format!("set_read_timeout: {e}")))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| GatewayError::Control(format!("set_write_timeout: {e}")))?;

    let mut line = serde_json::to_string(req)
        .map_err(|e| GatewayError::Control(format!("encode control request: {e}")))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| GatewayError::Control(format!("write control socket: {e}")))?;
    stream
        .flush()
        .map_err(|e| GatewayError::Control(format!("flush control socket: {e}")))?;

    let mut reader = BufReader::new(stream);
    let resp_raw = read_bounded_ctrl_line(&mut reader)?;
    let resp: ControlResponse = serde_json::from_str(&resp_raw)
        .map_err(|e| GatewayError::Control(format!("invalid control response JSON: {e}")))?;
    if !resp.ok {
        return Err(GatewayError::Control(
            resp.error
                .unwrap_or_else(|| String::from("control operation failed")),
        ));
    }
    Ok(resp)
}

pub(crate) fn handle_control_client(
    mut stream: UnixStream,
    auth: &Arc<GatewayAuth>,
    bound_addr: SocketAddr,
    default_public_origin: Option<&str>,
) {
    if verify_same_euid(&stream).is_err() {
        return;
    }
    if stream.set_nonblocking(false).is_err()
        || stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .is_err()
        || stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .is_err()
    {
        return;
    }
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    let resp = match read_bounded_ctrl_line(&mut reader) {
        Ok(line) => match serde_json::from_str::<ControlRequest>(&line) {
            Ok(ControlRequest::MintTicket { public_origin }) => match auth.mint_ticket() {
                Ok((ticket, pair_code, expires_in_secs)) => {
                    let base = public_origin
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or(default_public_origin)
                        .map_or_else(
                            || format!("http://{bound_addr}"),
                            |s| s.trim_end_matches('/').to_owned(),
                        );
                    let pair_url = format!("{base}/pair?ticket={ticket}");
                    ControlResponse {
                        ok: true,
                        error: None,
                        ticket: Some(PairTicketInfo {
                            ticket,
                            pair_code,
                            pair_url,
                            expires_in_secs,
                        }),
                        devices: None,
                        revoked: None,
                    }
                }
                Err(err) => err_resp(err.to_string()),
            },
            Ok(ControlRequest::ListDevices) => ControlResponse {
                ok: true,
                error: None,
                ticket: None,
                devices: Some(auth.list_devices()),
                revoked: None,
            },
            Ok(ControlRequest::RevokeDevice { subject }) => match auth.revoke_device(&subject) {
                Ok(revoked) => ControlResponse {
                    ok: true,
                    error: None,
                    ticket: None,
                    devices: None,
                    revoked: Some(revoked),
                },
                Err(err) => err_resp(err.to_string()),
            },
            Err(err) => err_resp(format!("invalid control command: {err}")),
        },
        Err(err) => err_resp(err.to_string()),
    };

    if let Ok(mut encoded) = serde_json::to_string(&resp) {
        encoded.push('\n');
        if stream.write_all(encoded.as_bytes()).is_ok()
            && let Err(err) = stream.flush()
        {
            eprintln!("milieu-gateway: control flush failed: {err}");
        }
    }
}

fn err_resp(msg: String) -> ControlResponse {
    ControlResponse {
        ok: false,
        error: Some(msg),
        ticket: None,
        devices: None,
        revoked: None,
    }
}

fn read_bounded_ctrl_line(reader: &mut BufReader<UnixStream>) -> Result<String, GatewayError> {
    let mut buf = String::new();
    let limit = (MAX_CTRL_LINE_BYTES as u64).saturating_add(1);
    let n = reader
        .by_ref()
        .take(limit)
        .read_line(&mut buf)
        .map_err(|e| GatewayError::Control(format!("read control line: {e}")))?;
    if n == 0 {
        return Err(GatewayError::Control(String::from(
            "empty control connection",
        )));
    }
    if n > MAX_CTRL_LINE_BYTES && !buf.ends_with('\n') {
        return Err(GatewayError::Control(format!(
            "control line exceeds {MAX_CTRL_LINE_BYTES} bytes"
        )));
    }
    while buf.ends_with('\n') || buf.ends_with('\r') {
        buf.pop();
    }
    Ok(buf)
}
