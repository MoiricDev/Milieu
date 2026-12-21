//! Pocket Deck PWA static asset bundle and `render_workspace_html` projection.

use hexcore_protocol::json::Json;
use milieu_core::classify_tool_scope;

use crate::diff_deck::{push_html_escaped, render_diff_hunk_deck_html, wfmt};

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

/// Renders the Pocket Deck HTML shell from optional `hexcore-protocol` snapshot JSON.
/// When `authenticated` is `false`, renders a minimal pairing notice leaking zero workspace data.
#[must_use]
pub fn render_workspace_html(
    authenticated: bool,
    snapshot_json: Option<&str>,
    active_work_item_id: Option<u128>,
) -> String {
    if !authenticated {
        return render_unauthenticated_html();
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
            "<!doctype html><html lang=\"en\" data-theme=\"dark\" data-density=\"comfortable\" data-reduced-motion=\"false\" data-cursor-seq=\"{cursor_seq}\" data-turn-status=\""
        ),
    );
    push_html_escaped(&mut html, turn_status);
    wfmt(&mut html, format_args!("\" data-work-item-id=\"{wid}\">"));
    push_head(&mut html, "Milieu Pocket Deck");
    html.push_str("<body><div class=\"hx-shell\">");
    push_appbar(&mut html);
    html.push_str("<div class=\"hx-grid\">");
    push_sidebar(&mut html, wid, turn_status);
    push_stage(&mut html, snap, turn_status);
    push_inspector(&mut html, wid, cursor_seq, turn_status);
    html.push_str("</div>");
    push_mobile_tail(&mut html);
    html.push_str("<script id=\"hx-ws-files\" type=\"application/json\">[]</script><script src=\"/pocket.js\" defer></script><script src=\"/app.js\" defer></script></div></body></html>");
    html
}

fn render_unauthenticated_html() -> String {
    let mut html = String::with_capacity(1400);
    html.push_str("<!doctype html><html lang=\"en\" data-theme=\"dark\"><head>");
    push_head_inner(&mut html, "Milieu Gateway · Pairing Required");
    html.push_str("</head><body><main class=\"sf hx-pair-gate\">");
    html.push_str("<h1 style=\"margin:0 0 8px;font-size:1.2rem\">Milieu Pocket Deck</h1>");
    html.push_str("<p class=\"mut\">This device session is not paired.</p>");
    html.push_str("<p>Run <code>milieu pair</code> on the host workstation and enter the code below or scan the QR code.</p>");
    html.push_str("<form method=\"post\" action=\"/pair\" style=\"display:flex;gap:8px;margin-top:14px;flex-wrap:wrap\">");
    html.push_str("<input name=\"code\" type=\"text\" inputmode=\"text\" autocomplete=\"one-time-code\" autocapitalize=\"characters\" spellcheck=\"false\" placeholder=\"ABCD-EFGH\" required class=\"hx-composer-in\" style=\"flex:1;min-width:160px;text-transform:uppercase;letter-spacing:0.12em\">");
    html.push_str("<button type=\"submit\" class=\"btn btn-pri\">Pair</button></form>");
    html.push_str("</main></body></html>");
    html
}

fn push_head(html: &mut String, title: &str) {
    html.push_str("<head>");
    push_head_inner(html, title);
    html.push_str("</head>");
}

fn push_head_inner(html: &mut String, title: &str) {
    html.push_str("<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover,interactive-widget=resizes-content\"><meta name=\"theme-color\" content=\"#201A17\"><link rel=\"manifest\" href=\"/manifest.webmanifest\"><link rel=\"icon\" href=\"/icon.svg\" type=\"image/svg+xml\"><link rel=\"stylesheet\" href=\"/tokens.css\"><link rel=\"stylesheet\" href=\"/app.css\"><title>");
    push_html_escaped(html, title);
    html.push_str("</title>");
}

fn push_appbar(html: &mut String) {
    html.push_str("<header class=\"hx-appbar\"><img src=\"/icon.svg\" width=\"24\" height=\"24\" alt=\"\"><span class=\"hx-wordmark\">Milieu</span><span id=\"hx-conn-pill\" class=\"pill ok-txt b\">● Connected</span><span class=\"hx-spacer\"></span><button type=\"button\" class=\"btn\" data-theme-toggle=\"1\" aria-label=\"Toggle theme\">Theme</button><button type=\"button\" class=\"btn\" data-scale-step=\"1\" aria-label=\"Adjust text size\">Aa</button><button type=\"button\" class=\"btn\" data-motion-toggle=\"1\" aria-label=\"Toggle reduced motion\">Motion</button></header>");
}

