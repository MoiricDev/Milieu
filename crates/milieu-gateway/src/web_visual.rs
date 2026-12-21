//! Server-side rendering helpers for `graph-ir` visual cards, fenced blocks, and tool bursts.

use graph_ir::{decode_document, validate_document};
use milieu_visual::render_visual_html;

use crate::diff_deck::{push_html_escaped, wfmt};
use crate::session_meta::EvidenceItem;

const READ_INSPECT_TOOLS: &[&str] = &[
    "list_dir",
    "find_files",
    "read_file",
    "read_batch",
    "grep_search",
    "ast_outline",
    "diff_status",
    "realms_query",
    "arena_slice",
];

#[derive(Debug, Clone)]
pub(crate) struct PendingToolRow {
    pub(crate) call_id: String,
    pub(crate) name: String,
    pub(crate) preview: String,
    pub(crate) detail: String,
    pub(crate) running: bool,
    pub(crate) is_err: bool,
}

pub(crate) fn is_collapsible_read_tool(row: &PendingToolRow) -> bool {
    !row.running && !row.is_err && READ_INSPECT_TOOLS.contains(&row.name.as_str())
}

pub(crate) fn flush_tool_burst(html: &mut String, burst: &mut Vec<PendingToolRow>) {
    if burst.is_empty() {
        return;
    }
    if burst.len() < 3 {
        for row in burst.drain(..) {
            push_single_tool_row(html, &row);
        }
        return;
    }
    let count = burst.len();
    wfmt(
        html,
        format_args!(
            "<details class=\"tool-row tool-burst\" data-role=\"tool-burst\"><summary class=\"tool-summary\"><span class=\"ok-txt\">✓</span><span class=\"mono tool-name\">Explored {count} workspace items</span><span class=\"meta mono tool-preview\">click to expand</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-burst-body\">"
        ),
    );
    for row in burst.drain(..) {
        push_single_tool_row(html, &row);
    }
    html.push_str("</div></details>");
}

pub(crate) fn push_single_tool_row(html: &mut String, row: &PendingToolRow) {
    let (cls, glyph) = if row.running {
        ("warn-txt", "◐")
    } else if row.is_err {
        ("err-txt", "✕")
    } else {
        ("ok-txt", "✓")
    };
    html.push_str("<details class=\"tool-row\" data-call-id=\"");
    push_html_escaped(html, &row.call_id);
    wfmt(
        html,
        format_args!(
            "\"><summary class=\"tool-summary\"><span class=\"{cls}\" data-role=\"glyph\">{glyph}</span><span class=\"mono tool-name\" data-role=\"name\">"
        ),
    );
    push_html_escaped(html, &row.name);
    html.push_str("</span><span class=\"meta mono tool-preview\" data-role=\"preview\">");
    push_html_escaped(html, &row.preview);
    html.push_str("</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-detail mono meta\" data-role=\"detail\">");
    push_html_escaped(html, &row.detail);
    html.push_str("</div></details>");
}

/// Renders a settled `emit_visual` tool result inline as a `.visual-card`.
/// Returns `false` if the tool is not `emit_visual` or the payload failed validation.
pub(crate) fn try_push_emit_visual_tool_html(
    html: &mut String,
    tool_name: &str,
    preview: &str,
) -> bool {
    if tool_name != "emit_visual" {
        return false;
    }
    let Ok(parsed) = hexcore_protocol::json::Json::parse(preview) else {
        return false;
    };
    if parsed
        .field("ok")
        .and_then(hexcore_protocol::json::Json::as_bool)
        != Some(true)
    {
        return false;
    }
    let Some(vjson) = parsed
        .field("visual_json")
        .and_then(hexcore_protocol::json::Json::as_str)
    else {
        return false;
    };
    if let Ok(doc) = decode_document(vjson)
        && validate_document(&doc).is_ok()
        && let Ok(rendered) = render_visual_html(&doc)
    {
        html.push_str(&rendered);
        return true;
    }
    false
}

