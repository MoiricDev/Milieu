//! Shared Settings & Controls HTML fragment (`DESIGN.md` 10-token contract, zero inline `style=`).

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::web_meta::SessionRenderMeta;

const REASONING_OPTS: &[&str] = &["auto", "none", "low", "medium", "high", "xhigh", "max"];
const POSTURE_OPTS: &[&str] = &["ask-edits", "read-only", "auto-workspace", "no-bars"];

#[inline]
fn is_safe_endpoint_slug_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')
}

pub(crate) fn normalize_profile_slug(raw: &str) -> &str {
    let tail = raw.trim().rsplit('/').next().unwrap_or("").trim();
    if tail.is_empty()
        || !tail.bytes().all(is_safe_endpoint_slug_byte)
        || tail.eq_ignore_ascii_case("local-only")
    {
        "local-only"
    } else if tail.eq_ignore_ascii_case("egress-permitted") {
        "egress-permitted"
    } else if tail.eq_ignore_ascii_case("sovereign") {
        "sovereign"
    } else {
        tail
    }
}

pub(crate) fn profile_display_label(slug: &str) -> &str {
    match normalize_profile_slug(slug) {
        "local-only" => "Local-Only · Zero-Egress Substrate",
        "egress-permitted" => "Egress-Permitted · Pooled Substrate",
        "sovereign" => "Sovereign · Local Zero-Egress Funnel",
        other => other,
    }
}

/// Renders the shared Settings controls used in both the Desktop Inspector `Settings` tab
/// and the Mobile/Tablet `#dlg-settings` sheet without duplicating element IDs.
pub(crate) fn push_settings_controls_html(
    html: &mut String,
    id_prefix: &str,
    is_home: bool,
    meta: &SessionRenderMeta,
) {
    let scope_txt = if is_home { "Global" } else { "Active session" };
    wfmt(
        html,
        format_args!(
            "<div class=\"wb-settings-form\" data-settings-root=\"{id_prefix}\">\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Profile &amp; Reasoning · {scope_txt}</div>\
<label class=\"setting-row\"><span class=\"meta\">Profile</span>\
<select class=\"input setting-select mono\" data-setting=\"model\" id=\"{id_prefix}-model\" aria-label=\"Profile\">"
        ),
    );
    let slug = normalize_profile_slug(&meta.model_id);
    let label = profile_display_label(slug);
    html.push_str("<option value=\"");
    push_html_escaped(html, slug);
    html.push_str("\" selected>");
    push_html_escaped(html, label);
    html.push_str("</option>");
    wfmt(
        html,
        format_args!(
            "</select></label>\
<div class=\"setting-note meta mono\" data-model-note=\"1\" hidden></div>\
<label class=\"setting-row\"><span class=\"meta\">Reasoning</span>\
<select class=\"input setting-select mono\" data-setting=\"reasoning\" id=\"{id_prefix}-reasoning\" aria-label=\"Reasoning effort\">"
        ),
    );
    for opt in REASONING_OPTS {
        let sel = if *opt == meta.reasoning {
            " selected"
        } else {
            ""
        };
        wfmt(
            html,
            format_args!("<option value=\"{opt}\"{sel}>{opt}</option>"),
        );
    }
    wfmt(
        html,
        format_args!(
            "</select></label>\
</div>\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Edit Posture</div>\
<label class=\"setting-row\"><span class=\"meta\">Mode</span>\
<select class=\"input setting-select mono\" data-setting=\"posture\" id=\"{id_prefix}-posture\" aria-label=\"Edit posture\">"
        ),
    );
    for opt in POSTURE_OPTS {
        let sel = if *opt == meta.posture {
            " selected"
        } else {
            ""
        };
        wfmt(
            html,
            format_args!("<option value=\"{opt}\"{sel}>{opt}</option>"),
        );
    }
    let actions_hidden = if is_home { " hidden" } else { "" };
    let actions_dis = if is_home || !meta.has_turns {
        " disabled aria-disabled=\"true\" title=\"Available after the first turn\""
    } else {
        ""
    };
    wfmt(
        html,
        format_args!(
            "</select></label>\
<label class=\"setting-check\" data-nobars-wrap=\"1\" hidden>\
<input type=\"checkbox\" data-confirm-nobars=\"1\"> <span class=\"meta warn-txt\">Confirm unrestricted no-bars mode</span></label>\
<div class=\"setting-status meta mono\" data-setting-status=\"1\"></div>\
</div>\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Appearance</div>\
<div class=\"setting-row setting-row-inline\"><span class=\"meta\">Theme</span>\
<div class=\"seg-group\" role=\"group\" aria-label=\"Theme\">\
<button type=\"button\" class=\"seg-btn\" data-theme-set=\"dark\" aria-pressed=\"true\">Obsidian</button>\
<button type=\"button\" class=\"seg-btn\" data-theme-set=\"warm-light\" aria-pressed=\"false\">Paper</button>\
</div></div>\
<div class=\"setting-row setting-row-inline\"><span class=\"meta\">Performance panel</span>\
<div class=\"seg-group\" role=\"group\" aria-label=\"Performance panel\">\
<button type=\"button\" class=\"seg-btn is-active\" data-perf-panel-set=\"show\" aria-pressed=\"true\">Show</button>\
<button type=\"button\" class=\"seg-btn\" data-perf-panel-set=\"hide\" aria-pressed=\"false\">Hide</button>\
</div></div>\
</div>\
<div class=\"setting-sec\" data-session-actions-sec=\"1\"{actions_hidden}>\
<div class=\"setting-hdr meta\">Session Actions</div>\
<div class=\"setting-actions\">\
<button type=\"button\" class=\"btn\" data-compact-zone2=\"50\"{actions_dis}>Compact Context</button>\
<button type=\"button\" class=\"btn\" data-undo-turn=\"1\"{actions_dis}>Undo Turn</button>\
</div></div></div>"
        ),
    );
}