fn push_sidebar(html: &mut String, wid: u128, turn_status: &str) {
    wfmt(
        html,
        format_args!(
            "<nav class=\"hx-sidebar\" aria-label=\"Primary\"><button type=\"button\" class=\"nav-item is-selected\" aria-current=\"page\"><span>Workspace</span><span class=\"pill\">#{wid}</span></button><div class=\"hx-spacer\"></div><div class=\"sf\"><div class=\"b\">Status</div><div class=\"mut\">"
        ),
    );
    push_html_escaped(html, turn_status);
    html.push_str("</div></div></nav>");
}

fn push_stage(html: &mut String, snap: Option<&Json>, turn_status: &str) {
    html.push_str("<main class=\"hx-stage\"><div class=\"hx-mobile-chips\"><select id=\"hx-workflow-select\" class=\"pill pill-accent\" aria-label=\"Workflow composite\"><option value=\"generalist\">Generalist</option><option value=\"planning\">Planning</option><option value=\"research\">Research</option><option value=\"engineering\">Engineering</option><option value=\"bounded_rsi\">Bounded RSI</option></select><button type=\"button\" class=\"pill\" data-sheet-open=\"files\">@file</button><button type=\"button\" class=\"pill\" data-sheet-open=\"controls\">/cmd</button><button type=\"button\" class=\"pill\" data-mobile-nav=\"system\">Inspector ▴</button><span id=\"hx-outbox-pill\" class=\"pill warn-txt\" hidden></span></div>");
    let badge = match turn_status {
        "parked" => "Approval",
        "active" => "Running",
        _ => "Idle",
    };
    wfmt(
        html,
        format_args!(
            "<section class=\"sf hx-sessbar hx-desktop-only\"><div><div class=\"b hx-sess-t\">HexCore Session</div><div class=\"mut hx-sess-s\">Protocol v1 Gateway</div></div><div class=\"hx-sess-r\"><span id=\"hx-run-status\" class=\"pill pill-accent\">{badge}</span><button type=\"button\" id=\"hx-stop-btn\" class=\"btn\" aria-label=\"Stop active run\">Stop</button></div></section>"
        ),
    );
    html.push_str("<div id=\"hx-timeline\" class=\"hx-timeline\">");
    let has_records = push_snapshot_cards(html, snap);
    if !has_records {
        push_launchpad(html);
    }
    html.push_str("</div>");
    html.push_str("<section class=\"sf hx-composer\"><div id=\"hx-steer-anchor\" class=\"hx-anchor-bar\" hidden><span><strong class=\"pt\">Steer Anchor:</strong> <code id=\"hx-steer-anchor-txt\"></code></span><button type=\"button\" class=\"btn\" data-clear-anchor=\"1\">✕</button></div><textarea id=\"hx-composer-input\" class=\"hx-composer-in\" rows=\"1\" aria-label=\"Message\" placeholder=\"Describe a goal or /command…\"></textarea><div class=\"hx-composer-row\"><div class=\"hx-lanes\"><button type=\"button\" class=\"btn\" data-lane=\"steer\">Steer</button><button type=\"button\" class=\"btn\" data-lane=\"followup\">Follow-up</button><button type=\"button\" class=\"btn\" data-sheet-open=\"files\">@file</button><button type=\"button\" class=\"btn\" data-sheet-open=\"controls\">/cmd</button></div><button type=\"button\" id=\"hx-send-btn\" class=\"btn btn-pri\">Send</button></div></section></main>");
}

fn push_launchpad(html: &mut String) {
    html.push_str("<section class=\"hx-launch\" aria-label=\"Start a workflow\"><h2 class=\"hx-launch-h\">Milieu Pocket Deck</h2><p class=\"mut hx-launch-p\">Select a workflow or type a prompt below.</p><div class=\"hx-launch-grid\">");
    for (k, t, d) in [
        (
            "generalist",
            "Generalist",
            "Read-only exploration with cited evidence.",
        ),
        (
            "planning",
            "Planning",
            "Checked plan before modifying files.",
        ),
        (
            "research",
            "Research",
            "Grounded repo and web investigation.",
        ),
        (
            "engineering",
            "Engineering",
            "Sandboxed edits with diff approval.",
        ),
        (
            "bounded_rsi",
            "Bounded RSI",
            "Verified incremental improvement.",
        ),
    ] {
        wfmt(
            html,
            format_args!(
                "<button type=\"button\" class=\"hx-wf-card\" data-wf-pick=\"{k}\"><span class=\"b\">{t}</span><span class=\"mut\">{d}</span></button>"
            ),
        );
    }
    html.push_str("</div></section>");
}

