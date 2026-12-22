//! Semantic date-grouped Sessions rail SSR and enriched `GET /api/v1/sessions` route.

use std::collections::BTreeMap;
use std::net::TcpStream;

use hexcore_protocol::json::Json;

use crate::daemon::DaemonHub;
use crate::diff_deck::{push_html_escaped, wfmt};
use crate::http::write_response;
use crate::routes::write_json_err;
use crate::session_meta::{CachedSessionSummary, probe_session_summaries};
use crate::session_routes::fetch_sessions;
use crate::web_meta::now_epoch_ms;
pub(crate) use crate::web_session_classify::extract_session_summary;
use crate::web_session_classify::{
    category_tag, classify_from_text, date_bucket, display_title_for, format_session_date,
};

struct RailRow<'a> {
    id: &'a str,
    title: String,
    cat: &'static str,
    status: &'a str,
    ts_ms: u64,
    turn_count: Option<u32>,
    profile: &'static str,
    bucket: &'static str,
    is_active: bool,
}

fn push_session_filter_bar(html: &mut String) {
    html.push_str(
        "<div class=\"wb-rail-filter\">\
<input type=\"search\" class=\"input wb-sess-search\" data-sess-filter=\"1\" placeholder=\"Filter sessions…\" aria-label=\"Filter sessions\">\
<div class=\"wb-cat-chips\" role=\"group\" aria-label=\"Filter by kind\">\
<button type=\"button\" class=\"cat-chip mono is-active\" data-sess-cat=\"all\">All</button>\
<button type=\"button\" class=\"cat-chip mono\" data-sess-cat=\"code\">Code</button>\
<button type=\"button\" class=\"cat-chip mono\" data-sess-cat=\"research\">Res</button>\
<button type=\"button\" class=\"cat-chip mono\" data-sess-cat=\"visual\">Viz</button>\
</div></div>",
    );
}

fn push_one_row(html: &mut String, row: &RailRow<'_>, now_ms: u64, tz_offset_min: i32) {
    let active_cls = if row.is_active { " is-active" } else { "" };
    let led_cls = match row.status {
        "parked" | "interrupted" | "error" => "led-warn",
        "active" => "led-ok",
        _ => "led-muted",
    };
    let date_lbl = format_session_date(row.ts_ms, now_ms, tz_offset_min);
    let tag = category_tag(row.cat);
    html.push_str("<a class=\"sess-row");
    html.push_str(active_cls);
    html.push_str("\" href=\"/?work_item_id=");
    push_html_escaped(html, row.id);
    html.push_str("\" data-sess-wid=\"");
    push_html_escaped(html, row.id);
    html.push_str("\" data-sess-title=\"");
    push_html_escaped(html, &row.title);
    html.push_str("\" data-sess-cat=\"");
    html.push_str(row.cat);
    wfmt(
        html,
        format_args!(
            "\" data-sess-ts=\"{}\"><span class=\"sess-info\"><span class=\"sess-top\"><span class=\"sess-cat mono sess-cat-{}\">{tag}</span><span class=\"sess-name\">",
            row.ts_ms, row.cat
        ),
    );
    push_html_escaped(html, &row.title);
    html.push_str("</span></span><span class=\"sess-meta meta mono num\">");
    push_html_escaped(html, &date_lbl);
    if let Some(tc) = row.turn_count.filter(|&c| c > 0) {
        wfmt(html, format_args!(" · {tc}t"));
    }
    html.push_str(" · ");
    push_html_escaped(html, row.status);
    if row.profile != "runner" {
        html.push_str(" · ");
        html.push_str(row.profile);
    }
    wfmt(
        html,
        format_args!("</span></span><span class=\"led {led_cls}\"></span></a>"),
    );
}

pub(crate) fn push_grouped_session_rows(
    html: &mut String,
    sessions: Option<&[Json]>,
    active_wid: Option<u128>,
    summaries: &BTreeMap<u128, CachedSessionSummary>,
    tz_offset_min: i32,
) {
    let Some(list) = sessions.filter(|l| !l.is_empty()) else {
        html.push_str("<span class=\"meta wb-empty-note\">No sessions yet.</span>");
        return;
    };
    let now_ms = now_epoch_ms();
    let mut rows: Vec<RailRow<'_>> = Vec::with_capacity(list.len());
    for s in list {
        let id = s
            .field("work_item_id")
            .and_then(Json::as_str)
            .unwrap_or("1");
        let name = s.field("name").and_then(Json::as_str).unwrap_or("session");
        let status = s
            .field("turn_status")
            .and_then(Json::as_str)
            .unwrap_or("idle");
        let raw_model = s.field("model_id").and_then(Json::as_str).unwrap_or("");
        let mut ts_ms = 0u64;
        if let Some(v) = s
            .field("last_activity_ms")
            .or_else(|| s.field("created_ms"))
            .and_then(Json::as_u64)
        {
            ts_ms = v;
        }
        let sum = id.parse::<u128>().ok().and_then(|w| summaries.get(&w));
        let is_active = active_wid.is_some_and(|w| w.to_string() == id);
        let cat = match sum.and_then(|x| x.category.as_deref()) {
            Some("visual") => "visual",
            Some("code") => "code",
            Some("research") => "research",
            Some("empty") => "empty",
            Some("chat") => "chat",
            _ => classify_from_text(
                sum.and_then(|x| x.title.as_deref()).unwrap_or(""),
                name,
                sum.and_then(|x| x.turn_count),
                status,
            ),
        };
        let title = display_title_for(name, id, sum.and_then(|x| x.title.as_deref()), cat);
        let bucket = date_bucket(ts_ms, now_ms, tz_offset_min, status, cat, is_active);
        rows.push(RailRow {
            id,
            title,
            cat,
            status,
            ts_ms,
            turn_count: sum.and_then(|x| x.turn_count),
            profile: crate::web_settings::normalize_profile_slug(raw_model),
            bucket,
            is_active,
        });
    }
    rows.sort_by(|a, b| b.ts_ms.cmp(&a.ts_ms).then_with(|| a.id.cmp(b.id)));
    for (key, label) in [
        ("active", "Active"),
        ("today", "Today"),
        ("yesterday", "Yesterday"),
        ("week", "Last 7 Days"),
        ("earlier", "Earlier"),
    ] {
        let group: Vec<&RailRow<'_>> = rows.iter().filter(|r| r.bucket == key).collect();
        if group.is_empty() {
            continue;
        }
        wfmt(
            html,
            format_args!(
                "<div class=\"sess-group-hdr meta mono\"><span>{label}</span><span class=\"num\">{}</span></div>",
                group.len()
            ),
        );
        for row in group {
            push_one_row(html, row, now_ms, tz_offset_min);
        }
    }
    let empties: Vec<&RailRow<'_>> = rows.iter().filter(|r| r.bucket == "empty").collect();
    if !empties.is_empty() {
        wfmt(
            html,
            format_args!(
                "<details class=\"sess-empty-fold\"><summary class=\"sess-group-hdr meta mono\"><span>Empty</span><span class=\"num\">{}</span></summary>",
                empties.len()
            ),
        );
        for row in empties {
            push_one_row(html, row, now_ms, tz_offset_min);
        }
        html.push_str("</details>");
    }
}

