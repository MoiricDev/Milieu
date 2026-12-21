//! HexCore `SequencedEvent` to Tau JSON-lines translation.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use hexcore_protocol::{ApprovalPayload, EventPayload, SequencedEvent};

use crate::projection::{StreamProjection, classify_tool_scope};
use crate::projection_types::format_uusd_cost_label;
use crate::tau_snapshot::{encode_tau_messages_snapshot, push_quoted};

/// Translates one [`SequencedEvent`] into zero or more Tau JSON-lines frames.
#[must_use]
pub fn translate_hexcore_event_to_tau(
    ev: &SequencedEvent,
    projection: &StreamProjection,
) -> Vec<String> {
    match &ev.payload {
        EventPayload::TurnStarted { turn_id } => {
            vec![format!(r#"{{"type":"turn_started","turn_id":{turn_id}}}"#)]
        }
        EventPayload::TextDelta { turn_id, delta } => {
            let mut out = format!(r#"{{"type":"text_delta","turn_id":{turn_id},"delta":"#);
            push_quoted(&mut out, delta);
            out.push_str(r#","provisional":true}"#);
            vec![out]
        }
        EventPayload::ReasoningDelta { turn_id, delta } => {
            let mut out = format!(r#"{{"type":"reasoning_delta","turn_id":{turn_id},"delta":"#);
            push_quoted(&mut out, delta);
            out.push_str(r#","provisional":true}"#);
            vec![out]
        }
        EventPayload::ToolProgress {
            tool_call_id,
            preview,
        } => {
            let mut out =
                format!(r#"{{"type":"tool_progress","tool_call_id":{tool_call_id},"preview":"#);
            push_quoted(&mut out, preview);
            out.push('}');
            vec![out]
        }
        EventPayload::ToolCallCard {
            turn_id,
            running,
            call_id,
            tool_name,
            args_preview,
            exit_code,
            duration_ms,
            stdout_sha256: _,
            diff_preview: _,
            output_preview,
            truncated,
        } => {
            let mut out = format!(
                r#"{{"type":"tool_call","turn_id":{turn_id},"running":{running},"call_id":"#
            );
            push_quoted(&mut out, call_id);
            out.push_str(r#","tool_name":"#);
            push_quoted(&mut out, tool_name);
            out.push_str(r#","args_preview":"#);
            push_quoted(&mut out, args_preview);
            if let Some(code) = exit_code {
                out.push_str(&format!(r#","exit_code":{code}"#));
            }
            if let Some(ms) = duration_ms {
                out.push_str(&format!(r#","duration_ms":{ms}"#));
            }
            out.push_str(r#","output_preview":"#);
            push_quoted(&mut out, output_preview);
            if let Some(tr) = truncated {
                out.push_str(r#","truncated":{"spilled_ref":"#);
                push_quoted(&mut out, &tr.spilled_ref);
                out.push_str(&format!(r#","omitted_bytes":{}}}"#, tr.omitted_bytes));
            }
            out.push('}');
            vec![out]
        }
        EventPayload::WorkflowProgress {
            turn_id,
            workflow,
            label,
            completed_steps,
            total_steps,
            steps,
        } => {
            let mut out =
                format!(r#"{{"type":"workflow_progress","turn_id":{turn_id},"workflow":"#);
            push_quoted(&mut out, workflow);
            out.push_str(r#","label":"#);
            push_quoted(&mut out, label);
            out.push_str(&format!(
                r#","completed_steps":{completed_steps},"total_steps":{total_steps},"steps":["#
            ));
            for (idx, step) in steps.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(r#"{"name":"#);
                push_quoted(&mut out, &step.label);
                out.push_str(r#","status":"#);
                push_quoted(&mut out, step.state.as_str());
                out.push('}');
            }
            out.push_str("]}");
            vec![out]
        }
        EventPayload::EvidencePublished {
            turn_id,
            title,
            summary,
            ..
        } => {
            let mut out = format!(r#"{{"type":"evidence","turn_id":{turn_id},"title":"#);
            push_quoted(&mut out, title);
            out.push_str(r#","summary":"#);
            push_quoted(&mut out, summary);
            out.push('}');
            vec![out]
        }
        EventPayload::RuntimeTelemetry {
            turn_id,
            total_tokens,
            input_tokens,
            cached_tokens,
            output_tokens,
            tokens_per_sec,
            zone2_ctx_pct,
            turn_cost_uusd,
            ..
        } => {
            let cost_label = format_uusd_cost_label(*turn_cost_uusd);
            let mut out = format!(
                r#"{{"type":"telemetry","turn_id":{turn_id},"total_tokens":{total_tokens},"input_tokens":{input_tokens},"cached_tokens":{cached_tokens},"output_tokens":{output_tokens},"tokens_per_sec":{tokens_per_sec},"zone2_ctx_pct":{zone2_ctx_pct},"cost_label":"#
            );
            push_quoted(&mut out, &cost_label);
            out.push('}');
            vec![out]
        }
        EventPayload::TurnParked {
            turn_id,
            reason_summary,
            expires_ms,
            approval,
        } => vec![encode_turn_parked(
            ev.seq,
            *turn_id,
            reason_summary,
            *expires_ms,
            approval,
        )],
        EventPayload::ControlApplied {
            ok,
            active_session,
            summary,
            active_work_item_id,
            ..
        } => {
            let mut out = format!(r#"{{"type":"control_applied","ok":{ok},"active_session":"#);
            push_quoted(&mut out, active_session);
            out.push_str(&format!(
                r#","active_work_item_id":"{active_work_item_id}","summary":"#
            ));
            push_quoted(&mut out, summary);
            out.push('}');
            vec![out]
        }
        EventPayload::BackpressureNotice { dropped_or_lagged } => {
            vec![format!(
                r#"{{"type":"status","level":"warn","message":"backpressure: {dropped_or_lagged} events lagged"}}"#
            )]
        }
        EventPayload::Retract { .. } => vec![encode_tau_messages_snapshot(projection)],
        EventPayload::TurnStopped { turn_id, reason } => {
            let mut out = format!(r#"{{"type":"turn_stopped","turn_id":{turn_id},"reason":"#);
            push_quoted(&mut out, reason.as_str());
            out.push('}');
            vec![out]
        }
        EventPayload::TurnDone {
            turn_id,
            success,
            stop_reason,
            pending_soft_interrupts,
            status,
        } => {
            let cost_label = projection.format_cost_label();
            let mut out = format!(
                r#"{{"type":"turn_done","turn_id":{turn_id},"success":{success},"stop_reason":"#
            );
            push_quoted(&mut out, stop_reason.as_str());
            out.push_str(r#","status":"#);
            push_quoted(&mut out, status.as_str());
            out.push_str(&format!(
                r#","pending_soft_interrupts":{pending_soft_interrupts},"cost_label":"#
            ));
            push_quoted(&mut out, &cost_label);
            out.push('}');
            vec![out]
        }
        EventPayload::SoftInterrupt {
            source,
            client_id,
            note,
        } => {
            let mut out = String::from(r#"{"type":"soft_interrupt","source":"#);
            push_quoted(&mut out, source.as_str());
            if let Some(cid) = client_id {
                out.push_str(r#","client_id":"#);
                push_quoted(&mut out, cid);
            }
            out.push_str(r#","note":"#);
            push_quoted(&mut out, note);
            out.push('}');
            vec![out]
        }
        EventPayload::Gated => {
            vec![String::from(
                r#"{"type":"status","level":"info","message":"gated"}"#,
            )]
        }
    }
}

fn encode_turn_parked(
    seq: u64,
    turn_id: u64,
    reason_summary: &str,
    expires_ms: Option<u64>,
    approval: &ApprovalPayload,
) -> String {
    let mut out =
        format!(r#"{{"type":"approval_required","seq":{seq},"turn_id":{turn_id},"reason":"#);
    push_quoted(&mut out, reason_summary);
    if let Some(exp) = expires_ms {
        out.push_str(&format!(r#","expires_ms":{exp}"#));
    }
    out.push_str(r#","tool_name":"#);
    push_quoted(&mut out, &approval.tool_name);
    out.push_str(r#","rule_id":"#);
    push_quoted(&mut out, &approval.rule_id);
    out.push_str(r#","canonical_args_json":"#);
    push_quoted(&mut out, &approval.canonical_args_json);
    out.push_str(r#","confirm_prompt":"#);
    push_quoted(&mut out, &approval.confirm_prompt);
    if let Some(path) = &approval.target_path {
        out.push_str(r#","target_path":"#);
        push_quoted(&mut out, path);
    }
    if let Some(diff) = &approval.unified_diff {
        out.push_str(r#","unified_diff":"#);
        push_quoted(&mut out, diff);
    }
    if let Some(cmd) = &approval.command_preview {
        out.push_str(r#","command_preview":"#);
        push_quoted(&mut out, cmd);
    }
    if let Some(scope) = classify_tool_scope(&approval.tool_name) {
        out.push_str(r#","valid_session_scope":"#);
        push_quoted(&mut out, scope.as_str());
    }
    out.push_str(r#","digest":"#);
    push_quoted(&mut out, &approval.digest);
    out.push('}');
    out
}
