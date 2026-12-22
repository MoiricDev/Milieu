//! Bounded per-session metadata cache hydrated from submits and live SSE events.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use hexcore_protocol::json::Json;
use hexcore_protocol::{
    ControlCommand, EventPayload, EvidenceExit, RequestOp, ResponseBody, SessionInfo, Submission,
    SubmissionKind,
};

use crate::daemon::{DaemonHub, next_request_id};
use crate::web_session_classify::{
    classify_from_text, clean_session_title, extract_session_summary, upgrade_category_for_tool,
};

const MAX_CACHED_SESSIONS: usize = 64;
const MAX_EVIDENCE_PER_SESSION: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EvidenceItem {
    pub(crate) turn_id: u64,
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) admission: String,
    pub(crate) exit_label: Option<String>,
    pub(crate) artifact_ref: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CachedSessionSummary {
    pub(crate) title: Option<String>,
    pub(crate) category: Option<String>,
    pub(crate) turn_count: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CachedSessionMeta {
    pub(crate) title: Option<String>,
    pub(crate) category: Option<String>,
    pub(crate) turn_count: Option<u32>,
    pub(crate) title_probed: bool,
    pub(crate) model_id: Option<String>,
    pub(crate) reasoning: Option<String>,
    pub(crate) posture: Option<String>,
    pub(crate) tokens: Option<u64>,
    pub(crate) kv_pct: Option<u8>,
    pub(crate) cost_uusd: Option<u64>,
    pub(crate) evidence: Vec<EvidenceItem>,
}

#[derive(Default)]
struct StoreInner {
    order: VecDeque<u128>,
    entries: BTreeMap<u128, CachedSessionMeta>,
}

impl StoreInner {
    fn entry_mut(&mut self, wid: u128) -> &mut CachedSessionMeta {
        if !self.entries.contains_key(&wid) {
            if self.order.len() >= MAX_CACHED_SESSIONS
                && let Some(oldest) = self.order.pop_front()
            {
                self.entries.remove(&oldest);
            }
            self.order.push_back(wid);
            self.entries.insert(wid, CachedSessionMeta::default());
        }
        self.entries
            .get_mut(&wid)
            .expect("inserted session meta entry")
    }
}

pub(crate) struct SessionMetaStore {
    inner: Mutex<StoreInner>,
}

impl SessionMetaStore {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(StoreInner::default()),
        }
    }

    pub(crate) fn get(&self, wid: u128) -> Option<CachedSessionMeta> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.entries.get(&wid).cloned()
    }

    pub(crate) fn all_summaries(&self) -> BTreeMap<u128, CachedSessionSummary> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.entries
            .iter()
            .map(|(k, v)| {
                let s = CachedSessionSummary {
                    title: v.title.clone(),
                    category: v.category.clone(),
                    turn_count: v.turn_count,
                };
                (*k, s)
            })
            .collect()
    }

    pub(crate) fn is_summary_probed(&self, wid: u128) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.entries.get(&wid).is_some_and(|m| m.title_probed)
    }

    pub(crate) fn record_snapshot_summary(
        &self,
        wid: u128,
        title: Option<String>,
        category: &str,
        turn_count: u32,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry_mut(wid);
        entry.title_probed = true;
        entry.category = Some(category.to_owned());
        entry.turn_count = Some(turn_count);
        if entry.title.is_none()
            && let Some(t) = title.filter(|s| !s.trim().is_empty())
        {
            entry.title = Some(t);
        }
    }

    pub(crate) fn record_prompt_title(&self, wid: u128, prompt: &str) {
        let cleaned = clean_session_title(prompt);
        if cleaned.is_empty() {
            return;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry_mut(wid);
        if entry.title.is_none() {
            entry.title = Some(cleaned);
        }
    }

    pub(crate) fn record_submission(&self, sub: &Submission) {
        match &sub.kind {
            SubmissionKind::NewTurn { text, .. } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let entry = guard.entry_mut(sub.work_item_id);
                let cleaned = clean_session_title(text);
                if entry.title.is_none() && !cleaned.is_empty() {
                    entry.title = Some(cleaned);
                }
                let next_count = entry.turn_count.map_or(1, |c| c.saturating_add(1));
                entry.turn_count = Some(next_count);
                if matches!(entry.category.as_deref(), None | Some("empty" | "chat")) {
                    entry.category =
                        Some(classify_from_text(text, "", Some(next_count), "active").to_owned());
                }
            }
            SubmissionKind::Control { command } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let entry = guard.entry_mut(sub.work_item_id);
                apply_control_to_meta(entry, command);
            }
            _ => {}
        }
    }

    pub(crate) fn record_event(&self, wid: u128, payload: &EventPayload) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match payload {
            EventPayload::RuntimeTelemetry {
                total_tokens,
                kv_total_pct,
                turn_cost_uusd,
                ..
            } => {
                let entry = guard.entry_mut(wid);
                entry.tokens = Some(*total_tokens);
                entry.kv_pct = Some(*kv_total_pct);
                if let Some(cost) = turn_cost_uusd {
                    entry.cost_uusd = Some(*cost);
                }
            }
            EventPayload::ToolCallCard { tool_name, .. } => {
                let entry = guard.entry_mut(wid);
                if let Some(next) = upgrade_category_for_tool(entry.category.as_deref(), tool_name)
                {
                    entry.category = Some(next.to_owned());
                }
            }
            EventPayload::EvidencePublished {
                turn_id,
                title,
                summary,
                artifact_ref,
                admission,
                exit,
            } => {
                let entry = guard.entry_mut(wid);
                if title.starts_with("visual · ") {
                    entry.category = Some(String::from("visual"));
                }
                let exit_label = exit.as_ref().map(|ex| match ex {
                    EvidenceExit::Code(c) => format!("exit {c}"),
                    EvidenceExit::Signal(s) => format!("sig {s}"),
                });
                let item = EvidenceItem {
                    turn_id: *turn_id,
                    title: title.clone(),
                    summary: summary.clone(),
                    admission: admission.as_str().to_owned(),
                    exit_label,
                    artifact_ref: artifact_ref.clone(),
                };
                if !entry.evidence.contains(&item) {
                    if entry.evidence.len() >= MAX_EVIDENCE_PER_SESSION {
                        entry.evidence.remove(0);
                    }
                    entry.evidence.push(item);
                }
            }
            EventPayload::ControlApplied {
                ok: true,
                command,
                reasoning_effort,
                ..
            } => {
                let entry = guard.entry_mut(wid);
                apply_control_to_meta(entry, command);
                if let Some(eff) = reasoning_effort {
                    entry.reasoning = Some(eff.clone());
                }
            }
            _ => {}
        }
    }
}

