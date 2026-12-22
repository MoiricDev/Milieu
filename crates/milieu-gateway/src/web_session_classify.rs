//! Pure semantic session classification, title cleaning, snapshot summary, and UTC date helpers.

use hexcore_protocol::json::Json;

use crate::session_meta::prompt_title_snippet;
use crate::web::short_id;
use crate::web_meta::{
    extract_first_prompt_title, is_timestamp_session_name, split_handoff_preamble,
};

const CODE_TOOLS: &str = " read_file read_batch patch_apply write_file edit_file run_command cargo_verify grep_search list_dir find_files ast_outline diff_status ";
const RESEARCH_TOOLS: &str = " web_verify_fact web_fetch realms_query ";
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
const MONTHS: &[&str] = &[
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn is_code_tool(t: &str) -> bool {
    !t.is_empty() && !t.contains(' ') && CODE_TOOLS.contains(&format!(" {t} "))
}

fn is_research_tool(t: &str) -> bool {
    !t.is_empty() && !t.contains(' ') && RESEARCH_TOOLS.contains(&format!(" {t} "))
}

pub(crate) struct SessionSnapshotSummary {
    pub(crate) title: Option<String>,
    pub(crate) category: &'static str,
    pub(crate) turn_count: u32,
}

pub(crate) const fn category_tag(cat: &str) -> &'static str {
    match cat.as_bytes() {
        b"visual" => "VIZ",
        b"code" => "CODE",
        b"research" => "RES",
        b"empty" => "IDLE",
        _ => "CHAT",
    }
}

pub(crate) fn clean_session_title(raw: &str) -> String {
    let mut s = prompt_title_snippet(raw);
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

fn has_word(hay: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = hay[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let prev_ok = idx == 0 || !hay.as_bytes()[idx - 1].is_ascii_alphanumeric();
        let next_ok = end == hay.len() || !hay.as_bytes()[end].is_ascii_alphanumeric();
        if prev_ok && next_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

pub(crate) fn classify_from_text(
    text: &str,
    name: &str,
    turn_count: Option<u32>,
    status: &str,
) -> &'static str {
    if turn_count == Some(0) && status == "idle" {
        return "empty";
    }
    let hay = format!("{text} {name}").to_ascii_lowercase();
    if "emit_visual|diagram|visual|chart|mermaid|graph"
        .split('|')
        .any(|k| hay.contains(k))
    {
        return "visual";
    }
    let code_words = "cargo crate bug fix patch refactor compile test code function git".split(' ');
    if ".rs|.toml|.js|.css".split('|').any(|k| hay.contains(k))
        || code_words.into_iter().any(|k| has_word(&hay, k))
    {
        return "code";
    }
    if "research|compare|paper|arxiv|latest|what do|folks say|benchmark|verify|source"
        .split('|')
        .any(|k| hay.contains(k))
    {
        return "research";
    }
    "chat"
}

pub(crate) fn upgrade_category_for_tool(
    current: Option<&str>,
    tool_name: &str,
) -> Option<&'static str> {
    if tool_name == "emit_visual" {
        Some("visual")
    } else if is_code_tool(tool_name) && current != Some("visual") {
        Some("code")
    } else if is_research_tool(tool_name) && !matches!(current, Some("visual" | "code")) {
        Some("research")
    } else {
        None
    }
}

pub(crate) fn extract_session_summary(snap: &Json) -> SessionSnapshotSummary {
    let raw_title = extract_first_prompt_title(snap).map(|t| clean_session_title(&t));
    let mut turn_count = 0u32;
    let mut saw_visual = false;
    let mut saw_code = false;
    let mut saw_research = false;
    if let Some(records) = snap.field("visible_records").and_then(Json::as_array) {
        for rec in records {
            match rec.field("kind").and_then(Json::as_str) {
                Some("user_message") => {
                    turn_count = turn_count.saturating_add(1);
                    if let Some(content) = rec.field("content").and_then(Json::as_str) {
                        let split = split_handoff_preamble(content);
                        let real = split.as_ref().map_or(content, |(_, p)| p.as_str());
                        if real.contains("```visual") {
                            saw_visual = true;
                        }
                    }
                }
                Some("tool_call_proposed") => {
                    if let Some(tn) = rec.field("tool_name").and_then(Json::as_str) {
                        saw_visual |= tn == "emit_visual";
                        saw_code |= is_code_tool(tn);
                        saw_research |= is_research_tool(tn);
                    }
                }
                Some("evidence_published")
                    if rec
                        .field("title")
                        .and_then(Json::as_str)
                        .is_some_and(|t| t.starts_with("visual · ")) =>
                {
                    saw_visual = true;
                }
                Some("assistant_message")
                    if rec
                        .field("visible_text")
                        .and_then(Json::as_str)
                        .is_some_and(|t| t.contains("```visual")) =>
                {
                    saw_visual = true;
                }
                _ => {}
            }
        }
    }
    let status = snap
        .field("turn_status")
        .and_then(Json::as_str)
        .unwrap_or("idle");
    let category = if turn_count == 0 && status == "idle" {
        "empty"
    } else if saw_visual {
        "visual"
    } else if saw_code {
        "code"
    } else if saw_research {
        "research"
    } else {
        classify_from_text(
            raw_title.as_deref().unwrap_or(""),
            "",
            Some(turn_count),
            status,
        )
    };
    SessionSnapshotSummary {
        title: raw_title.filter(|s| !s.is_empty()),
        category,
        turn_count,
    }
}

/// Howard Hinnant civil-from-days UTC conversion (zero external clock crates).
pub(crate) fn epoch_ms_to_ymd_hm(ts_ms: u64) -> (i32, u32, u32, u32, u32) {
    let total_secs = ts_ms / 1000;
    let days = (total_secs / 86_400) as i64;
    let day_secs = total_secs % 86_400;
    let hour = (day_secs / 3600) as u32;
    let min = ((day_secs % 3600) / 60) as u32;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m as u32, d as u32, hour, min)
}