pub(crate) fn push_sessions_rail(
    html: &mut String,
    wid: u128,
    sessions: Option<&[Json]>,
    is_home: bool,
    summaries: &BTreeMap<u128, CachedSessionSummary>,
    tz_offset_min: i32,
) {
    let count = sessions.map_or(0, |l| l.len());
    let active = if is_home { None } else { Some(wid) };
    wfmt(
        html,
        format_args!(
            "<aside class=\"wb-rail\" aria-label=\"Sessions\">\
<div class=\"wb-pane-hdr\"><span class=\"meta\">Sessions <span id=\"wb-sess-count\" class=\"mono num\">{count}</span></span>\
<button type=\"button\" class=\"btn-ghost meta mono\" data-new-session=\"1\" aria-label=\"New session\">+ New</button></div>"
        ),
    );
    push_session_filter_bar(html);
    html.push_str("<div id=\"wb-sessions-list\" class=\"wb-scroll wb-rail-list\">");
    push_grouped_session_rows(html, sessions, active, summaries, tz_offset_min);
    html.push_str("</div></aside>");
}

/// Serves `GET /api/v1/sessions` enriched with cached semantic titles, categories, and turn counts.
pub(crate) fn handle_list_sessions(
    stream: &mut TcpStream,
    daemon: &DaemonHub,
) -> std::io::Result<()> {
    let Some((raw, list)) = fetch_sessions(daemon) else {
        return write_json_err(
            stream,
            "502 Bad Gateway",
            "daemon_unavailable",
            "failed to list sessions",
        );
    };
    probe_session_summaries(daemon, &list);
    let summaries = daemon.meta().all_summaries();
    let mut doc: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => {
            return write_response(
                stream,
                "200 OK",
                "application/json; charset=utf-8",
                "",
                raw.as_bytes(),
            );
        }
    };
    let arr_opt = if doc.get("sessions").is_some_and(serde_json::Value::is_array) {
        doc.get_mut("sessions")
            .and_then(serde_json::Value::as_array_mut)
    } else {
        doc.get_mut("result")
            .and_then(|r| r.get_mut("sessions"))
            .and_then(serde_json::Value::as_array_mut)
    };
    if let Some(arr) = arr_opt {
        for item in arr {
            let Some(obj) = item.as_object_mut() else {
                continue;
            };
            let id = obj
                .get("work_item_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let name = obj
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("session");
            let status = obj
                .get("turn_status")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("idle");
            let model_raw = obj
                .get("model_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let sum = id.parse::<u128>().ok().and_then(|w| summaries.get(&w));
            let cat = sum.and_then(|s| s.category.as_deref()).map_or_else(
                || {
                    classify_from_text(
                        sum.and_then(|s| s.title.as_deref()).unwrap_or(""),
                        name,
                        sum.and_then(|s| s.turn_count),
                        status,
                    )
                },
                |c| c,
            );
            let title = display_title_for(name, id, sum.and_then(|s| s.title.as_deref()), cat);
            let prof = crate::web_settings::normalize_profile_slug(model_raw);
            obj.insert("display_title".to_owned(), serde_json::Value::String(title));
            obj.insert(
                "category".to_owned(),
                serde_json::Value::String(cat.to_owned()),
            );
            if let Some(tc) = sum.and_then(|s| s.turn_count) {
                obj.insert(
                    "turn_count".to_owned(),
                    serde_json::Value::Number(serde_json::Number::from(tc)),
                );
            }
            obj.insert(
                "profile".to_owned(),
                serde_json::Value::String(prof.to_owned()),
            );
        }
    }
    let body = match serde_json::to_vec(&doc) {
        Ok(b) => b,
        Err(_) => raw.into_bytes(),
    };
    write_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        "",
        &body,
    )
}
