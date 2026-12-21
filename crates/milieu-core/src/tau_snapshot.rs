//! Tau `ok`, `error`, and `messages` snapshot wire encoders.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use hexcore_protocol::{VisibleRecordKind, push_json_escaped};

use crate::projection::StreamProjection;

/// Encodes a successful Tau acknowledgment (`{"type":"ok"}`).
#[must_use]
pub fn encode_tau_ok() -> String {
    String::from(r#"{"type":"ok"}"#)
}

/// Encodes a deterministic Tau error envelope (`{"type":"error","message":...}`).
#[must_use]
pub fn encode_tau_error(message: &str) -> String {
    let mut out = String::with_capacity(message.len() + 32);
    out.push_str(r#"{"type":"error","message":"#);
    push_quoted(&mut out, message);
    out.push('}');
    out
}

/// Encodes the full current message list from `projection` as `{"type":"messages","messages":[...]}`.
#[must_use]
pub fn encode_tau_messages_snapshot(projection: &StreamProjection) -> String {
    let mut out = String::with_capacity(256);
    out.push_str(r#"{"type":"messages","messages":["#);
    let mut first = true;
    let mut seen_assistant_turns: Vec<u64> = Vec::new();

    for rec in projection.visible_records() {
        if !first {
            out.push(',');
        }
        first = false;
        match &rec.payload {
            VisibleRecordKind::UserMessage { content } => {
                out.push_str(r#"{"role":"user","content":"#);
                push_quoted(&mut out, content);
                out.push_str(r#","provisional":false}"#);
            }
            VisibleRecordKind::SteerInjected { content, .. } => {
                out.push_str(r#"{"role":"user","content":"#);
                push_quoted(&mut out, content);
                out.push_str(r#","steer":true,"provisional":false}"#);
            }
            VisibleRecordKind::AssistantMessage {
                visible_text,
                reasoning_content,
                interrupted,
            } => {
                if let Some(tid) = rec.turn_id {
                    seen_assistant_turns.push(tid);
                }
                out.push_str(r#"{"role":"assistant","content":"#);
                push_quoted(&mut out, visible_text);
                if let Some(r) = reasoning_content {
                    out.push_str(r#","reasoning":"#);
                    push_quoted(&mut out, r);
                }
                out.push_str(&format!(
                    r#","interrupted":{interrupted},"provisional":false}}"#
                ));
            }
            VisibleRecordKind::ToolCallProposed {
                tool_call_id,
                tool_name,
                concrete_args_json,
            } => {
                out.push_str(&format!(
                    r#"{{"role":"tool_call","tool_call_id":{tool_call_id},"tool_name":"#
                ));
                push_quoted(&mut out, tool_name);
                out.push_str(r#","arguments":"#);
                push_quoted(&mut out, concrete_args_json);
                out.push_str(r#","provisional":false}"#);
            }
            VisibleRecordKind::ToolCallSettled {
                tool_call_id,
                inline_preview,
                is_error,
                ..
            } => {
                out.push_str(&format!(
                    r#"{{"role":"tool_result","tool_call_id":{tool_call_id},"content":"#
                ));
                push_quoted(&mut out, inline_preview);
                out.push_str(&format!(r#","is_error":{is_error},"provisional":false}}"#));
            }
            VisibleRecordKind::CompactionSummary { summary_text, .. } => {
                out.push_str(r#"{"role":"system","content":"#);
                push_quoted(&mut out, summary_text);
                out.push_str(r#","provisional":false}"#);
            }
        }
    }

    for turn in projection.committed_turns() {
        if seen_assistant_turns.contains(&turn.turn_id) {
            continue;
        }
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(r#"{"role":"assistant","content":"#);
        push_quoted(&mut out, &turn.text);
        if !turn.reasoning.is_empty() {
            out.push_str(r#","reasoning":"#);
            push_quoted(&mut out, &turn.reasoning);
        }
        out.push_str(r#","provisional":false}"#);
    }

    if projection.is_provisional()
        || !projection.provisional_text().is_empty()
        || !projection.provisional_reasoning().is_empty()
    {
        if !first {
            out.push(',');
        }
        out.push_str(r#"{"role":"assistant","content":"#);
        push_quoted(&mut out, projection.provisional_text());
        if !projection.provisional_reasoning().is_empty() {
            out.push_str(r#","reasoning":"#);
            push_quoted(&mut out, projection.provisional_reasoning());
        }
        if let Some(turn_id) = projection.active_turn_id() {
            out.push_str(&format!(r#","turn_id":{turn_id}"#));
        }
        out.push_str(r#","provisional":true}"#);
    }

    out.push_str("]}");
    out
}

pub(crate) fn push_quoted(out: &mut String, s: &str) {
    out.push('"');
    push_json_escaped(out, s);
    out.push('"');
}