/// Shifts UTC epoch milliseconds by JS `getTimezoneOffset()` minutes (`UTC - local`).
pub(crate) fn shift_local_ms(ts_ms: u64, tz_offset_min: i32) -> u64 {
    let clamped = i128::from(tz_offset_min.clamp(-840, 840));
    (i128::from(ts_ms) - clamped * 60_000).max(0) as u64
}

pub(crate) fn format_session_date(ts_ms: u64, now_ms: u64, tz_offset_min: i32) -> String {
    if ts_ms == 0 {
        return String::from("just now");
    }
    let local_ts = shift_local_ms(ts_ms, tz_offset_min);
    let local_now = shift_local_ms(now_ms, tz_offset_min);
    let (y, m, d, hh, mm) = epoch_ms_to_ymd_hm(local_ts);
    let (ny, _, _, _, _) = epoch_ms_to_ymd_hm(local_now);
    let today_day = local_now / 86_400_000;
    let row_day = local_ts / 86_400_000;
    let rel = if now_ms <= ts_ms {
        String::from("just now")
    } else {
        let secs = (now_ms - ts_ms) / 1000;
        if secs < 60 {
            String::from("just now")
        } else if secs < 3600 {
            format!("{}m ago", secs / 60)
        } else {
            format!("{}h ago", secs / 3600)
        }
    };
    if row_day == today_day {
        format!("{hh:02}:{mm:02} · {rel}")
    } else if row_day + 1 == today_day {
        format!("Yesterday · {hh:02}:{mm:02}")
    } else if y == ny {
        let mon = MONTHS
            .get((m.saturating_sub(1)) as usize)
            .copied()
            .unwrap_or("?");
        format!("{mon} {d} · {hh:02}:{mm:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

pub(crate) fn date_bucket(
    ts_ms: u64,
    now_ms: u64,
    tz_offset_min: i32,
    status: &str,
    cat: &str,
    is_current: bool,
) -> &'static str {
    if matches!(status, "active" | "parked") {
        return "active";
    }
    if cat == "empty" && !is_current {
        return "empty";
    }
    if ts_ms == 0 {
        return "today";
    }
    let diff = (shift_local_ms(now_ms, tz_offset_min) / 86_400_000)
        .saturating_sub(shift_local_ms(ts_ms, tz_offset_min) / 86_400_000);
    if diff == 0 {
        "today"
    } else if diff == 1 {
        "yesterday"
    } else if diff <= 7 {
        "week"
    } else {
        "earlier"
    }
}

pub(crate) fn display_title_for(
    name: &str,
    wid: &str,
    cached_title: Option<&str>,
    cat: &str,
) -> String {
    if let Some(t) = cached_title.map(str::trim).filter(|s| !s.is_empty()) {
        return clean_session_title(t);
    }
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "default" {
        return String::from("Default Session");
    }
    if is_timestamp_session_name(trimmed) {
        return if cat == "empty" {
            format!("Untitled · #{}", short_id(wid))
        } else {
            format!("Session · #{}", short_id(wid))
        };
    }
    let spaced: String = trimmed
        .chars()
        .map(|c| if c == '-' || c == '_' { ' ' } else { c })
        .collect();
    clean_session_title(&spaced)
}
