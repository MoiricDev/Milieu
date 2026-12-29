//! Per-session render metadata, human-readable titles, relative timestamps, and evidence/run extraction.

use std::time::{SystemTime, UNIX_EPOCH};

use hexcore_protocol::json::Json;

use crate::session_meta::{CachedSessionMeta, EvidenceItem, prompt_title_snippet};
use crate::web::short_id;
use crate::web_inspector::{collect_snapshot_evidence, collect_snapshot_runs};
use crate::web_title_clean::strip_prompt_preambles;

pub(crate) struct ToolRunSummary {
    pub(crate) call_id: String,
    pub(crate) tool_name: String,
    pub(crate) preview: String,
    pub(crate) running: bool,
    pub(crate) is_err: bool,
}

pub(crate) struct SessionRenderMeta {
    pub(crate) title: String,
    pub(crate) model_id: String,
    pub(crate) reasoning: String,
    pub(crate) posture: String,
    pub(crate) active_turn_id: Option<u64>,
    pub(crate) has_turns: bool,
    pub(crate) tokens: Option<u64>,
    pub(crate) kv_pct: Option<u8>,
    pub(crate) cost_uusd: Option<u64>,
    pub(crate) evidence: Vec<EvidenceItem>,
    pub(crate) runs: Vec<ToolRunSummary>,
    pub(crate) perf: crate::web_perf::SessionPerfReport,
    pub(crate) latent_memory: Option<milieu_core::LatentMemorySnapshot>,
}

pub(crate) fn extract_first_prompt_title(snap: &Json) -> Option<String> {
    let records = snap.field("visible_records").and_then(Json::as_array)?;
    for rec in records {
        if rec.field("kind").and_then(Json::as_str) == Some("user_message") {
            let content = rec.field("content").and_then(Json::as_str).unwrap_or("");
            let (_, real) = strip_prompt_preambles(content);
            let title = prompt_title_snippet(&real);
            if !title.is_empty() {
                return Some(title);
            }
        }
    }
    None
}

fn resolve_home_session(sessions: Option<&[Json]>) -> Option<&Json> {
    let list = sessions.filter(|l| !l.is_empty())?;
    if let Some(active) = list
        .iter()
        .find(|s| s.field("active").and_then(Json::as_bool) == Some(true))
    {
        return Some(active);
    }
    list.iter().max_by_key(|s| {
        let Some(v) = s
            .field("last_activity_ms")
            .or_else(|| s.field("created_ms"))
            .and_then(Json::as_u64)
        else {
            return 0;
        };
        v
    })
}

pub(crate) fn extract_render_meta(
    snap: Option<&Json>,
    sessions: Option<&[Json]>,
    wid: u128,
    cached: Option<&CachedSessionMeta>,
    is_home: bool,
) -> SessionRenderMeta {
    let wid_str = wid.to_string();
    let sess_entry = if is_home {
        resolve_home_session(sessions)
    } else {
        sessions.and_then(|list| {
            list.iter()
                .find(|s| s.field("work_item_id").and_then(Json::as_str) == Some(wid_str.as_str()))
        })
    };
    let sess_name = sess_entry
        .and_then(|s| s.field("name"))
        .and_then(Json::as_str)
        .unwrap_or("session");
    let snap_title = snap.and_then(extract_first_prompt_title);
    let title = if is_home {
        String::from("Home")
    } else {
        humanize_session_name(
            sess_name,
            &wid_str,
            snap_title
                .as_deref()
                .or_else(|| cached.and_then(|c| c.title.as_deref())),
        )
    };
    let model_id = snap
        .and_then(|d| d.field("model_id").and_then(Json::as_str))
        .or_else(|| sess_entry.and_then(|s| s.field("model_id").and_then(Json::as_str)))
        .or_else(|| cached.and_then(|c| c.model_id.as_deref()))
        .unwrap_or("")
        .to_owned();
    let reasoning = snap
        .and_then(|d| {
            d.field("reasoning")
                .or_else(|| d.field("reasoning_effort"))
                .and_then(Json::as_str)
        })
        .or_else(|| cached.and_then(|c| c.reasoning.as_deref()))
        .unwrap_or("auto")
        .to_owned();
    let posture = snap
        .and_then(|d| {
            d.field("posture")
                .or_else(|| d.field("edit_posture"))
                .and_then(Json::as_str)
        })
        .or_else(|| cached.and_then(|c| c.posture.as_deref()))
        .unwrap_or("ask-edits")
        .to_owned();
    let active_turn_id = snap
        .and_then(|d| d.field("in_flight"))
        .and_then(|inf| inf.field("turn_id"))
        .and_then(Json::as_u64);
    let records = snap
        .and_then(|d| d.field("visible_records"))
        .and_then(Json::as_array);
    let has_turns = !is_home
        && (active_turn_id.is_some()
            || snap.and_then(|d| d.field("parked")).is_some()
            || records.is_some_and(|r| !r.is_empty()));

    let tel = snap.and_then(|d| d.field("telemetry"));
    let tokens = tel
        .and_then(|t| t.field("total_tokens").and_then(Json::as_u64))
        .or_else(|| cached.and_then(|c| c.tokens));
    let kv_pct = tel
        .and_then(|t| t.field("kv_total_pct").and_then(Json::as_u64))
        .map(|v| v.min(100) as u8)
        .or_else(|| cached.and_then(|c| c.kv_pct));
    let cost_uusd = tel
        .and_then(|t| t.field("turn_cost_uusd").and_then(Json::as_u64))
        .or_else(|| cached.and_then(|c| c.cost_uusd));

    let mut evidence = collect_snapshot_evidence(snap);
    if let Some(c) = cached {
        for item in &c.evidence {
            if !evidence.contains(item) {
                evidence.push(item.clone());
            }
        }
    }
    let runs = collect_snapshot_runs(records);
    let perf = crate::web_perf::build_session_perf(&evidence, records);
    let latent_memory = snap
        .and_then(|d| d.field("latent_memory"))
        .and_then(|v| milieu_core::parse_latent_memory_json(v).ok().flatten());

    SessionRenderMeta {
        title,
        model_id,
        reasoning,
        posture,
        active_turn_id,
        has_turns,
        tokens,
        kv_pct,
        cost_uusd,
        evidence,
        runs,
        perf,
        latent_memory,
    }
}

