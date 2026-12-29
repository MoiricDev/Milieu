//! Server-rendered Inspector panels (Trace, Evidence, Runs) and telemetry formatting.

use hexcore_protocol::json::Json;

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::session_meta::EvidenceItem;
use crate::web::short_id;
use crate::web_meta::{
    SessionRenderMeta, ToolRunSummary, compact_tool_preview, json_as_i64, kv_pct_bucket,
};
use crate::web_records::{index_tool_records, is_tool_result_error};
use crate::web_settings::push_settings_controls_html;

pub(crate) fn push_inspector(
    html: &mut String,
    wid: u128,
    cursor_seq: u64,
    turn_status: &str,
    is_home: bool,
    meta: &SessionRenderMeta,
) {
    let wid_txt = if is_home {
        String::from("—")
    } else {
        format!("#{}", short_id(&wid.to_string()))
    };
    html.push_str(
        "<aside class=\"wb-inspector\" aria-label=\"Inspector\">\
<div class=\"wb-pane-hdr wb-tabs\" role=\"tablist\">\
<button type=\"button\" role=\"tab\" class=\"wb-tab is-active\" data-itab=\"trace\" aria-selected=\"true\">Trace</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"perf\" data-perf-tab=\"1\" aria-selected=\"false\">Perf</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"memory\" aria-selected=\"false\">Memory</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"evidence\" aria-selected=\"false\">Evidence</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"runs\" aria-selected=\"false\">Runs</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"settings\" aria-selected=\"false\">Settings</button>\
</div>\
<div id=\"wb-insp-body\" class=\"wb-scroll wb-insp-body\">\
<div class=\"kv-list\" data-ipanel=\"trace\">",
    );
    push_trace_fields_html(html, &wid_txt, cursor_seq, turn_status, meta, true);
    html.push_str(
        "</div><div class=\"kv-list\" data-ipanel=\"perf\" data-perf-panel=\"1\" hidden>",
    );
    let perf_seed = crate::web_perf_seed::build_perf_turns_seed_json(&meta.evidence);
    crate::web_perf_render::push_perf_panel_with_seed_html(
        html,
        &meta.perf,
        Some(&perf_seed),
        is_home,
        true,
    );
    html.push_str("</div><div class=\"kv-list\" data-ipanel=\"memory\" hidden>");
    push_memory_panel_html(html, meta.latent_memory.as_ref(), is_home, true);
    html.push_str("</div><div class=\"kv-list\" data-ipanel=\"evidence\" hidden>");
    push_evidence_list_html(html, &meta.evidence, true);
    html.push_str("</div><div class=\"kv-list\" data-ipanel=\"runs\" hidden>");
    push_runs_list_html(html, &meta.runs, is_home, true);
    html.push_str("</div><div class=\"kv-list\" data-ipanel=\"settings\" hidden>");
    push_settings_controls_html(html, "wb-set", is_home, meta);
    html.push_str("</div></div></aside>");
}

pub(crate) fn push_trace_fields_html(
    html: &mut String,
    wid_txt: &str,
    cursor_seq: u64,
    turn_status: &str,
    meta: &SessionRenderMeta,
    with_ids: bool,
) {
    let tok_txt = meta
        .tokens
        .map_or_else(|| String::from("—"), |t| t.to_string());
    let kv_txt = meta
        .kv_pct
        .map_or_else(|| String::from("—"), |k| format!("{k}%"));
    let cost_txt = meta
        .cost_uusd
        .map_or_else(|| String::from("—"), format_cost_uusd);
    let pct = kv_pct_bucket(meta.kv_pct);
    let id_seq = if with_ids { " id=\"wb-seq\"" } else { "" };
    let id_state = if with_ids {
        " id=\"wb-turn-state\""
    } else {
        ""
    };
    let id_tok = if with_ids { " id=\"wb-tokens\"" } else { "" };
    let id_kv = if with_ids { " id=\"wb-kv\"" } else { "" };
    let id_cost = if with_ids { " id=\"wb-cost\"" } else { "" };
    let id_bar = if with_ids { " id=\"wb-kv-bar\"" } else { "" };
    let id_prof = if with_ids { " id=\"wb-profile\"" } else { "" };
    let prof_slug = crate::web_settings::normalize_profile_slug(&meta.model_id);
    wfmt(
        html,
        format_args!(
            "<div class=\"kv-row\"><span class=\"meta\">Work item</span><span class=\"mono num\" data-trace-field=\"wid\">{wid_txt}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Profile</span><span{id_prof} class=\"mono\" data-trace-field=\"profile\">{prof_slug}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Cursor seq</span><span{id_seq} class=\"mono num\" data-trace-field=\"seq\">{cursor_seq}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Turn state</span><span{id_state} class=\"mono\" data-trace-field=\"turn-state\">"
        ),
    );
    push_html_escaped(html, turn_status);
    wfmt(
        html,
        format_args!(
            "</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Tokens</span><span{id_tok} class=\"mono num\" data-trace-field=\"tokens\">{tok_txt}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">KV cache</span><span{id_kv} class=\"mono num\" data-trace-field=\"kv\">{kv_txt}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Cost</span><span{id_cost} class=\"mono num\" data-trace-field=\"cost\">{cost_txt}</span></div>\
<div class=\"kv-bar\"><i{id_bar} class=\"kv-bar-fill\" data-trace-field=\"kv-bar\" data-pct=\"{pct}\"></i></div>\
<div class=\"trace-pipeline-slot\" data-trace-pipeline=\"1\"></div>",
        ),
    );
    crate::web_perf_render::push_trace_models_html(html, &meta.perf);
    html.push_str("<div class=\"kv-list\" data-trace-route-list=\"1\">");
    for ev in meta
        .evidence
        .iter()
        .filter(|e| e.title.starts_with("profile ·"))
    {
        push_evidence_card_html(html, ev);
    }
    html.push_str("</div>");
}

