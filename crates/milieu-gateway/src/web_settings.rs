//! Shared Settings & Controls HTML fragment (`DESIGN.md` 10-token contract, zero inline `style=`).

use crate::diff_deck::wfmt;

/// Renders the shared Settings controls used in both the Desktop Inspector `Settings` tab
/// and the Mobile/Modal `#dlg-settings` sheet without duplicating element IDs.
pub(crate) fn push_settings_controls_html(html: &mut String, id_prefix: &str, is_home: bool) {
    let scope_txt = if is_home { "Global" } else { "Active session" };
    wfmt(
        html,
        format_args!(
            "<div class=\"wb-settings-form\" data-settings-root=\"{id_prefix}\">\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Model &amp; Reasoning · {scope_txt}</div>\
<label class=\"setting-row\"><span class=\"meta\">Model</span>\
<select class=\"input setting-select mono\" data-setting=\"model\" id=\"{id_prefix}-model\" aria-label=\"Model\">\
<option value=\"\">Loading models…</option></select></label>\
<label class=\"setting-row\"><span class=\"meta\">Reasoning</span>\
<select class=\"input setting-select mono\" data-setting=\"reasoning\" id=\"{id_prefix}-reasoning\" aria-label=\"Reasoning effort\">\
<option value=\"auto\">auto</option><option value=\"none\">none</option><option value=\"low\">low</option>\
<option value=\"medium\">medium</option><option value=\"high\">high</option><option value=\"xhigh\">xhigh</option>\
<option value=\"max\">max</option></select></label>\
</div>\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Edit Posture</div>\
<label class=\"setting-row\"><span class=\"meta\">Mode</span>\
<select class=\"input setting-select mono\" data-setting=\"posture\" id=\"{id_prefix}-posture\" aria-label=\"Edit posture\">\
<option value=\"ask-edits\">ask-edits</option><option value=\"read-only\">read-only</option>\
<option value=\"auto-workspace\">auto-workspace</option><option value=\"no-bars\">no-bars</option></select></label>\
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
</div>\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Session Actions</div>\
<div class=\"setting-actions\">\
<button type=\"button\" class=\"btn\" data-compact-zone2=\"50\">Compact Context</button>\
<button type=\"button\" class=\"btn\" data-undo-turn=\"1\">Undo Turn</button>\
</div></div></div>"
        ),
    );
}
