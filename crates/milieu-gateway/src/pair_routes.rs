//! HTTP pairing endpoints (`GET /pair?ticket=...` and `POST /pair` short code form).

use std::net::TcpStream;

use crate::auth::{ConsumeResult, GatewayAuth};
use crate::http::{HttpRequest, decode_form_value, query_param, write_response};
use crate::policy::AllowPolicy;
use crate::routes::write_json_err;
use crate::web_pair::render_pair_gate_html;

const SESSION_MAX_AGE_SECS: u64 = 2_592_000;

pub(crate) fn handle_pair(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &GatewayAuth,
) -> std::io::Result<()> {
    if is_authenticated(req, auth) {
        return redirect_home(stream, None);
    }
    let ticket = match query_param(&req.query, "ticket").or_else(|| query_param(&req.query, "code"))
    {
        Some(raw) => decode_form_value(raw),
        None => String::new(),
    };
    let label = query_param(&req.query, "device").map(decode_form_value);
    finish_pair(stream, req, &ticket, label.as_deref(), policy, auth, false)
}

pub(crate) fn handle_pair_post(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &GatewayAuth,
) -> std::io::Result<()> {
    if is_authenticated(req, auth) {
        return redirect_home(stream, None);
    }
    let body = std::str::from_utf8(&req.body).unwrap_or("");
    let (candidate, label) = match serde_json::from_str::<serde_json::Value>(body) {
        Ok(val) => {
            let code = val
                .get("code")
                .or_else(|| val.get("ticket"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_owned();
            let lbl = val
                .get("device")
                .and_then(|x| x.as_str())
                .map(str::to_owned);
            (code, lbl)
        }
        Err(_) => {
            let code = match query_param(body, "code").or_else(|| query_param(body, "ticket")) {
                Some(raw) => decode_form_value(raw),
                None => String::new(),
            };
            let lbl = query_param(body, "device").map(decode_form_value);
            (code, lbl)
        }
    };
    finish_pair(
        stream,
        req,
        &candidate,
        label.as_deref(),
        policy,
        auth,
        true,
    )
}

fn is_authenticated(req: &HttpRequest, auth: &GatewayAuth) -> bool {
    req.session_cookie
        .as_deref()
        .is_some_and(|tok| auth.verify_session_cookie(tok).is_some())
}

fn finish_pair(
    stream: &mut TcpStream,
    req: &HttpRequest,
    candidate: &str,
    label: Option<&str>,
    policy: &AllowPolicy,
    auth: &GatewayAuth,
    from_post: bool,
) -> std::io::Result<()> {
    match auth.consume_ticket(candidate, label) {
        ConsumeResult::Paired(cookie_val) => {
            let secure = if policy.public_origin_is_https || req.https_proto {
                "; Secure"
            } else {
                ""
            };
            let set_cookie = format!(
                "Set-Cookie: milieu_session={cookie_val}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_MAX_AGE_SECS}{secure}\r\n"
            );
            redirect_home(stream, Some(&set_cookie))
        }
        ConsumeResult::RateLimited(retry_s) => {
            let msg = format!("Too many failed pairing attempts. Try again in {retry_s} s.");
            if req.accept_html {
                let html = render_pair_gate_html(Some(candidate), Some(&msg));
                let extra = format!("Retry-After: {retry_s}\r\n");
                return write_response(
                    stream,
                    "429 Too Many Requests",
                    "text/html; charset=utf-8",
                    &extra,
                    html.as_bytes(),
                );
            }
            let extra = format!("Retry-After: {retry_s}\r\n");
            let body = format!(
                "{{\"ok\":false,\"error\":{{\"code\":\"rate_limited\",\"detail\":\"{msg}\"}}}}"
            );
            write_response(
                stream,
                "429 Too Many Requests",
                "application/json; charset=utf-8",
                &extra,
                body.as_bytes(),
            )
        }
        ConsumeResult::Invalid => {
            let msg = if from_post {
                "Invalid, expired, or already-used pairing code."
            } else {
                "Invalid, expired, or already-used pairing ticket."
            };
            if req.accept_html {
                let html = render_pair_gate_html(Some(candidate), Some(msg));
                return write_response(
                    stream,
                    "403 Forbidden",
                    "text/html; charset=utf-8",
                    "",
                    html.as_bytes(),
                );
            }
            write_json_err(stream, "403 Forbidden", "invalid_ticket", msg)
        }
    }
}

fn redirect_home(stream: &mut TcpStream, set_cookie: Option<&str>) -> std::io::Result<()> {
    let mut extra = String::from("Location: /\r\n");
    if let Some(cookie) = set_cookie {
        extra.push_str(cookie);
    }
    write_response(
        stream,
        "302 Found",
        "text/plain; charset=utf-8",
        &extra,
        b"",
    )
}
