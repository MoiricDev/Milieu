//! Workbench PWA static asset bundle and `render_workspace_html` entry point.

use std::collections::BTreeMap;

use hexcore_protocol::json::Json;

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::session_meta::CachedSessionMeta;
use crate::web_inspector::push_inspector;
use crate::web_meta::{
    extract_render_meta, format_relative_ms, humanize_session_name, now_epoch_ms,
};
use crate::web_pair::render_pair_gate_html;
use crate::web_sections::{push_head, push_mobile_nav_and_dialogs, push_stage, push_topbar};

pub(crate) struct StaticAsset {
    pub(crate) content_type: &'static str,
    pub(crate) bytes: &'static [u8],
}

pub(crate) fn lookup_static_asset(path: &str) -> Option<StaticAsset> {
    match path {
        "/tokens.css" => Some(StaticAsset {
            content_type: "text/css; charset=utf-8",
            bytes: include_bytes!("../assets/tokens.css"),
        }),
        "/app.css" => Some(StaticAsset {
            content_type: "text/css; charset=utf-8",
            bytes: include_bytes!("../assets/app.css"),
        }),
        "/theme.js" => Some(StaticAsset {
            content_type: "application/javascript; charset=utf-8",
            bytes: include_bytes!("../assets/theme.js"),
        }),
        "/app.js" => Some(StaticAsset {
            content_type: "application/javascript; charset=utf-8",
            bytes: include_bytes!("../assets/app.js"),
        }),
        "/ui_machine.js" => Some(StaticAsset {
            content_type: "application/javascript; charset=utf-8",
            bytes: include_bytes!("../assets/ui_machine.js"),
        }),
        "/manifest.webmanifest" => Some(StaticAsset {
            content_type: "application/manifest+json; charset=utf-8",
            bytes: include_bytes!("../assets/manifest.webmanifest"),
        }),
        "/sw.js" => Some(StaticAsset {
            content_type: "application/javascript; charset=utf-8",
            bytes: include_bytes!("../assets/sw.js"),
        }),
        "/icon.svg" => Some(StaticAsset {
            content_type: "image/svg+xml",
            bytes: include_bytes!("../assets/icon.svg"),
        }),
        _ => None,
    }
}

/// Renders the `DESIGN.md` Workbench HTML shell from optional `hexcore-protocol` snapshot JSON.
/// When `authenticated` is `false`, renders the pairing gate leaking zero workspace data.
#[must_use]
pub fn render_workspace_html(
    authenticated: bool,
    snapshot_json: Option<&str>,
    active_work_item_id: Option<u128>,
) -> String {
    if !authenticated {
        return render_pair_gate_html(None, None);
    }
    let empty_titles = BTreeMap::new();
    render_home_html(
        snapshot_json,
        None,
        active_work_item_id,
        None,
        &empty_titles,
    )
}

