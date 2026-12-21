//! Server-rendered workbench sections (`DESIGN.md` 10-token contract, zero inline `style=`).

use hexcore_protocol::json::Json;
use milieu_core::classify_tool_scope;

use crate::diff_deck::{push_html_escaped, render_diff_hunk_deck_html, wfmt};
use crate::web::short_id;
use crate::web_settings::push_settings_controls_html;

pub(crate) fn push_head(html: &mut String, title: &str) {
    html.push_str(
        "<head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover,interactive-widget=resizes-content\">\
<meta name=\"theme-color\" content=\"#0F1012\">\
<link rel=\"manifest\" href=\"/manifest.webmanifest?v=9\">\
<link rel=\"icon\" href=\"/icon.svg?v=9\" type=\"image/svg+xml\">\
<link rel=\"stylesheet\" href=\"/tokens.css?v=9\">\
<link rel=\"stylesheet\" href=\"/app.css?v=9\"><title>",
    );
    push_html_escaped(html, title);
    html.push_str("</title></head>");
}

pub(crate) fn push_topbar(html: &mut String, wid: u128, turn_status: &str, is_home: bool) {
    let led = if turn_status == "parked" {
        "led-warn"
    } else {
        "led-ok"
    };
    let wid_lbl = if is_home {
        String::new()
    } else {
        format!("#{} · ", short_id(&wid.to_string()))
    };
    wfmt(
        html,
        format_args!(
            "<header class=\"wb-topbar\">\
<div class=\"wb-top-left\"><span id=\"wb-conn-led\" class=\"led {led}\"></span>\
<a href=\"/\" class=\"wb-brand\">milieu</a>\
<span class=\"meta mono wb-desktop-only\">{wid_lbl}</span>\
<span id=\"wb-status-label\" class=\"meta mono\">"
        ),
    );
    push_html_escaped(html, turn_status);
    html.push_str(
        "</span></div>\
<div class=\"wb-top-right\">\
<span id=\"wb-top-telemetry\" class=\"meta mono num wb-desktop-only\">— tok · KV — · —</span>\
<button type=\"button\" class=\"btn-icon wb-mobile-only\" data-open-dialog=\"dlg-sessions\" aria-label=\"Open sessions\">\
<svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 4h12M2 8h12M2 12h8\"/></svg>\
</button>\
<button type=\"button\" class=\"btn-ghost meta mono wb-desktop-only\" data-open-dialog=\"dlg-settings\" aria-label=\"Open settings\">Settings</button>\
<button type=\"button\" class=\"btn-ghost meta mono wb-desktop-only\" data-theme-toggle=\"1\" aria-label=\"Toggle theme\">Obsidian</button>\
<button type=\"button\" class=\"kbd wb-desktop-only\" data-open-dialog=\"dlg-palette\" aria-label=\"Open command palette\">^K</button>\
</div></header>",
    );
}

pub(crate) fn push_stage(
    html: &mut String,
    snap: Option<&Json>,
    wid: u128,
    cursor_seq: u64,
    turn_status: &str,
) {
    let parked_badge = if turn_status == "parked" {
        "<span id=\"wb-park-badge\" class=\"badge badge-warn mono\">Parked</span>"
    } else {
        "<span id=\"wb-park-badge\" class=\"badge badge-ok mono\">Ready</span>"
    };
    let stop_hidden = if turn_status == "active" {
        ""
    } else {
        " hidden"
    };
    let short_wid = short_id(&wid.to_string());
    wfmt(
        html,
        format_args!(
            "<main class=\"wb-stage\">\
<div class=\"wb-pane-hdr wb-desktop-only\"><span class=\"wb-stage-title\">Stream <span class=\"meta mono num\">#{short_wid} · seq {cursor_seq}</span></span>{parked_badge}</div>\
<div id=\"wb-stream\" class=\"wb-scroll wb-stream\">"
        ),
    );
    if !push_snapshot_records(html, snap) {
        html.push_str(
            "<div class=\"wb-empty\"><h1 class=\"wb-empty-title\">New Session</h1>\
<p class=\"meta\">Submit a prompt or open Settings / palette (<code>^K</code>).</p></div>",
        );
    }
    wfmt(
        html,
        format_args!(
            "</div><div id=\"wb-diff-view\" class=\"wb-scroll wb-stream\" hidden></div>\
<form id=\"wb-composer\" class=\"wb-composer\">\
<div class=\"wb-composer-meta\">\
<div class=\"wb-lanes\"><span class=\"meta\">Lane</span>\
<button type=\"button\" class=\"lane-btn is-active mono\" data-lane=\"immediate\">immediate</button>\
<button type=\"button\" class=\"lane-btn mono\" data-lane=\"steer\">steer</button>\
<button type=\"button\" class=\"lane-btn mono\" data-lane=\"followup\">follow-up</button></div>\
<button type=\"button\" class=\"btn-ghost meta mono wb-desktop-only\" data-open-dialog=\"dlg-palette\">@file · /cmd</button>\
</div>\
<div id=\"wb-steer-anchor\" class=\"banner banner-warn\" hidden><span class=\"mono meta\" id=\"wb-steer-anchor-txt\"></span><button type=\"button\" class=\"btn-ghost\" data-clear-anchor=\"1\" aria-label=\"Clear anchor\">✕</button></div>\
<div class=\"wb-composer-row\">\
<textarea id=\"wb-input\" class=\"input wb-input\" rows=\"1\" aria-label=\"Prompt\" placeholder=\"Message session, @file, or /cmd…\"></textarea>\
<button type=\"button\" id=\"wb-stop-btn\" class=\"btn btn-err\"{stop_hidden} aria-label=\"Stop active turn\">Stop</button>\
<button type=\"submit\" id=\"wb-send-btn\" class=\"btn btn-accent\" aria-label=\"Send\">Send</button>\
</div></form></main>"
        ),
    );
}

