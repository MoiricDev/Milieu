//! Workbench PWA static asset bundle and `render_workspace_html` entry point.

use hexcore_protocol::json::Json;

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::web_pair::render_pair_gate_html;
use crate::web_sections::{
    push_head, push_inspector, push_mobile_nav_and_dialogs, push_sessions_rail, push_stage,
    push_topbar,
};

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
        "/app.js" => Some(StaticAsset {
            content_type: "application/javascript; charset=utf-8",
            bytes: include_bytes!("../assets/app.js"),
        }),
        "/pocket.js" => Some(StaticAsset {
            content_type: "application/javascript; charset=utf-8",
            bytes: include_bytes!("../assets/pocket.js"),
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
    let parsed = snapshot_json.and_then(|raw| Json::parse(raw).ok());
    let snap = parsed.as_ref();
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
    let turn_status = snap
        .and_then(|d| d.field("turn_status"))
        .and_then(Json::as_str)
        .unwrap_or("idle");

    let mut html = String::with_capacity(8192);
    wfmt(
        &mut html,
        format_args!(
            "<!doctype html><html lang=\"en\" data-theme=\"dark\" data-cursor-seq=\"{cursor_seq}\" data-turn-status=\""
        ),
    );
    push_html_escaped(&mut html, turn_status);
    wfmt(&mut html, format_args!("\" data-work-item-id=\"{wid}\">"));
    push_head(&mut html, "Milieu Workbench");
    html.push_str("<body><div class=\"wb-shell\">");
    push_topbar(&mut html, wid, turn_status);
    html.push_str("<div class=\"wb-grid\">");
    push_sessions_rail(&mut html, wid, turn_status);
    push_stage(&mut html, snap, wid, cursor_seq, turn_status);
    push_inspector(&mut html, wid, cursor_seq, turn_status);
    html.push_str("</div>");
    push_mobile_nav_and_dialogs(&mut html, turn_status);
    html.push_str("<script src=\"/pocket.js\" defer></script><script src=\"/app.js\" defer></script></div></body></html>");
    html
}