pub(crate) fn kv_pct_bucket(pct: Option<u8>) -> u8 {
    match pct {
        None | Some(0) => 0,
        Some(v) => {
            let clamped = v.min(100);
            let rounded = ((u16::from(clamped) + 2) / 5 * 5).min(100) as u8;
            rounded.max(5)
        }
    }
}

pub(crate) fn is_timestamp_session_name(name: &str) -> bool {
    name.trim().strip_prefix("session-").is_some_and(|rest| {
        let head = rest.split('-').next().unwrap_or("");
        head.len() >= 6
            && rest
                .split('-')
                .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
    })
}

pub(crate) fn humanize_session_name(name: &str, wid: &str, prompt_title: Option<&str>) -> String {
    if let Some(title) = prompt_title.map(str::trim).filter(|s| !s.is_empty()) {
        return title.to_owned();
    }
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "default" {
        return String::from("Default Session");
    }
    if is_timestamp_session_name(trimmed) {
        return format!("Session · #{}", short_id(wid));
    }
    let spaced: String = trimmed
        .chars()
        .map(|c| if c == '-' || c == '_' { ' ' } else { c })
        .collect();
    let compact: String = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = compact.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => format!("Session · #{}", short_id(wid)),
    }
}

pub(crate) fn now_epoch_ms() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => u64::try_from(d.as_millis()).unwrap_or(u64::MAX),
        Err(_) => 0,
    }
}

pub(crate) fn json_as_i64(val: &Json) -> Option<i64> {
    match val {
        Json::Int(n) => Some(*n),
        Json::Uint(n) => i64::try_from(*n).ok(),
        _ => None,
    }
}

pub(crate) fn compact_tool_preview(args: &str, preview: &str) -> String {
    let src = if !args.trim().is_empty() && args.trim() != "{}" {
        args.trim()
    } else {
        preview.trim()
    };
    let line = src.lines().next().unwrap_or(src);
    let mut out = String::new();
    for (idx, ch) in line.chars().enumerate() {
        if idx >= 88 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

pub(crate) fn format_tool_detail(args: &str, preview: &str, handle_ref: Option<&str>) -> String {
    let mut out = String::new();
    if !args.trim().is_empty() && args.trim() != "{}" {
        out.push_str("args: ");
        out.push_str(args.trim());
    }
    let formatted_out = match serde_json::from_str::<serde_json::Value>(preview) {
        Ok(val) => serde_json::to_string_pretty(&val).unwrap_or_else(|_| preview.to_owned()),
        Err(_) => preview.to_owned(),
    };
    if !formatted_out.trim().is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(formatted_out.trim());
    }
    if let Some(href) = handle_ref.filter(|s| !s.trim().is_empty()) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("ref: ");
        out.push_str(href);
    }
    out
}