pub(crate) fn push_inspector(
    html: &mut String,
    wid: u128,
    cursor_seq: u64,
    turn_status: &str,
    is_home: bool,
) {
    let wid_txt = if is_home {
        String::from("—")
    } else {
        format!("#{}", short_id(&wid.to_string()))
    };
    wfmt(
        html,
        format_args!(
            "<aside class=\"wb-inspector\" aria-label=\"Inspector\">\
<div class=\"wb-pane-hdr wb-tabs\" role=\"tablist\">\
<button type=\"button\" role=\"tab\" class=\"wb-tab is-active\" data-itab=\"trace\" aria-selected=\"true\">Trace</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"evidence\" aria-selected=\"false\">Evidence</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"runs\" aria-selected=\"false\">Runs</button>\
<button type=\"button\" role=\"tab\" class=\"wb-tab\" data-itab=\"settings\" aria-selected=\"false\">Settings</button>\
</div>\
<div id=\"wb-insp-body\" class=\"wb-scroll wb-insp-body\">\
<div class=\"kv-list\" data-ipanel=\"trace\">\
<div class=\"kv-row\"><span class=\"meta\">Work item</span><span class=\"mono num\">{wid_txt}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Cursor seq</span><span id=\"wb-seq\" class=\"mono num\">{cursor_seq}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Turn state</span><span id=\"wb-turn-state\" class=\"mono\">"
        ),
    );
    push_html_escaped(html, turn_status);
    html.push_str(
        "</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Tokens</span><span id=\"wb-tokens\" class=\"mono num\">—</span></div>\
<div class=\"kv-row\"><span class=\"meta\">KV cache</span><span id=\"wb-kv\" class=\"mono num\">—</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Cost</span><span id=\"wb-cost\" class=\"mono num\">—</span></div>\
<div class=\"kv-bar\"><i id=\"wb-kv-bar\" class=\"kv-bar-fill\"></i></div>\
</div>\
<div class=\"kv-list\" data-ipanel=\"evidence\" hidden>\
<div class=\"kv-row\"><span class=\"meta\">Tokens contract</span><span class=\"mono ok-txt\">10 / 10</span></div>\
<div class=\"kv-row\"><span class=\"meta\">CSP style-src</span><span class=\"mono ok-txt\">self</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Cookie policy</span><span class=\"mono\">SameSite=Lax</span></div>\
</div>\
<div class=\"kv-list\" data-ipanel=\"runs\" hidden><div id=\"wb-runs-list\" class=\"kv-list\"><span class=\"meta\">No runs yet.</span></div></div>\
<div class=\"kv-list\" data-ipanel=\"settings\" hidden>",
    );
    push_settings_controls_html(html, "wb-set", is_home);
    html.push_str("</div></div></aside>");
}

