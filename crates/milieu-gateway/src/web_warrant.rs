//! Server-rendered parked warrant approval card (`Allow Once` / `Allow Session` / `Deny`).

use hexcore_protocol::json::Json;
use milieu_core::classify_tool_scope;

use crate::diff_deck::{push_html_escaped, render_diff_hunk_deck_html, wfmt};

pub(crate) fn push_parked_card(html: &mut String, parked: &Json) {
    let mut seq = 0u64;
    if let Some(v) = parked.field("seq").and_then(Json::as_u64) {
        seq = v;
    }
    let turn_id = parked.field("turn_id").and_then(Json::as_u64).unwrap_or(1);
    let reason = parked
        .field("reason_summary")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            parked
                .field("confirm_prompt")
                .and_then(Json::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Approval required");
    let ap = parked.field("approval");
    let tool = ap
        .and_then(|a| a.field("tool_name"))
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tool");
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
        if let Some(cmd) = ap_obj
            .field("command_preview")
            .and_then(Json::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            html.push_str("<pre class=\"mono meta warrant-cmd\">");
            push_html_escaped(html, cmd);
            html.push_str("</pre>");
        }
        if let Some(diff) = ap_obj
            .field("unified_diff")
            .and_then(Json::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            let path = ap_obj.field("target_path").and_then(Json::as_str);
            html.push_str(&render_diff_hunk_deck_html(turn_id, diff, path));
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
            "\">Allow Once</button><button type=\"button\" class=\"btn\" data-approve-session=\"{turn_id}\" data-seq=\"{seq}\" data-scope=\"{scope_str}\" data-digest=\""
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
