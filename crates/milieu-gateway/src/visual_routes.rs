//! Authenticated `POST /api/v1/visual/render` endpoint backed by `graph-ir` + `milieu-visual`.

use std::net::TcpStream;

use graph_ir::{decode_document, validate_document};
use hexcore_protocol::push_json_escaped;
use milieu_visual::render_visual_html;

use crate::http::{HttpRequest, write_response};
use crate::routes::write_json_err;

pub(crate) const MAX_VISUAL_BODY_BYTES: usize = 32 * 1024;

pub(crate) fn is_known_api_path(path: &str) -> bool {
    matches!(
        path,
        "/.well-known/milieu.json"
            | "/api/v1/snapshot"
            | "/api/v1/sessions"
            | "/api/v1/sessions/new"
            | "/api/v1/sessions/switch"
            | "/api/v1/models"
            | "/api/v1/events"
            | "/api/v1/submit"
            | "/api/v1/visual/render"
    )
}

pub(crate) fn handle_visual_render(
    stream: &mut TcpStream,
    req: &HttpRequest,
) -> std::io::Result<()> {
    if req.body.is_empty() {
        return write_json_err(
            stream,
            "400 Bad Request",
            "empty_body",
            "visual JSON payload required",
        );
    }
    if req.body.len() > MAX_VISUAL_BODY_BYTES {
        return write_json_err(
            stream,
            "413 Payload Too Large",
            "visual_too_large",
            "visual JSON payload exceeds 32 KiB limit",
        );
    }
    let Ok(raw) = std::str::from_utf8(&req.body) else {
        return write_json_err(
            stream,
            "400 Bad Request",
            "bad_utf8",
            "visual JSON payload must be valid UTF-8",
        );
    };
    let doc = match decode_document(raw) {
        Ok(d) => d,
        Err(err) => {
            return write_json_err(
                stream,
                "400 Bad Request",
                "bad_visual_json",
                &format!("decode_error: {err}"),
            );
        }
    };
    if let Err(errs) = validate_document(&doc) {
        let detail = errs
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return write_json_err(stream, "400 Bad Request", "invalid_visual", &detail);
    }
    let rendered = match render_visual_html(&doc) {
        Ok(html) => html,
        Err(err) => {
            return write_json_err(stream, "400 Bad Request", "render_failed", &err.to_string());
        }
    };
    let mut body = String::with_capacity(rendered.len() + 64);
    body.push_str("{\"ok\":true,\"kind\":\"");
    push_json_escaped(&mut body, doc.spec.kind_str());
    body.push_str("\",\"html\":\"");
    push_json_escaped(&mut body, &rendered);
    body.push_str("\"}");
    write_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        "",
        body.as_bytes(),
    )
}
