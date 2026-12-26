#![forbid(unsafe_code)]

//! Prompt preamble stripping, title cleaning, and visual evidence summary formatting.

use crate::session_meta::prompt_title_snippet;

const PREAMBLE_TAGS: &[&str] = &[
    "[Prior Session Handoff]",
    "[PRE_GROUNDED_LOCAL_CANON]",
    "[PRE_GROUNDED_EVIDENCE]",
    "[SUGGESTED_WEB_QUERIES]",
];

const NOISY_OPENERS: &[&str] = &[
    "can you please ",
    "could you please ",
    "would you please ",
    "can you ",
    "could you ",
    "would you ",
    "i want you to ",
    "help me ",
    "please ",
    "let's ",
    "hey ",
    "hi ",
];

fn starts_with_preamble_tag(s: &str) -> bool {
    let t = s.trim_start();
    PREAMBLE_TAGS.iter().any(|tag| t.starts_with(tag))
}

fn consume_handoff_block(after_tag: &str) -> (String, String) {
    let body = after_tag.trim_start_matches(['\r', '\n']);
    let blocks: Vec<&str> = body.split("\n\n").collect();
    let next_tag_idx = blocks.iter().position(|b| starts_with_preamble_tag(b));
    let head = match next_tag_idx {
        Some(idx) => &blocks[..idx],
        None => blocks.as_slice(),
    };
    if head.len() <= 1 {
        let handoff = head.join("\n\n").trim().to_owned();
        let rest = match next_tag_idx {
            Some(idx) => blocks[idx..].join("\n\n"),
            None => String::new(),
        };
        return (handoff, rest);
    }
    let last_heading = head.iter().rposition(|b| b.trim_start().starts_with("## "));
    let split_idx = match last_heading {
        Some(idx) => {
            if !head[idx].contains('\n') && idx + 2 < head.len() {
                idx + 2
            } else {
                idx + 1
            }
        }
        None => 1,
    }
    .min(head.len());
    let handoff = head[..split_idx].join("\n\n").trim().to_owned();
    let rest = if split_idx < head.len() {
        blocks[split_idx..].join("\n\n")
    } else if let Some(idx) = next_tag_idx {
        blocks[idx..].join("\n\n")
    } else {
        String::new()
    };
    (handoff, rest)
}

/// Strips stacked HexCore prompt preambles (`[Prior Session Handoff]`,
/// `[PRE_GROUNDED_LOCAL_CANON]`, `[PRE_GROUNDED_EVIDENCE]`, `[SUGGESTED_WEB_QUERIES]`),
/// returning `(optional_handoff_body, clean_user_prompt)`.
pub(crate) fn strip_prompt_preambles(content: &str) -> (Option<String>, String) {
    let normalized = if content.contains('\r') {
        content.replace("\r\n", "\n")
    } else {
        content.to_owned()
    };
    let mut rest = normalized.trim_start().to_owned();
    let mut handoff: Option<String> = None;
    let mut stripped_any = false;

    for _ in 0..16 {
        let next_rest = {
            let trimmed = rest.trim_start();
            if let Some(after_tag) = trimmed.strip_prefix("[Prior Session Handoff]") {
                stripped_any = true;
                let (h, next) = consume_handoff_block(after_tag);
                if handoff.is_none() && !h.is_empty() {
                    handoff = Some(h);
                }
                Some(next)
            } else if trimmed.starts_with("[PRE_GROUNDED_EVIDENCE]") {
                stripped_any = true;
                let blocks: Vec<&str> = trimmed.split("\n\n").collect();
                let mut idx = 1usize;
                while idx < blocks.len() {
                    let b = blocks[idx].trim_start();
                    if starts_with_preamble_tag(b) {
                        break;
                    }
                    if b.starts_with("### ") || b.starts_with('{') {
                        idx += 1;
                    } else {
                        break;
                    }
                }
                Some(blocks[idx..].join("\n\n"))
            } else if trimmed.starts_with("[PRE_GROUNDED_LOCAL_CANON]")
                || trimmed.starts_with("[SUGGESTED_WEB_QUERIES]")
            {
                stripped_any = true;
                Some(match trimmed.split_once("\n\n") {
                    Some((_, tail)) => tail.to_owned(),
                    None => String::new(),
                })
            } else {
                None
            }
        };
        match next_rest {
            Some(next) => rest = next,
            None => break,
        }
    }

    if !stripped_any {
        return (None, content.to_owned());
    }
    (handoff, rest.trim().to_owned())
}

pub(crate) fn clean_session_title(raw: &str) -> String {
    let (_, stripped) = strip_prompt_preambles(raw);
    let mut s = prompt_title_snippet(&stripped);
    if s.is_empty() {
        return String::new();
    }
    let trimmed_ell = s.trim_end_matches('…').to_owned();
    let lower = trimmed_ell.to_ascii_lowercase();
    for opener in NOISY_OPENERS {
        if lower.starts_with(opener) {
            s = trimmed_ell[opener.len()..].trim().to_owned();
            break;
        }
    }
    let compact: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    let mut count = 0usize;
    let mut last_space = None;
    for ch in compact.chars() {
        if count == 0 {
            for up in ch.to_uppercase() {
                out.push(up);
            }
        } else {
            out.push(ch);
        }
        if ch == ' ' {
            last_space = Some(out.len() - 1);
        }
        count += 1;
        if count > 44 {
            let cut = last_space.filter(|&p| p >= 16).unwrap_or(out.len());
            out.truncate(cut);
            out = out.trim_end().to_owned();
            out.push('…');
            break;
        }
    }
    out
}

/// Formats `visual · *` evidence payloads as `"<title> (<count>)"` instead of raw JSON.
pub(crate) fn format_evidence_summary(title: &str, summary: &str) -> String {
    if title.starts_with("visual · ")
        && let Ok(doc) = graph_ir::decode_document(summary)
    {
        return format!("{} ({})", doc.title, doc.spec.primary_count());
    }
    summary.to_owned()
}
