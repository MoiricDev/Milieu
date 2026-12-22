//! Workbench PWA static asset bundle and `render_workspace_html` entry point.

use std::collections::BTreeMap;

use hexcore_protocol::json::Json;

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::session_meta::{CachedSessionMeta, CachedSessionSummary};
use crate::web_inspector::push_inspector;
use crate::web_meta::extract_render_meta;
use crate::web_pair::render_pair_gate_html;
use crate::web_sections::{push_head, push_mobile_nav_and_dialogs, push_stage, push_topbar};
use crate::web_sessions::{push_grouped_session_rows, push_sessions_rail};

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
    let empty_summaries = BTreeMap::new();
    render_home_html(
        snapshot_json,
        None,
        active_work_item_id,
        None,
        &empty_summaries,
        0,
    )
}

pub(crate) fn render_home_html(
    snapshot_json: Option<&str>,
    sessions_json: Option<&str>,
    active_work_item_id: Option<u128>,
    cached_meta: Option<&CachedSessionMeta>,
    summaries: &BTreeMap<u128, CachedSessionSummary>,
    tz_offset_min: i32,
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
    push_sessions_rail(&mut html, wid, sessions, is_home, summaries, tz_offset_min);
    if is_home {
        push_home_stage(&mut html, sessions, summaries, tz_offset_min);
    } else {
        push_stage(&mut html, snap, wid, cursor_seq, turn_status);
    }
    push_inspector(&mut html, wid, cursor_seq, turn_status, is_home, &meta);
    html.push_str("</div>");
    push_mobile_nav_and_dialogs(&mut html, wid, cursor_seq, turn_status, is_home, &meta);
    html.push_str("<script src=\"/ui_machine.js?v=20\" defer></script><script src=\"/app.js?v=20\" defer></script></div></body></html>");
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

fn push_home_stage(
    html: &mut String,
    sessions: Option<&[Json]>,
    summaries: &BTreeMap<u128, CachedSessionSummary>,
    tz_offset_min: i32,
) {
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
    push_grouped_session_rows(html, sessions, None, summaries, tz_offset_min);
    html.push_str("</div></div></div></div></main>");
}