fn push_evidence_card_html(html: &mut String, ev: &EvidenceItem) {
    let badge = if ev.admission == "checked" {
        "badge badge-ok mono"
    } else {
        "badge badge-warn mono"
    };
    html.push_str("<div class=\"ev-row\"><div class=\"ev-hdr\"><span class=\"mono ev-title\">");
    push_html_escaped(html, &ev.title);
    wfmt(html, format_args!("</span><span class=\"{badge}\">"));
    push_html_escaped(html, &ev.admission);
    html.push_str("</span></div><div class=\"meta mono ev-sum\">");
    let display_sum = crate::web_title_clean::format_evidence_summary(&ev.title, &ev.summary);
    push_html_escaped(html, &display_sum);
    if let Some(ex) = &ev.exit_label {
        html.push_str(" · ");
        push_html_escaped(html, ex);
    }
    html.push_str("</div></div>");
}

pub(crate) fn push_memory_panel_html(
    html: &mut String,
    mem: Option<&milieu_core::LatentMemorySnapshot>,
    is_home: bool,
    with_id: bool,
) {
    let id_attr = if with_id { " id=\"wb-memory-list\"" } else { "" };
    wfmt(
        html,
        format_args!("<div{id_attr} class=\"kv-list\" data-memory-list=\"1\">"),
    );
    let (gdn, hola, hlpt, dedup, engram, wealth, ville_lbl, ville_cls) = match mem {
        Some(m) => (
            milieu_core::format_bytes_compact(m.gdn_state_bytes),
            m.hola_active_slots.to_string(),
            milieu_core::format_bytes_compact(m.hlpt_shared_kv_bytes),
            m.loop_dedup_pruned_tokens.to_string(),
            milieu_core::format_bps_pct(m.engram_hit_bps),
            milieu_core::format_q16_factor(m.conformal_wealth_q16),
            if m.ville_alarm { "ALARM" } else { "ok" },
            if m.ville_alarm {
                "badge badge-warn mono"
            } else {
                "badge badge-ok mono"
            },
        ),
        None => (
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            if is_home { "—" } else { "idle" },
            "badge mono",
        ),
    };
    wfmt(
        html,
        format_args!(
            "<div class=\"kv-row\"><span class=\"meta\">GDN state</span><span class=\"mono num\" data-mem-field=\"gdn\">{gdn}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">HoLA slots</span><span class=\"mono num\" data-mem-field=\"hola\">{hola}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">HLPT shared KV</span><span class=\"mono num\" data-mem-field=\"hlpt\">{hlpt}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">LoopDedup pruned</span><span class=\"mono num\" data-mem-field=\"dedup\">{dedup}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Engram hit</span><span class=\"mono num\" data-mem-field=\"engram\">{engram}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Conformal wealth</span><span class=\"mono num\" data-mem-field=\"wealth\">{wealth}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Ville alarm</span><span class=\"{ville_cls}\" data-mem-field=\"ville\">{ville_lbl}</span></div>\
</div>"
        ),
    );
}

pub(crate) fn push_evidence_list_html(html: &mut String, items: &[EvidenceItem], with_id: bool) {
    let id_attr = if with_id {
        " id=\"wb-evidence-list\""
    } else {
        ""
    };
    wfmt(
        html,
        format_args!("<div{id_attr} class=\"kv-list\" data-evidence-list=\"1\">"),
    );
    let visible: Vec<&EvidenceItem> = items.iter().filter(|e| e.title != "perf · turn").collect();
    if visible.is_empty() {
        html.push_str(
            "<span class=\"meta wb-empty-note\">No verified citations in this session yet.</span>",
        );
    } else {
        for ev in visible {
            push_evidence_card_html(html, ev);
        }
    }
    html.push_str("</div>");
}

