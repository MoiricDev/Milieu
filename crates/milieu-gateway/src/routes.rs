//! HTTP/1.1 route dispatch and `hexcore-protocol` v1 proxy handlers.

use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use hexcore_protocol::{RequestOp, ResponseBody, WireErrorKind, decode_request, push_json_escaped};

use crate::auth::GatewayAuth;
use crate::daemon::DaemonHub;
use crate::http::{HttpRequest, query_param, write_response};
use crate::policy::AllowPolicy;
use crate::sse::handle_sse_stream;
use crate::web::{lookup_static_asset, render_workspace_html};

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn dispatch_request(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &Arc<GatewayAuth>,
    daemon: &Arc<DaemonHub>,
    shutdown: &Arc<AtomicBool>,
) -> std::io::Result<()> {
    if req.duplicate_host || req.host.as_deref().is_none_or(|h| !policy.host_allowed(h)) {
        return write_json_err(stream, "403 Forbidden", "forbidden_host", "unlisted Host");
    }
    if req
        .origin
        .as_deref()
        .is_some_and(|o| !policy.origin_allowed(o))
    {
        return write_json_err(
            stream,
            "403 Forbidden",
            "forbidden_origin",
            "unlisted Origin",
        );
    }
    if req.method == "POST"
        && req
            .sec_fetch_site
            .as_deref()
            .is_some_and(|s| !s.eq_ignore_ascii_case("same-origin"))
    {
        return write_json_err(
            stream,
            "403 Forbidden",
            "forbidden_origin",
            "cross-site POST refused",
        );
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/pair") => handle_pair(stream, req, policy, auth),
        ("GET", "/" | "/index.html" | "/pocket") => {
            handle_workspace_html(stream, req, auth, daemon)
        }
        ("GET", "/api/v1/snapshot") => {
            if !require_session(stream, req, auth)? {
                return Ok(());
            }
            let wid = query_work_item(&req.query, daemon.default_work_item_id());
            proxy_primary_op(stream, daemon, RequestOp::Snapshot { work_item_id: wid })
        }
        ("GET", "/api/v1/sessions") => {
            if !require_session(stream, req, auth)? {
                return Ok(());
            }
            proxy_primary_op(stream, daemon, RequestOp::ListSessions)
        }
        ("GET", "/api/v1/events") => {
            if !require_session(stream, req, auth)? {
                return Ok(());
            }
            handle_sse_stream(stream, req, daemon, shutdown)
        }
        ("POST", "/api/v1/submit") => {
            if !require_session(stream, req, auth)? {
                return Ok(());
            }
            handle_submit(stream, req, daemon)
        }
        (_, "/api/v1/snapshot" | "/api/v1/sessions" | "/api/v1/events" | "/api/v1/submit") => {
            write_json_err(
                stream,
                "405 Method Not Allowed",
                "method_not_allowed",
                "unsupported HTTP method",
            )
        }
        ("GET", asset_path) => match lookup_static_asset(asset_path) {
            Some(asset) => write_response(stream, "200 OK", asset.content_type, "", asset.bytes),
            None => write_json_err(stream, "404 Not Found", "not_found", "route not found"),
        },
        _ => write_json_err(stream, "404 Not Found", "not_found", "route not found"),
    }
}

fn handle_pair(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &GatewayAuth,
) -> std::io::Result<()> {
    let ticket = query_param(&req.query, "ticket").unwrap_or("");
    let label = query_param(&req.query, "device");
    let Some(cookie_val) = auth.consume_ticket(ticket, label) else {
        return write_json_err(
            stream,
            "403 Forbidden",
            "invalid_ticket",
            "invalid, expired, or replayed pairing ticket",
        );
    };
    let secure = if policy.public_origin_is_https || req.https_proto {
        "; Secure"
    } else {
        ""
    };
    let extra = format!(
        "Location: /\r\nSet-Cookie: milieu_session={cookie_val}; Path=/; HttpOnly; SameSite=Strict{secure}\r\n"
    );
    write_response(
        stream,
        "302 Found",
        "text/plain; charset=utf-8",
        &extra,
        b"",
    )
}

