//! Snapshot stream record SSR: handoff collapse, paired tool rows, thought/steer/compaction/evidence.

use std::collections::{BTreeMap, BTreeSet};

use hexcore_protocol::json::Json;

use crate::diff_deck::push_html_escaped;
use crate::session_meta::EvidenceItem;
use crate::web_inspector::parse_evidence_json;
use crate::web_meta::{
    compact_tool_preview, format_tool_detail, json_as_i64, split_handoff_preamble,
};
use crate::web_visual::{
    PendingToolRow, flush_tool_burst, is_collapsible_read_tool, push_assistant_body_with_visuals,
    push_single_tool_row, try_push_emit_visual_tool_html, try_push_visual_evidence_html,
};
use crate::web_warrant::push_parked_card;

pub(crate) fn push_snapshot_records(html: &mut String, snap: Option<&Json>) -> bool {
    let Some(doc) = snap else {
        return false;
    };
    let mut any = false;
    let mut last_asst_text: Option<&str> = None;
    let mut read_burst: Vec<PendingToolRow> = Vec::new();
    if let Some(records) = doc.field("visible_records").and_then(Json::as_array) {
        let (proposed, settled_ids) = index_tool_records(records);
        for rec in records {
            match rec.field("kind").and_then(Json::as_str) {
                Some("user_message") => {
                    flush_tool_burst(html, &mut read_burst);
                    any = true;
                    push_user_record(html, rec);
                }
                Some("assistant_message") => {
                    flush_tool_burst(html, &mut read_burst);
                    any = true;
                    last_asst_text = push_assistant_record(html, rec);
                }
                Some("tool_call_proposed") => {
                    if let Some(tid) = rec.field("tool_call_id").and_then(Json::as_u64)
                        && !settled_ids.contains(&tid)
                    {
                        flush_tool_burst(html, &mut read_burst);
                        any = true;
                        let name = rec
                            .field("tool_name")
                            .and_then(Json::as_str)
                            .unwrap_or("tool");
                        let args = rec
                            .field("concrete_args_json")
                            .and_then(Json::as_str)
                            .unwrap_or("");
                        let row = PendingToolRow {
                            call_id: format!("tc-{tid}"),
                            name: name.to_owned(),
                            preview: args.to_owned(),
                            detail: args.to_owned(),
                            running: true,
                            is_err: false,
                        };
                        push_single_tool_row(html, &row);
                    }
                }
                Some("tool_call_settled") => {
                    any = true;
                    let tid = rec.field("tool_call_id").and_then(Json::as_u64);
                    let (name, args) = tid
                        .and_then(|id| proposed.get(&id).copied())
                        .unwrap_or(("tool", ""));
                    let preview = rec
                        .field("inline_preview")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    let handle_ref = rec.field("handle_ref").and_then(Json::as_str);
                    let is_err = is_tool_result_error(rec, preview);
                    if name == "emit_visual" && !is_err {
                        flush_tool_burst(html, &mut read_burst);
                        if try_push_emit_visual_tool_html(html, name, preview) {
                            continue;
                        }
                    }
                    let row = PendingToolRow {
                        call_id: tid.map_or_else(|| String::from("tool"), |id| format!("tc-{id}")),
                        name: name.to_owned(),
                        preview: compact_tool_preview(args, preview),
                        detail: format_tool_detail(args, preview, handle_ref),
                        running: false,
                        is_err,
                    };
                    if is_collapsible_read_tool(&row) {
                        read_burst.push(row);
                    } else {
                        flush_tool_burst(html, &mut read_burst);
                        push_single_tool_row(html, &row);
                    }
                }
                Some("steer_injected") => {
                    flush_tool_burst(html, &mut read_burst);
                    any = true;
                    let content = rec.field("content").and_then(Json::as_str).unwrap_or("");
                    html.push_str("<article class=\"msg msg-steer\"><div class=\"meta mono warn-txt\">Steer</div><div class=\"msg-body\">");
                    push_html_escaped(html, content);
                    html.push_str("</div></article>");
                }
                Some("compaction_summary") => {
                    flush_tool_burst(html, &mut read_burst);
                    any = true;
                    let text = rec
                        .field("summary_text")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    let cov = rec
                        .field("covered_through_event")
                        .and_then(Json::as_u64)
                        .map_or_else(String::new, |n| format!("through seq {n}"));
                    html.push_str("<details class=\"tool-row\" data-role=\"compaction\"><summary class=\"tool-summary\"><span class=\"meta mono\">Context compacted</span><span class=\"meta mono tool-preview\">");
                    push_html_escaped(html, &cov);
                    html.push_str("</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-detail mono meta\">");
                    push_html_escaped(html, text);
                    html.push_str("</div></details>");
                }
                Some("evidence_published") => {
                    flush_tool_burst(html, &mut read_burst);
                    any = true;
                    if let Some(ev) = parse_evidence_json(rec) {
                        push_evidence_stream_row(html, &ev);
                    }
                }
                _ => {}
            }
        }
    }
    flush_tool_burst(html, &mut read_burst);
    if let Some(inf) = doc.field("in_flight") {
        let text = inf.field("text").and_then(Json::as_str).unwrap_or("");
        let reasoning = inf
            .field("reasoning")
            .and_then(Json::as_str)
            .filter(|s| !s.trim().is_empty());
        let dup_text =
            !text.is_empty() && last_asst_text.is_some_and(|prev| prev.trim() == text.trim());
        if (!text.is_empty() && !dup_text) || reasoning.is_some() {
            any = true;
            html.push_str("<article class=\"msg msg-asst\" data-streaming=\"true\"><div class=\"meta\">Assistant · provisional</div>");
            if let Some(r) = reasoning {
                push_thought_details(html, "Thinking…", r);
            }
            html.push_str("<div class=\"msg-body\" data-role=\"body\">");
            if !dup_text {
                push_html_escaped(html, text);
            }
            html.push_str("</div></article>");
        }
    }
    if let Some(parked) = doc.field("parked") {
        any = true;
        push_parked_card(html, parked);
    }
    any
}

