//! Atomic session lifecycle (`new`, `switch`) and model catalog HTTP routes.

use std::net::TcpStream;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hexcore_protocol::{
    ControlCommand, RequestOp, ResponseBody, ResponseResult, SessionInfo, Submission,
    SubmissionKind, decode_request, push_json_escaped,
};

use crate::daemon::{DaemonHub, next_request_id};
use crate::http::{HttpRequest, write_response};
use crate::routes::{proxy_primary_op, status_for_body, write_json_err};
use crate::session_meta::{disambiguate_slug, prompt_to_slug, sanitize_session_slug};

pub(crate) fn handle_list_models(
    stream: &mut TcpStream,
    daemon: &DaemonHub,
) -> std::io::Result<()> {
    proxy_primary_op(stream, daemon, RequestOp::ListModels)
}

pub(crate) fn fetch_sessions(daemon: &DaemonHub) -> Option<(String, Vec<SessionInfo>)> {
    match daemon.send_primary(RequestOp::ListSessions) {
        Ok((raw, env)) => match env.body {
            ResponseBody::Ok(ResponseResult::ListSessions { sessions }) => Some((raw, sessions)),
            _ => None,
        },
        Err(_) => None,
    }
}

pub(crate) fn ensure_active_session(
    daemon: &DaemonHub,
    target_wid: u128,
    sessions: &[SessionInfo],
) {
    let Some(target) = sessions.iter().find(|s| s.work_item_id == target_wid) else {
        return;
    };
    if target.active {
        return;
    }
    let active_wid = sessions
        .iter()
        .find(|s| s.active)
        .map_or_else(|| daemon.default_work_item_id(), |s| s.work_item_id);
    let op = RequestOp::Submit {
        submission: Submission {
            request_id: u128::from(next_request_id()),
            work_item_id: active_wid,
            kind: SubmissionKind::Control {
                command: ControlCommand::SessionSwitch {
                    name: target.name.clone(),
                },
            },
        },
    };
    if let Err(err) = daemon.send_primary(op) {
        eprintln!("milieu-gateway: auto session_switch failed: {err}");
    }
}

pub(crate) fn handle_new_session(
    stream: &mut TcpStream,
    req: &HttpRequest,
    daemon: &DaemonHub,
) -> std::io::Result<()> {
    let (requested_name, prompt_hint) = match serde_json::from_slice::<serde_json::Value>(&req.body)
    {
        Ok(v) => (
            v.get("name")
                .and_then(|n| n.as_str())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
            v.get("prompt")
                .and_then(|n| n.as_str())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
        ),
        Err(_) => (None, None),
    };

    let Some((_, before)) = fetch_sessions(daemon) else {
        return write_json_err(
            stream,
            "502 Bad Gateway",
            "daemon_unavailable",
            "failed to list sessions",
        );
    };

    let name = match requested_name {
        Some(n) => n,
        None => {
            let base = match prompt_hint.as_deref() {
                Some(p) => prompt_to_slug(p),
                None => {
                    let secs = match SystemTime::now().duration_since(UNIX_EPOCH) {
                        Ok(d) => d.as_secs(),
                        Err(_) => 1,
                    };
                    format!("session-{secs}")
                }
            };
            disambiguate_slug(&base, &before)
        }
    };
    if name.len() > 64 {
        return write_json_err(
            stream,
            "400 Bad Request",
            "bad_request",
            "session name exceeds 64 bytes",
        );
    }

    let active_wid = before
        .iter()
        .find(|s| s.active)
        .map_or_else(|| daemon.default_work_item_id(), |s| s.work_item_id);

    let op = RequestOp::Submit {
        submission: Submission {
            request_id: u128::from(next_request_id()),
            work_item_id: active_wid,
            kind: SubmissionKind::Control {
                command: ControlCommand::SessionNew { name: name.clone() },
            },
        },
    };
    match daemon.send_primary(op) {
        Ok((_, env)) => {
            if let ResponseBody::Err(err) = env.body {
                let detail = err.detail.as_deref().unwrap_or("session_new rejected");
                return write_json_err(stream, "409 Conflict", err.code().as_str(), detail);
            }
        }
        Err(err) => {
            return write_json_err(
                stream,
                "502 Bad Gateway",
                "daemon_unavailable",
                &err.to_string(),
            );
        }
    }

    let clean = sanitize_session_slug(&name);
    let known_ids: Vec<u128> = before.iter().map(|s| s.work_item_id).collect();
    if let Some(found) = wait_for_session_activation(daemon, &name, &clean, &known_ids) {
        if let Some(p) = prompt_hint.as_deref() {
            daemon.meta().record_prompt_title(found.work_item_id, p);
        }
        let mut body = String::from("{\"ok\":true,\"work_item_id\":\"");
        body.push_str(&found.work_item_id.to_string());
        body.push_str("\",\"name\":\"");
        push_json_escaped(&mut body, &found.name);
        body.push_str("\"}");
        return write_response(
            stream,
            "200 OK",
            "application/json; charset=utf-8",
            "",
            body.as_bytes(),
        );
    }

    write_json_err(
        stream,
        "504 Gateway Timeout",
        "session_pending",
        "session_new accepted but new session did not appear in list_sessions yet",
    )
}