pub(crate) fn push_runs_list_html(
    html: &mut String,
    runs: &[ToolRunSummary],
    is_home: bool,
    with_id: bool,
) {
    let id_attr = if with_id { " id=\"wb-runs-list\"" } else { "" };
    wfmt(
        html,
        format_args!("<div{id_attr} class=\"kv-list\" data-runs-list=\"1\">"),
    );
    if runs.is_empty() {
        let msg = if is_home {
            "Open a session to view runs."
        } else {
            "No tool runs in this session yet."
        };
        wfmt(
            html,
            format_args!("<span class=\"meta wb-empty-note\">{msg}</span>"),
        );
    } else {
        for r in runs {
            let (cls, glyph) = if r.running {
                ("warn-txt", "◐")
            } else if r.is_err {
                ("err-txt", "✕")
            } else {
                ("ok-txt", "✓")
            };
            html.push_str("<button type=\"button\" class=\"run-row\" data-focus-call=\"");
            push_html_escaped(html, &r.call_id);
            wfmt(
                html,
                format_args!(
                    "\"><span class=\"{cls}\">{glyph}</span><span class=\"mono tool-name\">"
                ),
            );
            push_html_escaped(html, &r.tool_name);
            html.push_str("</span><span class=\"meta mono tool-preview\">");
            push_html_escaped(html, &r.preview);
            html.push_str("</span></button>");
        }
    }
    html.push_str("</div>");
}

pub(crate) fn format_top_telemetry(meta: &SessionRenderMeta) -> String {
    let tok = meta
        .tokens
        .map_or_else(|| String::from("—"), |t| t.to_string());
    let kv = meta
        .kv_pct
        .map_or_else(|| String::from("—"), |k| format!("{k}%"));
    let cost = meta
        .cost_uusd
        .map_or_else(|| String::from("—"), format_cost_uusd);
    format!("{tok} tok · KV {kv} · {cost}")
}

fn format_cost_uusd(cost_uusd: u64) -> String {
    let whole = cost_uusd / 1_000_000;
    let frac = (cost_uusd % 1_000_000) / 100;
    format!("${whole}.{frac:04}")
}

pub(crate) fn collect_snapshot_runs(records: Option<&[Json]>) -> Vec<ToolRunSummary> {
    let Some(records) = records else {
        return Vec::new();
    };
    let (proposed, settled) = index_tool_records(records);
    let mut runs = Vec::new();
    for rec in records {
        match rec.field("kind").and_then(Json::as_str) {
            Some("tool_call_proposed") => {
                if let Some(tid) = rec.field("tool_call_id").and_then(Json::as_u64)
                    && !settled.contains(&tid)
                {
                    let name = rec
                        .field("tool_name")
                        .and_then(Json::as_str)
                        .unwrap_or("tool");
                    let args = rec
                        .field("concrete_args_json")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    runs.push(ToolRunSummary {
                        call_id: format!("tc-{tid}"),
                        tool_name: name.to_owned(),
                        preview: compact_tool_preview(args, ""),
                        running: true,
                        is_err: false,
                    });
                }
            }
            Some("tool_call_settled") => {
                let tid = rec.field("tool_call_id").and_then(Json::as_u64);
                let (name, args) = tid
                    .and_then(|id| proposed.get(&id).copied())
                    .unwrap_or(("tool", ""));
                let preview = rec
                    .field("inline_preview")
                    .and_then(Json::as_str)
                    .unwrap_or("");
                runs.push(ToolRunSummary {
                    call_id: tid.map_or_else(|| String::from("tool"), |id| format!("tc-{id}")),
                    tool_name: name.to_owned(),
                    preview: compact_tool_preview(args, preview),
                    running: false,
                    is_err: is_tool_result_error(rec, preview),
                });
            }
            _ => {}
        }
    }
    runs
}

pub(crate) fn collect_snapshot_evidence(snap: Option<&Json>) -> Vec<EvidenceItem> {
    let Some(doc) = snap else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(records) = doc.field("visible_records").and_then(Json::as_array) {
        for rec in records {
            if rec.field("kind").and_then(Json::as_str) == Some("evidence_published")
                && let Some(ev) = parse_evidence_json(rec)
            {
                out.push(ev);
            }
        }
    }
    if let Some(arr) = doc.field("evidence").and_then(Json::as_array) {
        for item in arr {
            if let Some(ev) = parse_evidence_json(item)
                && !out.contains(&ev)
            {
                out.push(ev);
            }
        }
    }
    out
}

pub(crate) fn parse_evidence_json(rec: &Json) -> Option<EvidenceItem> {
    let title = rec.field("title").and_then(Json::as_str)?.to_owned();
    let summary = rec
        .field("summary")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_owned();
    let admission = rec
        .field("admission")
        .and_then(Json::as_str)
        .unwrap_or("checked")
        .to_owned();
    let turn_id = rec.field("turn_id").and_then(Json::as_u64).unwrap_or(1);
    let artifact_ref = rec
        .field("artifact_ref")
        .and_then(Json::as_str)
        .map(str::to_owned);
    let exit_label = rec.field("exit").and_then(|ex| {
        if let Some(c) = ex.field("code").and_then(json_as_i64) {
            Some(format!("exit {c}"))
        } else {
            ex.field("signal")
                .and_then(json_as_i64)
                .map(|s| format!("sig {s}"))
        }
    });
    Some(EvidenceItem {
        turn_id,
        title,
        summary,
        admission,
        exit_label,
        artifact_ref,
    })
}
