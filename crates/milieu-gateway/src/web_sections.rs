//! Server-rendered workbench sections (`DESIGN.md` 10-token contract, zero inline `style=`).

use hexcore_protocol::json::Json;

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::web::short_id;
use crate::web_inspector::{
    format_top_telemetry, push_evidence_list_html, push_memory_panel_html, push_runs_list_html,
    push_trace_fields_html,
};
use crate::web_meta::SessionRenderMeta;
use crate::web_records::push_snapshot_records;
use crate::web_settings::push_settings_controls_html;

pub(crate) fn push_head(html: &mut String, title: &str) {
    html.push_str(
        "<head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover,interactive-widget=resizes-content\">\
<meta name=\"theme-color\" content=\"#0F1012\">\
<script src=\"/theme.js?v=20\"></script>\
<link rel=\"manifest\" href=\"/manifest.webmanifest?v=20\">\
<link rel=\"icon\" href=\"/icon.svg?v=20\" type=\"image/svg+xml\">\
<link rel=\"stylesheet\" href=\"/tokens.css?v=20\">\
<link rel=\"stylesheet\" href=\"/app.css?v=20\"><title>",
    );
    push_html_escaped(html, title);
    html.push_str("</title></head>");
}

pub(crate) fn push_topbar(
    html: &mut String,
    wid: u128,
    turn_status: &str,
    is_home: bool,
    meta: &SessionRenderMeta,
) {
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
    let top_tel = format_top_telemetry(meta);
    let mobile_title_hidden = if is_home { " hidden" } else { "" };
    wfmt(
        html,
        format_args!(
            "<header class=\"wb-topbar\">\
<div class=\"wb-top-left\"><span id=\"wb-conn-led\" class=\"led {led}\"></span>\
<a href=\"/\" class=\"wb-brand\">milieu</a>\
<span class=\"meta mono wb-desktop-only\">{wid_lbl}</span>\
<span id=\"wb-mobile-title\" class=\"wb-mobile-title wb-mobile-only\"{mobile_title_hidden}>"
        ),
    );
    push_html_escaped(html, &meta.title);
    html.push_str("</span><span id=\"wb-status-label\" class=\"meta mono\">");
    push_html_escaped(html, turn_status);
    let prof_slug = crate::web_settings::normalize_profile_slug(&meta.model_id);
    html.push_str("</span><span id=\"wb-profile-badge\" class=\"badge mono wb-desktop-only\" data-active-profile=\"1\">");
    push_html_escaped(html, prof_slug);
    html.push_str("</span></div><div class=\"wb-top-right\"><span id=\"wb-top-telemetry\" class=\"meta mono num wb-desktop-only\">");
    push_html_escaped(html, &top_tel);
    html.push_str(
        "</span>\
<button type=\"button\" class=\"btn-icon wb-mobile-only\" data-open-dialog=\"dlg-palette\" aria-label=\"Open command palette\">\
<svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><circle cx=\"7\" cy=\"7\" r=\"4.5\"/><path d=\"M10.5 10.5L14 14\"/></svg>\
</button>\
<button type=\"button\" class=\"btn-icon wb-mobile-only\" data-open-dialog=\"dlg-sessions\" aria-label=\"Open sessions\">\
<svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 4h12M2 8h12M2 12h8\"/></svg>\
</button>\
<button type=\"button\" class=\"btn-ghost meta mono wb-tablet-only\" data-open-dialog=\"dlg-inspector\" aria-label=\"Open inspector\">Trace</button>\
<button type=\"button\" class=\"btn-ghost meta mono wb-tablet-only\" data-open-dialog=\"dlg-settings\" aria-label=\"Open settings\">Settings</button>\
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
    let (badge_cls, badge_txt) = match turn_status {
        "parked" => ("badge badge-warn mono", "Parked"),
        "active" => ("badge badge-accent mono", "Streaming"),
        _ => ("badge badge-ok mono", "Ready"),
    };
    let diff_dot_hidden = if turn_status == "parked" {
        ""
    } else {
        " hidden"
    };
    let stop_hidden = if turn_status == "active" {
        ""
    } else {
        " hidden"
    };
    let is_mid_turn = matches!(turn_status, "active" | "parked");
    let send_label = if is_mid_turn { "Steer" } else { "Send" };
    let send_aria = if is_mid_turn {
        "Steer active turn"
    } else {
        "Send"
    };
    let input_placeholder = match turn_status {
        "active" => "Steer active turn…",
        "parked" => "Steer parked turn…",
        _ => "Message session, @file, or /cmd…",
    };
    let short_wid = short_id(&wid.to_string());
    wfmt(
        html,
        format_args!(
            "<main class=\"wb-stage\">\
<div class=\"wb-pane-hdr wb-desktop-only\">\
<div class=\"wb-stage-hdr-left\">\
<div class=\"seg-group\" role=\"tablist\" aria-label=\"Stage view\">\
<button type=\"button\" role=\"tab\" class=\"seg-btn is-active\" data-stage-view=\"stream\" aria-selected=\"true\">Stream</button>\
<button type=\"button\" role=\"tab\" class=\"seg-btn\" data-stage-view=\"diff\" aria-selected=\"false\">Diff<span id=\"wb-stage-diff-dot\" class=\"led led-warn stage-dot\"{diff_dot_hidden}></span></button>\
</div>\
<span class=\"meta mono num\">#{short_wid} · seq <span id=\"wb-stage-seq\">{cursor_seq}</span></span>\
</div>\
<span id=\"wb-park-badge\" class=\"{badge_cls}\">{badge_txt}</span></div>\
<div id=\"wb-inactive-banner\" class=\"banner banner-warn wb-global-banner\" hidden><span class=\"mono meta\">Session switched in another client — click to focus</span><button type=\"button\" class=\"btn\" data-focus-session=\"1\">Focus</button></div>\
<div id=\"wb-stream\" class=\"wb-scroll wb-stream\">"
        ),
    );
    if !push_snapshot_records(html, snap) {
        html.push_str(
            "<div class=\"wb-empty\"><h1 class=\"wb-empty-title\">New Session</h1>\
<p class=\"meta\">Submit a prompt below, or open Commands or Settings.</p></div>",
        );
    }
    wfmt(
        html,
        format_args!(
            "</div><div id=\"wb-diff-view\" class=\"wb-scroll wb-stream\" hidden></div>\
<form id=\"wb-composer\" class=\"wb-composer\">\
<div id=\"wb-steer-anchor\" class=\"banner banner-warn\" hidden><span class=\"mono meta\" id=\"wb-steer-anchor-txt\"></span><button type=\"button\" class=\"btn-ghost\" data-clear-anchor=\"1\" aria-label=\"Clear anchor\">✕</button></div>\
<div class=\"wb-composer-row\">\
<textarea id=\"wb-input\" class=\"input wb-input\" rows=\"1\" aria-label=\"Prompt\" placeholder=\"{input_placeholder}\"></textarea>\
<button type=\"button\" id=\"wb-stop-btn\" class=\"btn btn-err\"{stop_hidden} aria-label=\"Stop active turn\">Stop</button>\
<button type=\"submit\" id=\"wb-send-btn\" class=\"btn btn-accent\" disabled aria-label=\"{send_aria}\">{send_label}</button>\
</div></form></main>"
        ),
    );
}

pub(crate) fn push_mobile_nav_and_dialogs(
    html: &mut String,
    wid: u128,
    cursor_seq: u64,
    turn_status: &str,
    is_home: bool,
    meta: &SessionRenderMeta,
) {
    let diff_dot = if turn_status == "parked" {
        "<span id=\"wb-diff-dot\" class=\"led led-warn nav-dot\"></span>"
    } else {
        "<span id=\"wb-diff-dot\" class=\"led led-warn nav-dot\" hidden></span>"
    };
    let home_cls = if is_home { " is-active" } else { "" };
    let stream_cls = if is_home { "" } else { " is-active" };
    let diff_dis = if is_home {
        " disabled aria-disabled=\"true\""
    } else {
        ""
    };
    let wid_txt = if is_home {
        String::from("—")
    } else {
        format!("#{}", short_id(&wid.to_string()))
    };
    wfmt(
        html,
        format_args!(
            "<nav class=\"wb-bottom-nav wb-mobile-only\" aria-label=\"Navigation\">\
<a href=\"/\" class=\"wb-bnav{home_cls}\" data-nav-tab=\"home\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 7.5L8 2l6 5.5V14H9.5v-4h-3v4H2z\"/></svg><span>Home</span></a>\
<button type=\"button\" class=\"wb-bnav{stream_cls}\" data-mtab=\"stream\" data-nav-tab=\"stream\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 4h12M2 8h9M2 12h6\"/></svg><span>Stream</span></button>\
<button type=\"button\" class=\"wb-bnav\" data-mtab=\"diff\" data-nav-tab=\"diff\"{diff_dis}><span class=\"bnav-icon\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M5 3v6M2 6h6M8 12h6\"/></svg>{diff_dot}</span><span>Diff</span></button>\
<button type=\"button\" class=\"wb-bnav\" data-open-dialog=\"dlg-inspector\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><path d=\"M2 10h3l2-5 2 8 2-3h3\"/></svg><span>Trace</span></button>\
<button type=\"button\" class=\"wb-bnav\" data-open-dialog=\"dlg-settings\"><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"square\" aria-hidden=\"true\"><circle cx=\"8\" cy=\"8\" r=\"2.5\"/><path d=\"M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2\"/></svg><span>Settings</span></button>\
</nav>\
<dialog id=\"dlg-sessions\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Sessions\"><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Sessions</span><div class=\"wb-sheet-actions\"><button type=\"button\" class=\"btn-ghost meta mono\" data-new-session=\"1\">+ New</button><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-sessions\" aria-label=\"Close\">✕</button></div></div><div class=\"wb-rail-filter\"><input type=\"search\" class=\"input wb-sess-search\" data-sess-filter=\"1\" placeholder=\"Filter sessions…\" aria-label=\"Filter sessions\"><div class=\"wb-cat-chips\" role=\"group\" aria-label=\"Filter by kind\"><button type=\"button\" class=\"cat-chip mono is-active\" data-sess-cat=\"all\">All</button><button type=\"button\" class=\"cat-chip mono\" data-sess-cat=\"code\">Code</button><button type=\"button\" class=\"cat-chip mono\" data-sess-cat=\"research\">Res</button><button type=\"button\" class=\"cat-chip mono\" data-sess-cat=\"visual\">Viz</button></div></div><div id=\"wb-mobile-sessions\" class=\"wb-sheet-body\"><span class=\"meta\">No sessions yet.</span></div></dialog>\
<dialog id=\"dlg-inspector\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Trace &amp; Evidence\"><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Trace &amp; Evidence</span><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-inspector\" aria-label=\"Close\">✕</button></div><div class=\"sheet-seg\" role=\"tablist\" aria-label=\"Inspector sections\"><button type=\"button\" role=\"tab\" class=\"seg-btn is-active\" data-sheet-itab=\"trace\" aria-selected=\"true\">Trace</button><button type=\"button\" role=\"tab\" class=\"seg-btn\" data-sheet-itab=\"perf\" data-perf-tab=\"1\" aria-selected=\"false\">Perf</button><button type=\"button\" role=\"tab\" class=\"seg-btn\" data-sheet-itab=\"memory\" aria-selected=\"false\">Memory</button><button type=\"button\" role=\"tab\" class=\"seg-btn\" data-sheet-itab=\"evidence\" aria-selected=\"false\">Evidence</button><button type=\"button\" role=\"tab\" class=\"seg-btn\" data-sheet-itab=\"runs\" aria-selected=\"false\">Runs</button></div><div id=\"wb-mobile-trace\" class=\"wb-sheet-body\">\
<div class=\"setting-sec\" data-sheet-ipanel=\"trace\"><div class=\"setting-hdr meta\">Trace</div><div class=\"kv-list\">"
        ),
    );
    push_trace_fields_html(html, &wid_txt, cursor_seq, turn_status, meta, false);
    html.push_str("</div></div><div class=\"setting-sec\" data-sheet-ipanel=\"perf\" data-perf-panel=\"1\" hidden><div class=\"setting-hdr meta\">Performance</div>");
    crate::web_perf::push_perf_panel_html(html, &meta.perf, is_home, false);
    html.push_str("</div><div class=\"setting-sec\" data-sheet-ipanel=\"memory\" hidden><div class=\"setting-hdr meta\">Memory</div>");
    push_memory_panel_html(html, meta.latent_memory.as_ref(), is_home, false);
    html.push_str("</div><div class=\"setting-sec\" data-sheet-ipanel=\"evidence\" hidden><div class=\"setting-hdr meta\">Evidence</div>");
    push_evidence_list_html(html, &meta.evidence, false);
    html.push_str("</div><div class=\"setting-sec\" data-sheet-ipanel=\"runs\" hidden><div class=\"setting-hdr meta\">Runs</div>");
    push_runs_list_html(html, &meta.runs, is_home, false);
    html.push_str(
        "</div></div></dialog>\
<dialog id=\"dlg-settings\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Settings\"><div class=\"wb-sheet-hdr\"><span class=\"wb-sheet-title\">Settings</span><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-settings\" aria-label=\"Close\">✕</button></div><div id=\"wb-settings-body\" class=\"wb-sheet-body\">",
    );
    push_settings_controls_html(html, "wb-mset", is_home, meta);
    html.push_str(
        "</div></dialog>\
<dialog id=\"dlg-palette\" class=\"wb-sheet\" closedby=\"any\" aria-label=\"Command palette\"><div class=\"wb-sheet-hdr\"><input id=\"wb-palette-in\" type=\"text\" class=\"input wb-palette-in\" placeholder=\"Filter /cmd or @file…\"><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-palette\" aria-label=\"Close\">✕</button></div><div id=\"wb-palette-list\" class=\"wb-sheet-body\"></div></dialog>\
<dialog id=\"dlg-visual\" class=\"wb-sheet wb-sheet-visual\" closedby=\"any\" aria-label=\"Visual diagram viewer\"><div class=\"wb-sheet-hdr\"><span id=\"wb-visual-modal-title\" class=\"wb-sheet-title\">Visual</span><div class=\"wb-sheet-actions\"><button type=\"button\" class=\"btn-ghost meta mono\" data-vg-export-svg=\"modal\" aria-label=\"Export SVG\">SVG</button><button type=\"button\" class=\"btn-ghost\" data-close-dialog=\"dlg-visual\" aria-label=\"Close\">✕</button></div></div><div id=\"wb-visual-modal-tools\" class=\"vg-modal-tools\" hidden><div class=\"seg-group\" role=\"group\" aria-label=\"Diagram orientation\"><button type=\"button\" class=\"seg-btn mono\" data-vg-orient=\"tb\" aria-pressed=\"false\">Vertical</button><button type=\"button\" class=\"seg-btn mono\" data-vg-orient=\"lr\" aria-pressed=\"true\">Wide</button></div><div class=\"vg-zoom-group\" role=\"group\" aria-label=\"Zoom controls\"><button type=\"button\" class=\"btn mono\" data-vg-zoom=\"out\" aria-label=\"Zoom out\">−</button><button type=\"button\" class=\"btn mono\" data-vg-zoom=\"fit\" aria-label=\"Fit diagram\">Fit</button><button type=\"button\" class=\"btn mono\" data-vg-zoom=\"one\" aria-label=\"Actual size\">1:1</button><button type=\"button\" class=\"btn mono\" data-vg-zoom=\"in\" aria-label=\"Zoom in\">+</button></div></div><div id=\"wb-visual-modal-body\" class=\"wb-sheet-body wb-visual-modal-body\"></div></dialog>",
    );
}