fn push_user_record(html: &mut String, rec: &Json) {
    let content = rec.field("content").and_then(Json::as_str).unwrap_or("");
    if let Some((handoff, prompt)) = split_handoff_preamble(content) {
        html.push_str("<details class=\"tool-row\" data-role=\"handoff\"><summary class=\"tool-summary\"><span class=\"meta mono\">Prior Session Handoff</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-detail mono meta\">");
        push_html_escaped(html, &handoff);
        html.push_str("</div></details>");
        if !prompt.is_empty() {
            html.push_str("<article class=\"msg msg-user\"><div class=\"meta\">Prompt</div><div class=\"msg-body\">");
            push_html_escaped(html, &prompt);
            html.push_str("</div></article>");
        }
    } else {
        html.push_str(
            "<article class=\"msg msg-user\"><div class=\"meta\">Prompt</div><div class=\"msg-body\">",
        );
        push_html_escaped(html, content);
        html.push_str("</div></article>");
    }
}

fn push_assistant_record<'a>(html: &mut String, rec: &'a Json) -> Option<&'a str> {
    let text = rec
        .field("visible_text")
        .and_then(Json::as_str)
        .unwrap_or("");
    let interrupted = rec
        .field("interrupted")
        .and_then(Json::as_bool)
        .is_some_and(|v| v);
    let hdr = if interrupted {
        "Assistant · interrupted"
    } else {
        "Assistant"
    };
    html.push_str("<article class=\"msg msg-asst\"><div class=\"meta\">");
    html.push_str(hdr);
    html.push_str("</div>");
    if let Some(reasoning) = rec
        .field("reasoning_content")
        .and_then(Json::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        push_thought_details(html, "Thought", reasoning);
    }
    html.push_str("<div class=\"msg-body\">");
    push_assistant_body_with_visuals(html, text);
    html.push_str("</div></article>");
    Some(text)
}

fn push_thought_details(html: &mut String, label: &str, text: &str) {
    html.push_str("<details class=\"tool-row\" data-role=\"thinking\"><summary class=\"tool-summary\"><span class=\"meta mono\">");
    push_html_escaped(html, label);
    html.push_str("</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-detail mono meta\">");
    push_html_escaped(html, text);
    html.push_str("</div></details>");
}

fn push_evidence_stream_row(html: &mut String, ev: &EvidenceItem) {
    if try_push_visual_evidence_html(html, ev) {
        return;
    }
    let cls = if ev.admission == "checked" {
        "ok-txt"
    } else {
        "warn-txt"
    };
    html.push_str(
        "<details class=\"tool-row\" data-role=\"evidence\"><summary class=\"tool-summary\"><span class=\"",
    );
    html.push_str(cls);
    html.push_str("\">◈</span><span class=\"mono tool-name\">");
    push_html_escaped(html, &ev.title);
    html.push_str("</span><span class=\"meta mono tool-preview\">");
    push_html_escaped(html, &ev.summary);
    html.push_str("</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-detail mono meta\">");
    push_html_escaped(html, &ev.admission);
    if let Some(ex) = &ev.exit_label {
        html.push_str(" · ");
        push_html_escaped(html, ex);
    }
    if let Some(aref) = &ev.artifact_ref {
        html.push_str(" · ");
        push_html_escaped(html, aref);
    }
    html.push('\n');
    push_html_escaped(html, &ev.summary);
    html.push_str("</div></details>");
}

pub(crate) fn index_tool_records(records: &[Json]) -> (BTreeMap<u64, (&str, &str)>, BTreeSet<u64>) {
    let mut proposed = BTreeMap::new();
    let mut settled = BTreeSet::new();
    for rec in records {
        match rec.field("kind").and_then(Json::as_str) {
            Some("tool_call_proposed") => {
                if let Some(id) = rec.field("tool_call_id").and_then(Json::as_u64) {
                    let name = rec
                        .field("tool_name")
                        .and_then(Json::as_str)
                        .unwrap_or("tool");
                    let args = rec
                        .field("concrete_args_json")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    proposed.insert(id, (name, args));
                }
            }
            Some("tool_call_settled") => {
                if let Some(id) = rec.field("tool_call_id").and_then(Json::as_u64) {
                    settled.insert(id);
                }
            }
            _ => {}
        }
    }
    (proposed, settled)
}

pub(crate) fn is_tool_result_error(rec: &Json, preview: &str) -> bool {
    if rec.field("is_error").and_then(Json::as_bool) == Some(true) {
        return true;
    }
    if let Some(code) = rec.field("exit_code").and_then(json_as_i64)
        && code != 0
    {
        return true;
    }
    if let Ok(parsed) = Json::parse(preview) {
        if parsed.field("ok").and_then(Json::as_bool) == Some(false) {
            return true;
        }
        if let Some(code) = parsed.field("exit_code").and_then(json_as_i64)
            && code != 0
        {
            return true;
        }
        if let Some(code) = parsed
            .field("execution_receipt")
            .and_then(|r| r.field("exit_code"))
            .and_then(json_as_i64)
            && code != 0
        {
            return true;
        }
    }
    preview.contains("\"ok\":false") || preview.contains("\"ok\": false")
}