pub(crate) fn render_home_html(
    snapshot_json: Option<&str>,
    sessions_json: Option<&str>,
    active_work_item_id: Option<u128>,
    cached_meta: Option<&CachedSessionMeta>,
    titles: &BTreeMap<u128, String>,
) -> String {
    let parsed_snap = snapshot_json.and_then(|raw| Json::parse(raw).ok());
    let snap = parsed_snap.as_ref();
    let parsed_sess = sessions_json.and_then(|raw| Json::parse(raw).ok());
    let sessions = parsed_sess
        .as_ref()
        .and_then(|d| d.field("sessions"))
        .and_then(Json::as_array);

    let is_home = active_work_item_id.is_none() && snap.is_none();
    let wid = active_work_item_id
        .or_else(|| {
            snap.and_then(|d| d.field("work_item_id"))
                .and_then(Json::as_str)
                .and_then(|s| s.parse::<u128>().ok())
        })
        .unwrap_or(1);
    let mut cursor_seq = 0u64;
    if let Some(v) = snap
        .and_then(|d| d.field("snapshot_seq"))
        .and_then(Json::as_u64)
    {
        cursor_seq = v;
    }
    let turn_status = if is_home {
        "home"
    } else {
        snap.and_then(|d| d.field("turn_status"))
            .and_then(Json::as_str)
            .unwrap_or("idle")
    };
    let view = if is_home { "home" } else { "session" };
    let meta = extract_render_meta(snap, sessions, wid, cached_meta, is_home);
    let active_tid = meta
        .active_turn_id
        .map_or_else(String::new, |t| t.to_string());
    let has_turns = if meta.has_turns { "1" } else { "0" };
    let tok_attr = meta.tokens.map_or_else(String::new, |t| t.to_string());
    let kv_attr = meta.kv_pct.map_or_else(String::new, |k| k.to_string());
    let cost_attr = meta.cost_uusd.map_or_else(String::new, |c| c.to_string());

    let mut html = String::with_capacity(10240);
    wfmt(
        &mut html,
        format_args!(
            "<!doctype html><html lang=\"en\" data-theme=\"dark\" data-view=\"{view}\" data-cursor-seq=\"{cursor_seq}\" data-turn-status=\""
        ),
    );
    push_html_escaped(&mut html, turn_status);
    wfmt(
        &mut html,
        format_args!(
            "\" data-work-item-id=\"{wid}\" data-active-turn-id=\"{active_tid}\" data-has-turns=\"{has_turns}\" data-model-id=\""
        ),
    );
    let hydrated_model_id = if meta.model_id.trim().is_empty() || meta.model_id.contains('/') {
        crate::web_settings::normalize_profile_slug(&meta.model_id)
    } else {
        meta.model_id.as_str()
    };
    push_html_escaped(&mut html, hydrated_model_id);
    html.push_str("\" data-reasoning=\"");
    push_html_escaped(&mut html, &meta.reasoning);
    html.push_str("\" data-posture=\"");
    push_html_escaped(&mut html, &meta.posture);
    html.push_str("\" data-session-title=\"");
    push_html_escaped(&mut html, &meta.title);
    wfmt(
        &mut html,
        format_args!(
            "\" data-tokens=\"{tok_attr}\" data-kv-pct=\"{kv_attr}\" data-cost-uusd=\"{cost_attr}\">"
        ),
    );
    push_head(&mut html, "Milieu Workbench");
    html.push_str("<body><div class=\"wb-shell\">");
    push_topbar(&mut html, wid, turn_status, is_home, &meta);
    html.push_str("<div id=\"wb-error-banner\" class=\"banner banner-err wb-global-banner\" hidden><span id=\"wb-error-txt\" class=\"mono meta\"></span><button type=\"button\" class=\"btn-ghost\" data-clear-error=\"1\" aria-label=\"Dismiss error\">✕</button></div>");
    html.push_str("<div class=\"wb-grid\">");
    push_sessions_rail(&mut html, wid, sessions, is_home, titles);
    if is_home {
        push_home_stage(&mut html, sessions, titles);
    } else {
        push_stage(&mut html, snap, wid, cursor_seq, turn_status);
    }
    push_inspector(&mut html, wid, cursor_seq, turn_status, is_home, &meta);
    html.push_str("</div>");
    push_mobile_nav_and_dialogs(&mut html, wid, cursor_seq, turn_status, is_home, &meta);
    html.push_str("<script src=\"/ui_machine.js?v=18\" defer></script><script src=\"/app.js?v=18\" defer></script></div></body></html>");
    html
}

pub(crate) fn short_id(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() > 10 {
        let mut out = String::with_capacity(11);
        for c in &chars[..4] {
            out.push(*c);
        }
        out.push('…');
        for c in &chars[chars.len() - 4..] {
            out.push(*c);
        }
        out
    } else {
        raw.to_string()
    }
}