pub(crate) fn push_mobile_nav_and_dialogs(html: &mut String, turn_status: &str, is_home: bool) {
    let diff_dot = if turn_status == "parked" {
        "<span id=\"wb-diff-dot\" class=\"led led-warn nav-dot\"></span>"
    } else {
        "<span id=\"wb-diff-dot\" class=\"led led-warn nav-dot\" hidden></span>"
    };
    let home_cls = if is_home { " is-active" } else { "" };
    let stream_cls = if is_home { "" } else { " is-active" };
    wfmt(
        html,
        format_args!(
            "<nav class=\"wb-bottom-nav wb-mobile-only\" aria-label=\"Navigation\">\
<a href=\"/\" class=\"wb-bnav{home_cls}\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 7.5L8 2l6 5.5V14H9.5v-4h-3v4H2z\"/></svg><span>Home</span></a>\
<button type=\"button\" class=\"wb-bnav{stream_cls}\" data-mtab=\"stream\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 4h12M2 8h9M2 12h6\"/></svg><span>Stream</span></button>\
<button type=\"button\" class=\"wb-bnav\" data-mtab=\"diff\"><span class=\"bnav-icon\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M5 3v6M2 6h6M8 12h6\"/></svg>{diff_dot}</span><span>Diff</span></button>\
<button type=\"button\" class=\"wb-bnav\" data-open-dialog=\"dlg-inspector\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 10h3l2-5 2 8 2-3h3\"/></svg><span>Trace</span></button>\
<button type=\"button\" class=\"wb-bnav\" data-open-dialog=\"dlg-settings\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><circle cx=\"8\" cy=\"8\" r=\"2.5\"/><path d=\"M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2\"/></svg><span>Settings</span></button>\
</nav>\
<dialog id=\"dlg-sessions\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Sessions\"><div class=\"wb-sheet-handle wb-mobile-only\" aria-hidden=\"true\"></div><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Sessions</span><div class=\"wb-sheet-actions\"><button type=\"button\" class=\"btn-ghost meta mono\" data-new-session=\"1\">+ New</button><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-sessions\" aria-label=\"Close\">✕</button></div></div><div id=\"wb-mobile-sessions\" class=\"wb-sheet-body\"><span class=\"meta\">No sessions yet.</span></div></dialog>\
<dialog id=\"dlg-inspector\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Trace\"><div class=\"wb-sheet-handle wb-mobile-only\" aria-hidden=\"true\"></div><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Trace &amp; Evidence</span><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-inspector\" aria-label=\"Close\">✕</button></div><div id=\"wb-mobile-trace\" class=\"wb-sheet-body\"></div></dialog>\
<dialog id=\"dlg-runs\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Runs\"><div class=\"wb-sheet-handle wb-mobile-only\" aria-hidden=\"true\"></div><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Runs</span><div class=\"wb-sheet-actions\"><button type=\"button\" class=\"btn-ghost meta mono\" data-new-session=\"1\">+ New</button><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-runs\" aria-label=\"Close\">✕</button></div></div><div id=\"wb-mobile-runs\" class=\"wb-sheet-body\"><span class=\"meta\">No runs yet.</span></div></dialog>\
<dialog id=\"dlg-settings\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Settings\"><div class=\"wb-sheet-handle wb-mobile-only\" aria-hidden=\"true\"></div><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Settings</span><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-settings\" aria-label=\"Close\">✕</button></div><div id=\"wb-settings-body\" class=\"wb-sheet-body\">"
        ),
    );
    push_settings_controls_html(html, "wb-mset", is_home);
    html.push_str(
        "</div></dialog>\
<dialog id=\"dlg-palette\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Command palette\"><div class=\"wb-sheet-handle wb-mobile-only\" aria-hidden=\"true\"></div><div class=\"wb-sheet-hdr\"><input id=\"wb-palette-in\" type=\"text\" class=\"input wb-palette-in\" placeholder=\"Filter /cmd or @file…\"><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-palette\" aria-label=\"Close\">✕</button></div><div id=\"wb-palette-list\" class=\"wb-sheet-body\"></div></dialog>",
    );
}

