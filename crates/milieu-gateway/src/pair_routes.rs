//! HTTP pairing endpoints (`GET /pair?ticket=...` and `POST /pair` short code form).

use std::net::TcpStream;

use crate::auth::GatewayAuth;
use crate::http::{HttpRequest, query_param, write_response};
use crate::policy::AllowPolicy;
use crate::routes::write_json_err;

pub(crate) fn handle_pair(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &GatewayAuth,
) -> std::io::Result<()> {
    let ticket = query_param(&req.query, "ticket")
        .or_else(|| query_param(&req.query, "code"))
        .unwrap_or("");
    let label = query_param(&req.query, "device");
    finish_pair(stream, ticket, label, policy, req.https_proto, auth, false)
}

pub(crate) fn handle_pair_post(
    stream: &mut TcpStream,
    req: &HttpRequest,
    policy: &AllowPolicy,
    auth: &GatewayAuth,
) -> std::io::Result<()> {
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
            let code = query_param(body, "code")
                .or_else(|| query_param(body, "ticket"))
                .unwrap_or("")
                .to_owned();
            let lbl = query_param(body, "device").map(str::to_owned);
            (code, lbl)
        }
    };
    finish_pair(
        stream,
        &candidate,
        label.as_deref(),
        policy,
        req.https_proto,
        auth,
        true,
    )
}

fn finish_pair(
    stream: &mut TcpStream,
    candidate: &str,
    label: Option<&str>,
    policy: &AllowPolicy,
    https_proto: bool,
    auth: &GatewayAuth,
    from_post: bool,
) -> std::io::Result<()> {
    let Some(cookie_val) = auth.consume_ticket(candidate, label) else {
        return write_json_err(
            stream,
            "403 Forbidden",
            "invalid_ticket",
            if from_post {
                "invalid, expired, or replayed pairing code"
            } else {
                "invalid, expired, or replayed pairing ticket"
            },
        );
    };
    let secure = if policy.public_origin_is_https || https_proto {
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