fn handle_workspace_html(
    stream: &mut TcpStream,
    req: &HttpRequest,
    auth: &GatewayAuth,
    daemon: &DaemonHub,
) -> std::io::Result<()> {
    let authed = req
        .session_cookie
        .as_deref()
        .is_some_and(|tok| auth.verify_session_cookie(tok).is_some());
    if !authed {
        let html = render_workspace_html(false, None, None);
        return write_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            "",
            html.as_bytes(),
        );
    }
    let wid = query_work_item(&req.query, daemon.default_work_item_id());
    let snap_raw = match daemon.send_primary(RequestOp::Snapshot { work_item_id: wid }) {
        Ok((raw, env)) if matches!(env.body, ResponseBody::Ok(_)) => Some(raw),
        _ => None,
    };
    let html = render_workspace_html(true, snap_raw.as_deref(), Some(wid));
    write_response(
        stream,
        "200 OK",
        "text/html; charset=utf-8",
        "",
        html.as_bytes(),
    )
}

fn require_session(
    stream: &mut TcpStream,
    req: &HttpRequest,
    auth: &GatewayAuth,
) -> std::io::Result<bool> {
    let valid = req
        .session_cookie
        .as_deref()
        .is_some_and(|tok| auth.verify_session_cookie(tok).is_some());
    if !valid {
        write_json_err(
            stream,
            "401 Unauthorized",
            "unauthorized",
            "valid session cookie required",
        )?;
        return Ok(false);
    }
    Ok(true)
}

fn proxy_primary_op(
    stream: &mut TcpStream,
    daemon: &DaemonHub,
    op: RequestOp,
) -> std::io::Result<()> {
    match daemon.send_primary(op) {
        Ok((raw, env)) => {
            let status = status_for_body(&env.body);
            write_response(
                stream,
                status,
                "application/json; charset=utf-8",
                "",
                raw.as_bytes(),
            )
        }
        Err(err) => write_json_err(
            stream,
            "502 Bad Gateway",
            "daemon_unavailable",
            &err.to_string(),
        ),
    }
}

fn handle_submit(
    stream: &mut TcpStream,
    req: &HttpRequest,
    daemon: &DaemonHub,
) -> std::io::Result<()> {
    let mut val: serde_json::Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(err) => {
            return write_json_err(
                stream,
                "400 Bad Request",
                "bad_request",
                &format!("invalid JSON body: {err}"),
            );
        }
    };
    let Some(obj) = val.as_object_mut() else {
        return write_json_err(
            stream,
            "400 Bad Request",
            "bad_request",
            "request body must be a JSON object",
        );
    };
    if !obj.contains_key("request_id") || obj.get("request_id").is_some_and(|v| v.is_null()) {
        let rid = NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed);
        obj.insert(
            String::from("request_id"),
            serde_json::Value::String(rid.to_string()),
        );
    }
    if let Some(wid_val) = obj.get("work_item_id").and_then(|v| v.as_u64()) {
        obj.insert(
            String::from("work_item_id"),
            serde_json::Value::String(wid_val.to_string()),
        );
    }
    let wrapped = serde_json::json!({
        "v": 1,
        "id": 1,
        "op": "submit",
        "submission": val,
    });
    let encoded_req = match serde_json::to_string(&wrapped) {
        Ok(s) => s,
        Err(err) => {
            return write_json_err(stream, "400 Bad Request", "bad_request", &err.to_string());
        }
    };
    let env = match decode_request(&encoded_req) {
        Ok(e) => e,
        Err(err) => {
            return write_json_err(stream, "400 Bad Request", err.code.as_str(), &err.detail);
        }
    };
    proxy_primary_op(stream, daemon, env.op)
}

fn status_for_body(body: &ResponseBody) -> &'static str {
    match body {
        ResponseBody::Ok(_) => "200 OK",
        ResponseBody::Err(err) => match &err.kind {
            WireErrorKind::BadRequest | WireErrorKind::BadJson | WireErrorKind::EmptyPayload => {
                "400 Bad Request"
            }
            WireErrorKind::UnknownWorkItem => "404 Not Found",
            _ => "409 Conflict",
        },
    }
}

pub(crate) fn query_work_item(query: &str, default_wid: u128) -> u128 {
    query_param(query, "work_item_id")
        .and_then(|s| s.parse::<u128>().ok())
        .unwrap_or(default_wid)
}

pub(crate) fn write_json_err(
    stream: &mut TcpStream,
    status: &str,
    code: &str,
    detail: &str,
) -> std::io::Result<()> {
    let mut body = String::from("{\"ok\":false,\"error\":{\"code\":\"");
    push_json_escaped(&mut body, code);
    body.push_str("\",\"detail\":\"");
    push_json_escaped(&mut body, detail);
    body.push_str("\"}}");
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        "",
        body.as_bytes(),
    )
}