/// Renders a `visual · *` `EvidenceItem` inline as a `.visual-card`, returning `true` if handled.
pub(crate) fn try_push_visual_evidence_html(html: &mut String, ev: &EvidenceItem) -> bool {
    if !ev.title.starts_with("visual · ") {
        return false;
    }
    if let Ok(doc) = decode_document(&ev.summary)
        && validate_document(&doc).is_ok()
        && let Ok(rendered) = render_visual_html(&doc)
    {
        html.push_str(&rendered);
        return true;
    }
    push_visual_fallback(html, &ev.title, &ev.summary);
    true
}

/// Splits assistant Markdown on closed ```` ```visual ```` fences for SSR visual cards.
pub(crate) fn push_assistant_body_with_visuals(html: &mut String, raw: &str) {
    if !raw.contains("```visual") && !raw.contains("~~~visual") {
        push_html_escaped(html, raw);
        return;
    }
    let mut prose = String::new();
    let mut visual_buf = String::new();
    let mut in_fence: Option<(char, usize, bool)> = None;
    for line in raw.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        match in_fence {
            Some((ch, len, is_visual)) => {
                if is_fence_close(bare, ch, len) {
                    if is_visual {
                        flush_prose_segment(html, &mut prose);
                        push_fenced_visual(html, &visual_buf);
                        visual_buf.clear();
                    } else {
                        prose.push_str(line);
                    }
                    in_fence = None;
                } else if is_visual {
                    visual_buf.push_str(line);
                } else {
                    prose.push_str(line);
                }
            }
            None => {
                if let Some((ch, len, lang)) = match_fence_open(bare) {
                    let is_visual = lang.eq_ignore_ascii_case("visual");
                    if is_visual {
                        flush_prose_segment(html, &mut prose);
                    } else {
                        prose.push_str(line);
                    }
                    in_fence = Some((ch, len, is_visual));
                } else {
                    prose.push_str(line);
                }
            }
        }
    }
    if let Some((_, _, true)) = in_fence
        && !visual_buf.is_empty()
    {
        push_visual_fallback(html, "Incomplete visual block", &visual_buf);
    }
    flush_prose_segment(html, &mut prose);
}

fn flush_prose_segment(html: &mut String, prose: &mut String) {
    if prose.trim().is_empty() {
        prose.clear();
        return;
    }
    html.push_str("<div class=\"msg-md-seg\">");
    push_html_escaped(html, prose);
    html.push_str("</div>");
    prose.clear();
}

fn push_fenced_visual(html: &mut String, raw_json: &str) {
    if let Ok(doc) = decode_document(raw_json)
        && validate_document(&doc).is_ok()
        && let Ok(rendered) = render_visual_html(&doc)
    {
        html.push_str(&rendered);
    } else {
        push_visual_fallback(html, "Visual payload (raw JSON)", raw_json);
    }
}

fn push_visual_fallback(html: &mut String, label: &str, raw_json: &str) {
    html.push_str("<details class=\"tool-row\" data-role=\"visual-fallback\"><summary class=\"tool-summary\"><span class=\"warn-txt\">◐</span><span class=\"mono tool-name\">");
    push_html_escaped(html, label);
    html.push_str("</span><span class=\"meta mono tool-chev\" aria-hidden=\"true\">▸</span></summary><div class=\"tool-detail mono meta\">");
    push_html_escaped(html, raw_json.trim());
    html.push_str("</div></details>");
}

fn match_fence_open(line: &str) -> Option<(char, usize, &str)> {
    let trimmed = line.trim_start_matches(' ');
    let lead = line.len() - trimmed.len();
    if lead > 3 {
        return None;
    }
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = trimmed.bytes().take_while(|b| *b == ch as u8).count();
    if len < 3 {
        return None;
    }
    let info = trimmed[len..].trim();
    if ch == '`' && info.contains('`') {
        return None;
    }
    let lang = info.split_whitespace().next().unwrap_or("");
    Some((ch, len, lang))
}

fn is_fence_close(line: &str, ch: char, min_len: usize) -> bool {
    let t = line.trim();
    t.len() >= min_len && t.bytes().all(|b| b == ch as u8)
}
