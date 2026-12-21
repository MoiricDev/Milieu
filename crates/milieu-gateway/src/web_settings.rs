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
<div class=\"setting-hdr meta\">Display &amp; Lane</div>\
<div class=\"setting-row\"><span class=\"meta\">Theme</span><button type=\"button\" class=\"btn\" data-theme-toggle=\"1\">Obsidian</button></div>\
<div class=\"setting-row\"><span class=\"meta\">Lane</span><div class=\"wb-lanes\">\
<button type=\"button\" class=\"lane-btn is-active mono\" data-lane=\"immediate\">immediate</button>\
<button type=\"button\" class=\"lane-btn mono\" data-lane=\"steer\">steer</button>\
<button type=\"button\" class=\"lane-btn mono\" data-lane=\"followup\">follow-up</button></div></div>\
</div>\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Session Actions</div>\
<div class=\"setting-actions\">\
<button type=\"button\" class=\"btn btn-accent\" data-new-session=\"1\">+ New Session</button>\
<button type=\"button\" class=\"btn\" data-compact-zone2=\"50\">Compact Context</button>\
<button type=\"button\" class=\"btn\" data-undo-turn=\"1\">Undo Turn</button>\
<button type=\"button\" class=\"btn\" data-open-dialog=\"dlg-palette\">Command Palette ^K</button>\
</div></div>\
<div class=\"setting-sec\">\
<div class=\"setting-hdr meta\">Runtime &amp; Security</div>\
<div class=\"kv-row\"><span class=\"meta\">Tokens contract</span><span class=\"mono ok-txt\">10 / 10</span></div>\
<div class=\"kv-row\"><span class=\"meta\">CSP style-src</span><span class=\"mono ok-txt\">self</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Cookie policy</span><span class=\"mono\">SameSite=Lax</span></div>\
</div></div>"
        ),
    );
}