fn push_snapshot_cards(html: &mut String, snap: Option<&Json>) -> bool {
    let Some(doc) = snap else {
        return false;
    };
    let mut any = false;
    if let Some(records) = doc.field("visible_records").and_then(Json::as_array) {
        for rec in records {
            any = true;
            match rec.field("kind").and_then(Json::as_str) {
                Some("user_message") => {
                    let content = rec.field("content").and_then(Json::as_str).unwrap_or("");
                    html.push_str("<article class=\"sf\"><span class=\"b\">You</span><div>");
                    push_html_escaped(html, content);
                    html.push_str("</div></article>");
                }
                Some("assistant_message") => {
                    let text = rec
                        .field("visible_text")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    html.push_str("<article class=\"sf\"><header><span class=\"b pt\">Assistant</span></header><div>");
                    push_html_escaped(html, text);
                    html.push_str("</div></article>");
                }
                Some("tool_call_settled") => {
                    let preview = rec
                        .field("inline_preview")
                        .and_then(Json::as_str)
                        .unwrap_or("");
                    html.push_str(
                        "<section class=\"sf\"><span class=\"b\">Tool</span> <span class=\"mut\">· ",
                    );
                    push_html_escaped(html, preview);
                    html.push_str("</span></section>");
                }
                _ => {}
            }
        }
    }
    if let Some(inf) = doc.field("in_flight")
        && let Some(text) = inf.field("text").and_then(Json::as_str)
        && !text.is_empty()
    {
        any = true;
        html.push_str("<article class=\"sf\" data-streaming=\"true\"><header><span class=\"b pt\">Assistant</span> <span class=\"mut\">· provisional</span></header><div data-role=\"body\">");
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
            "<section class=\"sf approval-card\" data-park-turn=\"{turn_id}\" data-park-seq=\"{seq}\"><div class=\"b pt\">Approval required</div><div>"
        ),
    );
    push_html_escaped(html, reason);
    html.push_str("</div>");
    if let Some(ap_obj) = ap {
        if let Some(diff) = ap_obj.field("unified_diff").and_then(Json::as_str) {
            let path = ap_obj.field("target_path").and_then(Json::as_str);
            html.push_str(&render_diff_hunk_deck_html(turn_id, diff, path));
        } else if let Some(cmd) = ap_obj.field("command_preview").and_then(Json::as_str) {
            html.push_str("<pre class=\"mut\">cmd: ");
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
            "<div style=\"display:flex;gap:8px;margin-top:10px;flex-wrap:wrap\"><button type=\"button\" class=\"btn btn-pri\" data-approve=\"{turn_id}\" data-seq=\"{seq}\" data-digest=\""
        ),
    );
    push_html_escaped(html, digest);
    wfmt(
        html,
        format_args!(
            "\">Approve ✓</button><button type=\"button\" class=\"btn\" data-approve-session=\"{turn_id}\" data-seq=\"{seq}\" data-scope=\"{scope_str}\" data-digest=\""
        ),
    );
    push_html_escaped(html, digest);
    wfmt(
        html,
        format_args!(
            "\"{sess_dis}>Allow Session</button><button type=\"button\" class=\"btn\" data-reject=\"{turn_id}\" data-seq=\"{seq}\">Reject ✕</button><button type=\"button\" class=\"btn\" data-review=\"{turn_id}\">Review</button></div></section>"
        ),
    );
}

fn push_inspector(html: &mut String, wid: u128, cursor_seq: u64, turn_status: &str) {
    wfmt(
        html,
        format_args!(
            "<aside id=\"hx-inspector\" class=\"hx-inspector\" aria-label=\"Inspector\"><div class=\"kv-row\"><span class=\"mut\">Work Item</span><span>{wid}</span></div><div class=\"kv-row\"><span class=\"mut\">Seq</span><span>{cursor_seq}</span></div><div class=\"kv-row\"><span class=\"mut\">Turn</span><span>"
        ),
    );
    push_html_escaped(html, turn_status);
    html.push_str("</span></div><div class=\"kv-row\"><span class=\"mut\">Cost</span><span id=\"hx-cost-lbl\">—</span></div><div class=\"kv-row\"><span class=\"mut\">Tokens</span><span id=\"hx-kv-tokens\">—</span></div><div class=\"kv-row\"><span class=\"mut\">KV Cache</span><span id=\"hx-kv-pct\">—</span></div><div class=\"bar is-amber\"><i id=\"hx-kv-bar\" style=\"width:0%\"></i></div></aside>");
}

fn push_mobile_tail(html: &mut String) {
    html.push_str("<nav class=\"hx-bottom-nav\" aria-label=\"Mobile navigation\"><button type=\"button\" class=\"hx-bnav-btn is-selected\" data-mobile-nav=\"chat\">Chat</button><button type=\"button\" class=\"hx-bnav-btn\" data-mobile-nav=\"runs\">Controls</button><button type=\"button\" class=\"hx-bnav-btn\" data-mobile-nav=\"system\">Inspector</button></nav><dialog id=\"hx-pocket-sheet\" class=\"hx-pocket-sheet\" aria-label=\"Pocket Deck palette\"><div id=\"hx-pocket-sheet-body\"></div></dialog>");
}