fn push_snapshot_records(html: &mut String, snap: Option<&Json>) -> bool {
    let Some(doc) = snap else {
        return false;
    };
    let mut any = false;
    let mut last_asst_text: Option<&str> = None;
    if let Some(records) = doc.field("visible_records").and_then(Json::as_array) {
        for rec in records {
            any = true;
            match rec.field("kind").and_then(Json::as_str) {
                Some("user_message") => {
                    let content = rec.field("content").and_then(Json::as_str).unwrap_or("");
                    html.push_str("<article class=\"msg msg-user\"><div class=\"meta\">Prompt</div><div class=\"msg-body\">");
                    push_html_escaped(html, content);
                    html.push_str("</div></article>");
                }
                Some("assistant_message") => {
                    let text = rec
                        .field("visible_text")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    last_asst_text = Some(text);
                    html.push_str("<article class=\"msg msg-asst\"><div class=\"meta\">Assistant</div><div class=\"msg-body\">");
                    push_html_escaped(html, text);
                    html.push_str("</div></article>");
                }
                Some("tool_call_settled") => {
                    let preview = rec
                        .field("inline_preview")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    html.push_str("<details class=\"tool-row\"><summary class=\"tool-summary\"><span class=\"ok-txt\">✓</span><span class=\"mono tool-name\">tool</span><span class=\"meta mono tool-preview\">");
                    push_html_escaped(html, preview);
                    html.push_str("</span></summary><div class=\"tool-detail mono meta\">");
                    push_html_escaped(html, preview);
                    html.push_str("</div></details>");
                }
                _ => {}
            }
        }
    }
    if let Some(inf) = doc.field("in_flight")
        && let Some(text) = inf.field("text").and_then(Json::as_str)
        && !text.is_empty()
        && !last_asst_text.is_some_and(|prev| prev.trim() == text.trim())
    {
        any = true;
        html.push_str("<article class=\"msg msg-asst\" data-streaming=\"true\"><div class=\"meta\">Assistant · provisional</div><div class=\"msg-body\" data-role=\"body\">");
        push_html_escaped(html, text);
        html.push_str("</div></article>");
    }
    if let Some(parked) = doc.field("parked") {
        any = true;
        push_parked_card(html, parked);
    }
    any
}

fn push_parked_card(html: &mut String, parked: &Json) {
    let mut seq = 0u64;
    if let Some(v) = parked.field("seq").and_then(Json::as_u64) {
        seq = v;
    }
    let turn_id = parked.field("turn_id").and_then(Json::as_u64).unwrap_or(1);
    let reason = parked
        .field("reason_summary")
        .and_then(Json::as_str)
        .unwrap_or("Approval required");
    let ap = parked.field("approval");
    let tool = ap
        .and_then(|a| a.field("tool_name"))
        .and_then(Json::as_str)
        .unwrap_or("");
    let digest = ap
        .and_then(|a| a.field("digest"))
        .and_then(Json::as_str)
        .unwrap_or("");
    let scope = classify_tool_scope(tool);
    wfmt(
        html,
        format_args!(
            "<section class=\"warrant-card\" data-park-turn=\"{turn_id}\" data-park-seq=\"{seq}\"><div class=\"warrant-hdr\"><span class=\"warn-txt mono\">◐ Warrant parked</span><span class=\"meta mono num\">seq {seq}</span></div><div class=\"msg-body\">"
        ),
    );
    push_html_escaped(html, reason);
    html.push_str("</div>");
    if let Some(ap_obj) = ap {
        if let Some(diff) = ap_obj.field("unified_diff").and_then(Json::as_str) {
            let path = ap_obj.field("target_path").and_then(Json::as_str);
            html.push_str(&render_diff_hunk_deck_html(turn_id, diff, path));
        } else if let Some(cmd) = ap_obj.field("command_preview").and_then(Json::as_str) {
            html.push_str("<pre class=\"mono meta warrant-cmd\">");
            push_html_escaped(html, cmd);
            html.push_str("</pre>");
        }
    }
    let scope_str = scope.map_or("", |s| s.as_str());
    let sess_dis = if scope.is_some() {
        ""
    } else {
        " disabled aria-disabled=\"true\""
    };
    wfmt(
        html,
        format_args!(
            "<div class=\"warrant-actions\"><button type=\"button\" class=\"btn btn-ok\" data-approve=\"{turn_id}\" data-seq=\"{seq}\" data-digest=\""
        ),
    );
    push_html_escaped(html, digest);
    wfmt(
        html,
        format_args!(
            "\">Approve</button><button type=\"button\" class=\"btn\" data-approve-session=\"{turn_id}\" data-seq=\"{seq}\" data-scope=\"{scope_str}\" data-digest=\""
        ),
    );
    push_html_escaped(html, digest);
    wfmt(
        html,
        format_args!(
            "\"{sess_dis}>Allow Session</button><button type=\"button\" class=\"btn btn-err\" data-reject=\"{turn_id}\" data-seq=\"{seq}\">Deny</button></div></section>"
        ),
    );
}
