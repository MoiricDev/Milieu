#![forbid(unsafe_code)]

//! `DESIGN.md` 10-token HTML rendering for the optional Session Performance panel
//! (zero inline `style=`, zero raw hex, tabular `.num` numerals).

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::web_meta::kv_pct_bucket;
use crate::web_perf::SessionPerfReport;

fn kv_row(html: &mut String, label: &str, value: &str) {
    html.push_str("<div class=\"kv-row\"><span class=\"meta\">");
    push_html_escaped(html, label);
    html.push_str("</span><span class=\"mono num\">");
    push_html_escaped(html, value);
    html.push_str("</span></div>");
}

pub fn push_perf_panel_html(
    html: &mut String,
    r: &SessionPerfReport,
    is_home: bool,
    with_ids: bool,
) {
    let id_attr = if with_ids { " id=\"wb-perf-body\"" } else { "" };
    wfmt(html, format_args!("<div{id_attr} class=\"perf-root\">"));
    if is_home || !r.has_data {
        let msg = if is_home {
            "Open a session to inspect token physics."
        } else {
            "No turn telemetry recorded yet."
        };
        wfmt(
            html,
            format_args!("<span class=\"meta wb-empty-note\">{msg}</span></div>"),
        );
        return;
    }
    if r.wal_derived {
        html.push_str(
            "<div class=\"perf-hdr meta mono\">WAL-derived · live physics on next turn</div>",
        );
    }
    push_token_section(html, r);
    if !r.wal_derived {
        push_origin_section(html, r);
    }
    push_tools_section(html, r);
    html.push_str("</div>");
}

fn push_token_section(html: &mut String, r: &SessionPerfReport) {
    html.push_str("<div class=\"perf-sec\"><div class=\"perf-hdr meta\">Token Economics</div>");
    let uncached = r.total_input.saturating_sub(r.total_cached_read);
    kv_row(
        html,
        "Input",
        &format!(
            "{} ({} cached / {} new)",
            r.total_input, r.total_cached_read, uncached
        ),
    );
    kv_row(html, "KV cache hit", &format!("{}%", r.kv_hit_pct));
    wfmt(
        html,
        format_args!(
            "<div class=\"kv-bar\"><i class=\"kv-bar-fill\" data-pct=\"{}\"></i></div>",
            kv_pct_bucket(Some(r.kv_hit_pct))
        ),
    );
    kv_row(
        html,
        "Output",
        &format!(
            "{} ({} reas / {} vis)",
            r.total_output, r.total_reasoning, r.total_visible
        ),
    );
    kv_row(
        html,
        "Overhead",
        &format!("{:.1}x", r.overhead_x10 as f64 / 10.0),
    );
    if !r.wal_derived {
        kv_row(html, "Zone-2 ctx", &format!("{}%", r.zone2_ctx_pct));
        wfmt(
            html,
            format_args!(
                "<div class=\"kv-bar\"><i class=\"kv-bar-fill\" data-pct=\"{}\"></i></div>",
                kv_pct_bucket(Some(r.zone2_ctx_pct))
            ),
        );
        kv_row(
            html,
            "Throughput",
            &format!(
                "{} tok/s · {:.1}s",
                r.avg_tok_per_sec,
                r.total_wall_ms as f64 / 1000.0
            ),
        );
        let cost = if !r.pricing_known && r.total_cost_uusd == 0 {
            String::from("—")
        } else {
            format!("${:.4}", r.total_cost_uusd as f64 / 1_000_000.0)
        };
        kv_row(html, "Cost", &cost);
    }
    html.push_str("</div>");
}

fn push_origin_section(html: &mut String, r: &SessionPerfReport) {
    html.push_str(
        "<div class=\"perf-sec\"><div class=\"perf-hdr meta\">Models &amp; Serving Origin</div>",
    );
    kv_row(
        html,
        "Profile",
        &format!("{} · {}", r.profile, r.reasoning_effort),
    );
    kv_row(html, "Origin", &format!("{} · {}", r.provider, r.custody));
    for ln in &r.lanes {
        let dg = ln.requested_tier != ln.effective_tier && !ln.requested_tier.is_empty();
        let tier_lbl = if dg {
            format!("{} -> {}", ln.requested_tier, ln.effective_tier)
        } else {
            ln.effective_tier.clone()
        };
        let badge = if dg {
            "badge badge-warn mono"
        } else {
            "badge badge-ok mono"
        };
        html.push_str("<div class=\"perf-lane\"><span class=\"mono\">");
        push_html_escaped(html, &ln.lane);
        html.push_str(" · ");
        push_html_escaped(html, &ln.model);
        wfmt(html, format_args!("</span><span class=\"{badge}\">"));
        push_html_escaped(html, &tier_lbl);
        html.push_str("</span></div>");
    }
    html.push_str("</div>");
}

fn push_tools_section(html: &mut String, r: &SessionPerfReport) {
    html.push_str(
        "<div class=\"perf-sec\"><div class=\"perf-hdr meta\">Grounding &amp; Tools</div>",
    );
    if r.pre_ground_local_hits > 0 || r.pre_ground_web_queries > 0 {
        kv_row(
            html,
            "Pre-ground",
            &format!(
                "{} local · {} web",
                r.pre_ground_local_hits, r.pre_ground_web_queries
            ),
        );
    }
    kv_row(
        html,
        "Tool totals",
        &format!(
            "{} calls · {} err · {:.1} KB",
            r.total_tool_calls,
            r.total_tool_errors,
            r.total_tool_bytes as f64 / 1024.0
        ),
    );
    for row in &r.by_tool {
        kv_row(
            html,
            &row.name,
            &format!(
                "{}c · {}e · {:.1}KB",
                row.calls,
                row.errs,
                row.bytes as f64 / 1024.0
            ),
        );
    }
    html.push_str("</div>");
}
