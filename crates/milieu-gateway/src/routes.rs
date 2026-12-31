//! HTTP/1.1 route dispatch and `hexcore-protocol` v1 proxy handlers.

use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use hexcore_protocol::json::Json;
use hexcore_protocol::{RequestOp, ResponseBody, WireErrorKind, push_json_escaped};

use crate::auth::GatewayAuth;
use crate::daemon::DaemonHub;
use crate::http::{HttpRequest, decode_form_value, query_param, write_response};
use crate::pair_routes::{handle_pair, handle_pair_post};
use crate::policy::AllowPolicy;
use crate::session_meta::probe_session_summaries;
use crate::session_routes::{
    ensure_active_session, fetch_sessions, handle_list_models, handle_new_session, handle_submit,
    handle_switch_session,
};
use crate::sse::handle_sse_stream;
use crate::telemetry::GatewayTelemetry;
use crate::web::{lookup_static_asset, render_home_html};
use crate::web_pair::render_pair_gate_html;
use crate::web_sessions::{extract_session_summary, handle_list_sessions};
use crate::well_known::handle_well_known;

#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch_request(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &Arc<GatewayAuth>,
    daemon: &Arc<DaemonHub>,
    telemetry: &Arc<GatewayTelemetry>,
    shutdown: &Arc<AtomicBool>,
) -> std::io::Result<()> {
    let start = Instant::now();
    if req.duplicate_host || req.host.as_deref().is_none_or(|h| !policy.host_allowed(h)) {
        log_http(telemetry, req, "403", start);
        return write_json_err(stream, "403 Forbidden", "forbidden_host", "unlisted Host");
    }
    if req
        .origin
        .as_deref()
        .is_some_and(|o| !policy.origin_allowed(o))
    {
        log_http(telemetry, req, "403", start);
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
        log_http(telemetry, req, "403", start);
        return write_json_err(
            stream,
            "403 Forbidden",
            "forbidden_origin",
            "cross-site POST refused",
        );
    }

    let (status_code, res) = match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/.well-known/milieu.json") => ("200", handle_well_known(stream, daemon)),
        ("GET", "/pair") => {
            telemetry.log_event("info", "pair_attempt", &[("method", "GET")]);
            ("pair", handle_pair(stream, req, policy, auth))
        }
        ("POST", "/pair") => {
            telemetry.log_event("info", "pair_attempt", &[("method", "POST")]);
            ("pair", handle_pair_post(stream, req, policy, auth))
        }
        ("GET", "/" | "/index.html") => ("200", handle_workspace_html(stream, req, auth, daemon)),
        ("GET", "/api/v1/snapshot") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            let wid = query_work_item(&req.query, daemon.default_work_item_id());
            (
                "api",
                proxy_primary_op(stream, daemon, RequestOp::Snapshot { work_item_id: wid }),
            )
        }
        ("GET", "/api/v1/sessions") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            ("api", handle_list_sessions(stream, daemon))
        }
        ("GET", "/api/v1/models") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            ("api", handle_list_models(stream, daemon))
        }
        ("POST", "/api/v1/sessions/new") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            telemetry.log_event("info", "session_new", &[]);
            ("api", handle_new_session(stream, req, daemon))
        }
        ("POST", "/api/v1/sessions/switch") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            telemetry.log_event("info", "session_switch", &[]);
            ("api", handle_switch_session(stream, req, daemon))
        }
        ("GET", "/api/v1/events") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            telemetry.log_event("info", "sse_connect", &[("path", "/api/v1/events")]);
            ("sse", handle_sse_stream(stream, req, daemon, shutdown))
        }
        ("POST", "/api/v1/submit") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            telemetry.log_event("info", "submit_op", &[("path", "/api/v1/submit")]);
            ("submit", handle_submit(stream, req, daemon))
        }
        ("POST", "/api/v1/visual/render") => {
            if !require_session(stream, req, auth)? {
                log_http(telemetry, req, "401", start);
                return Ok(());
            }
            (
                "api",
                crate::visual_routes::handle_visual_render(stream, req),
            )
        }
        (_, p) if crate::visual_routes::is_known_api_path(p) => (
            "405",
            write_json_err(
                stream,
                "405 Method Not Allowed",
                "method_not_allowed",
                "unsupported HTTP method",
            ),
        ),
        ("GET", asset_path) => match lookup_static_asset(asset_path) {
            Some(asset) => (
                "200",
                write_response(stream, "200 OK", asset.content_type, "", asset.bytes),
            ),
            None => (
                "404",
                write_json_err(stream, "404 Not Found", "not_found", "route not found"),
            ),
        },
        _ => (
            "404",
            write_json_err(stream, "404 Not Found", "not_found", "route not found"),
        ),
    };
    log_http(telemetry, req, status_code, start);
    res
}

fn log_http(telemetry: &GatewayTelemetry, req: &HttpRequest, status: &str, start: Instant) {
    let ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let ms_s = ms.to_string();
    let safe_path = req.path.split('?').next().unwrap_or("/");
    telemetry.log_event(
        "info",
        "http_request",
        &[
            ("method", &req.method),
            ("path", safe_path),
            ("status", status),
            ("duration_ms", &ms_s),
        ],
    );
    telemetry.record_metric("milieu.http.requests", "count", 1.0, "counter");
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
        let prefill = query_param(&req.query, "code").map(decode_form_value);
        let html = render_pair_gate_html(prefill.as_deref(), None);
        return write_response(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            "",
            html.as_bytes(),
        );
    }
    let fetched = fetch_sessions(daemon);
    let sessions_raw = fetched.as_ref().map(|(raw, _)| raw.as_str());
    let explicit_wid = query_param(&req.query, "work_item_id").and_then(|s| s.parse::<u128>().ok());
    let (snap_raw, active_wid) = match explicit_wid {
        Some(wid) => {
            if let Some((_, ref list)) = fetched {
                ensure_active_session(daemon, wid, list);
                probe_session_summaries(daemon, list);
            }
            let snap = match daemon.send_primary(RequestOp::Snapshot { work_item_id: wid }) {
                Ok((raw, env)) if matches!(env.body, ResponseBody::Ok(_)) => Some(raw),
                _ => None,
            };
            if let Some(ref raw) = snap
                && let Ok(doc) = Json::parse(raw)
            {
                let sum = extract_session_summary(&doc);
                daemon
                    .meta()
                    .record_snapshot_summary(wid, sum.title, sum.category, sum.turn_count);
            }
            (snap, Some(wid))
        }
        None => {
            if let Some((_, ref list)) = fetched {
                probe_session_summaries(daemon, list);
            }
            (None, None)
        }
    };
    let cached = active_wid.and_then(|wid| daemon.meta().get(wid));
    let summaries = daemon.meta().all_summaries();
    let html = render_home_html(
        snap_raw.as_deref(),
        sessions_raw,
        active_wid,
        cached.as_ref(),
        &summaries,
        req.tz_offset_min,
    );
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

pub(crate) fn proxy_primary_op(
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

pub(crate) fn status_for_body(body: &ResponseBody) -> &'static str {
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