fn push_session_rows(
    html: &mut String,
    sessions: Option<&[Json]>,
    active_wid: Option<u128>,
    titles: &BTreeMap<u128, String>,
) {
    let Some(list) = sessions.filter(|l| !l.is_empty()) else {
        html.push_str("<span class=\"meta wb-empty-note\">No sessions yet.</span>");
        return;
    };
    let now_ms = now_epoch_ms();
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
        let mut ts_ms = 0u64;
        if let Some(v) = s
            .field("last_activity_ms")
            .or_else(|| s.field("created_ms"))
            .and_then(Json::as_u64)
        {
            ts_ms = v;
        }
        let cached_title = id
            .parse::<u128>()
            .ok()
            .and_then(|w| titles.get(&w).map(String::as_str));
        let display_title = humanize_session_name(name, id, cached_title);
        let rel_time = format_relative_ms(ts_ms, now_ms);
        let is_active = active_wid.is_some_and(|w| w.to_string() == id);
        let active_cls = if is_active { " is-active" } else { "" };
        let led_cls = match status {
            "parked" => "led-warn",
            "active" => "led-ok",
            _ => "led-muted",
        };
        html.push_str("<a class=\"sess-row");
        html.push_str(active_cls);
        html.push_str("\" href=\"/?work_item_id=");
        push_html_escaped(html, id);
        html.push_str("\" data-sess-wid=\"");
        push_html_escaped(html, id);
        html.push_str("\" data-sess-title=\"");
        push_html_escaped(html, &display_title);
        html.push_str("\"><span class=\"sess-info\"><span class=\"sess-name\">");
        push_html_escaped(html, &display_title);
        html.push_str("</span><span class=\"meta mono num\">");
        push_html_escaped(html, &rel_time);
        html.push_str(" · ");
        push_html_escaped(html, status);
        wfmt(
            html,
            format_args!("</span></span><span class=\"led {led_cls}\"></span></a>"),
        );
    }
}

fn push_sessions_rail(
    html: &mut String,
    wid: u128,
    sessions: Option<&[Json]>,
    is_home: bool,
    titles: &BTreeMap<u128, String>,
) {
    let count = sessions.map_or(0, |l| l.len());
    let active = if is_home { None } else { Some(wid) };
    wfmt(
        html,
        format_args!(
            "<aside class=\"wb-rail\" aria-label=\"Sessions\">\
<div class=\"wb-pane-hdr\"><span class=\"meta\">Sessions <span id=\"wb-sess-count\" class=\"mono num\">{count}</span></span>\
<button type=\"button\" class=\"btn-ghost meta mono\" data-new-session=\"1\" aria-label=\"New session\">+ New</button></div>\
<div id=\"wb-sessions-list\" class=\"wb-scroll wb-rail-list\">"
        ),
    );
    push_session_rows(html, sessions, active, titles);
    html.push_str("</div></aside>");
}

fn push_home_stage(html: &mut String, sessions: Option<&[Json]>, titles: &BTreeMap<u128, String>) {
    html.push_str(
        "<main class=\"wb-stage\">\
<div class=\"wb-pane-hdr wb-desktop-only\"><span class=\"wb-stage-title\">Home</span><span class=\"badge badge-ok mono\">Connected</span></div>\
<div id=\"wb-home\" class=\"wb-scroll wb-home\"><div class=\"wb-home-inner\">\
<div class=\"wb-home-hdr\">\
<div class=\"wb-home-copy\"><h1 class=\"wb-empty-title\">Milieu Workbench</h1>\
<p class=\"meta\">Connected to HexCore daemon over UDS.</p></div>\
<button type=\"button\" class=\"btn\" data-new-session=\"1\">+ New Session</button>\
</div>\
<form id=\"wb-home-composer\" class=\"wb-home-composer\">\
<textarea id=\"wb-home-input\" class=\"input wb-input\" rows=\"2\" aria-label=\"Start a new task\" placeholder=\"Start a new task…\"></textarea>\
<div class=\"wb-home-composer-bar\"><span class=\"meta\">Creates a session and starts immediately</span>\
<button type=\"submit\" id=\"wb-home-send\" class=\"btn btn-accent\" disabled>Start</button></div>\
</form>\
<div class=\"wb-home-sec\"><div class=\"wb-home-label meta\">Recent Sessions</div>\
<div id=\"wb-home-sessions\" class=\"wb-home-list\">",
    );
    push_session_rows(html, sessions, None, titles);
    html.push_str("</div></div></div></div></main>");
}