fn wait_for_session_activation(
    daemon: &DaemonHub,
    raw_name: &str,
    clean_slug: &str,
    known_ids: &[u128],
) -> Option<SessionInfo> {
    for attempt in 0..10u8 {
        if let Some((_raw, after)) = fetch_sessions(daemon) {
            let matched = after
                .iter()
                .find(|s| !known_ids.contains(&s.work_item_id))
                .or_else(|| {
                    after
                        .iter()
                        .find(|s| s.active && (s.name == raw_name || s.name == clean_slug))
                })
                .or_else(|| {
                    after
                        .iter()
                        .find(|s| s.name == raw_name || s.name == clean_slug)
                });
            if let Some(found) = matched {
                return Some(found.clone());
            }
        }
        if attempt < 9 {
            thread::sleep(Duration::from_millis(40));
        }
    }
    None
}

pub(crate) fn handle_switch_session(
    stream: &mut TcpStream,
    req: &HttpRequest,
    daemon: &DaemonHub,
) -> std::io::Result<()> {
    let val: serde_json::Value = match serde_json::from_slice(&req.body) {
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
    let want_name = val
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let want_wid = val
        .get("work_item_id")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<u128>().ok());

    let Some((_, sessions)) = fetch_sessions(daemon) else {
        return write_json_err(
            stream,
            "502 Bad Gateway",
            "daemon_unavailable",
            "failed to list sessions",
        );
    };
    let target = sessions.iter().find(|s| {
        want_name.is_some_and(|n| s.name == n) || want_wid.is_some_and(|w| s.work_item_id == w)
    });
    let Some(target) = target else {
        return write_json_err(stream, "404 Not Found", "not_found", "session not found");
    };
    ensure_active_session(daemon, target.work_item_id, &sessions);

    let mut body = String::from("{\"ok\":true,\"work_item_id\":\"");
    body.push_str(&target.work_item_id.to_string());
    body.push_str("\",\"name\":\"");
    push_json_escaped(&mut body, &target.name);
    body.push_str("\"}");
    write_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        "",
        body.as_bytes(),
    )
}

pub(crate) fn handle_submit(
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
            "body must be object",
        );
    };
    if !obj.contains_key("request_id") || obj.get("request_id").is_some_and(|v| v.is_null()) {
        obj.insert(
            String::from("request_id"),
            serde_json::Value::String(next_request_id().to_string()),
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
    let sub_copy = match &env.op {
        RequestOp::Submit { submission } => Some(submission.clone()),
        _ => None,
    };
    match daemon.send_primary(env.op) {
        Ok((raw, resp)) => {
            if matches!(resp.body, ResponseBody::Ok(_))
                && let Some(sub) = sub_copy
            {
                daemon.meta().record_submission(&sub);
            }
            let status = status_for_body(&resp.body);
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
