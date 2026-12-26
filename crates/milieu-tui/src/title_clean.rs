//! Session title sanitization for TUI snapshot and work-item projections.

use hexcore_protocol::{VisibleRecord, VisibleRecordKind};

const MAX_TITLE_CHARS: usize = 72;

const PREAMBLE_HEADERS: &[&str] = &[
    "[SUGGESTED_WEB_QUERIES]",
    "[PRE_GROUNDED_LOCAL_CANON]",
    "[PRE_GROUNDED_EVIDENCE]",
    "[Prior Session Handoff]",
];

pub(crate) fn has_preamble_prefix(raw: &str) -> bool {
    let trimmed = raw.trim_start();
    PREAMBLE_HEADERS.iter().any(|h| trimmed.starts_with(h))
}

pub(crate) fn is_generic_session_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("default")
        || trimmed.eq_ignore_ascii_case("default session")
    {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix("session-") {
        return !rest.is_empty()
            && rest
                .split('-')
                .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()));
    }
    false
}

/// Strips stacked grounding and handoff preambles from a raw user message.
pub(crate) fn strip_grounding_preambles(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n");
    let mut cur = normalized.trim_start().to_owned();
    while let Some(next) = peel_one_preamble(&cur) {
        let next = next.trim_start().to_owned();
        if next.len() >= cur.len() {
            break;
        }
        cur = next;
    }
    cur.trim().to_owned()
}

fn peel_one_preamble(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix("[Prior Session Handoff]") {
        let body = rest.trim_start_matches('\n');
        let blocks: Vec<&str> = body.split("\n\n").collect();
        if blocks.len() <= 1 {
            return Some(String::new());
        }
        if let Some(next_pre) = blocks.iter().position(|b| has_preamble_prefix(b)) {
            return Some(blocks[next_pre..].join("\n\n"));
        }
        let last_heading = blocks
            .iter()
            .rposition(|b| b.trim_start().starts_with("## "));
        let split_idx = match last_heading {
            Some(idx) => {
                if !blocks[idx].contains('\n') && idx + 2 < blocks.len() {
                    idx + 2
                } else {
                    idx + 1
                }
            }
            None => 1,
        };
        let split_idx = split_idx.min(blocks.len());
        return Some(blocks[split_idx..].join("\n\n"));
    }

    for header in [
        "[SUGGESTED_WEB_QUERIES]",
        "[PRE_GROUNDED_LOCAL_CANON]",
        "[PRE_GROUNDED_EVIDENCE]",
    ] {
        if let Some(rest) = text.strip_prefix(header) {
            let body = rest.trim_start_matches('\n');
            let blocks: Vec<&str> = body.split("\n\n").collect();
            if blocks.len() <= 1 {
                return Some(String::new());
            }
            let mut idx = 1usize;
            if header == "[PRE_GROUNDED_EVIDENCE]" {
                while idx + 1 < blocks.len()
                    && !has_preamble_prefix(blocks[idx])
                    && blocks[idx].trim_start().starts_with("### ")
                {
                    idx += 1;
                }
            } else {
                while idx + 1 < blocks.len()
                    && !has_preamble_prefix(blocks[idx])
                    && blocks[idx].trim_start().starts_with("- ")
                {
                    idx += 1;
                }
            }
            return Some(blocks[idx..].join("\n\n"));
        }
    }
    None
}

/// Returns a clean single-line session title with grounding/handoff preambles removed.
pub(crate) fn sanitize_session_title(raw: &str) -> String {
    let stripped = strip_grounding_preambles(raw);
    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (idx, ch) in collapsed.chars().enumerate() {
        if idx >= MAX_TITLE_CHARS {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

/// Derives a sanitized title from the first non-empty user message in `records`.
pub(crate) fn derive_snapshot_title(records: &[VisibleRecord]) -> Option<String> {
    for rec in records {
        if let VisibleRecordKind::UserMessage { content } = &rec.payload {
            let title = sanitize_session_title(content);
            if !title.is_empty() {
                return Some(title);
            }
        }
    }
    None
}