fn apply_control_to_meta(entry: &mut CachedSessionMeta, cmd: &ControlCommand) {
    match cmd {
        ControlCommand::SwitchModel { model_id } => entry.model_id = Some(model_id.clone()),
        ControlCommand::SetReasoning { effort } => entry.reasoning = Some(effort.clone()),
        ControlCommand::SetPosture { posture, .. } => {
            entry.posture = Some(posture.as_str().to_owned());
        }
        _ => {}
    }
}

pub(crate) fn prompt_title_snippet(raw: &str) -> String {
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let compact: String = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (idx, ch) in compact.chars().enumerate() {
        if idx >= 52 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

pub(crate) fn sanitize_session_slug(raw: &str) -> String {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let slug: String = raw
        .chars()
        .map(|c| if ok(c) { c } else { '_' })
        .take(48)
        .collect();
    if slug.is_empty() {
        String::from("session")
    } else {
        slug
    }
}

pub(crate) fn prompt_to_slug(prompt: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for word in prompt.split_whitespace().take(6) {
        let clean: String = word
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if !clean.is_empty() {
            parts.push(clean);
        }
    }
    let joined: String = parts.join("-").chars().take(36).collect();
    let trimmed = joined.trim_matches('-');
    if trimmed.is_empty() {
        String::from("task")
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn disambiguate_slug(base: &str, existing: &[SessionInfo]) -> String {
    let clean_base = sanitize_session_slug(base);
    if !existing.iter().any(|s| s.name == clean_base) {
        return clean_base;
    }
    for idx in 2..=999u32 {
        let suffix = format!("-{idx}");
        let max_prefix = 48usize.saturating_sub(suffix.len());
        let prefix: String = clean_base.chars().take(max_prefix).collect();
        let cand = format!("{prefix}{suffix}");
        if !existing.iter().any(|s| s.name == cand) {
            return cand;
        }
    }
    format!("s-{}", next_request_id())
}

pub(crate) fn probe_session_summaries(daemon: &DaemonHub, sessions: &[SessionInfo]) {
    for s in sessions
        .iter()
        .filter(|s| !daemon.meta().is_summary_probed(s.work_item_id))
        .take(24)
    {
        let summary = match daemon.send_primary(RequestOp::Snapshot {
            work_item_id: s.work_item_id,
        }) {
            Ok((raw, env)) if matches!(env.body, ResponseBody::Ok(_)) => Json::parse(&raw)
                .ok()
                .map(|doc| extract_session_summary(&doc)),
            _ => None,
        };
        if let Some(sum) = summary {
            daemon.meta().record_snapshot_summary(
                s.work_item_id,
                sum.title,
                sum.category,
                sum.turn_count,
            );
        }
    }
}
