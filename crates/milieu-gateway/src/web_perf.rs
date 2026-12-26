#![forbid(unsafe_code)]

//! Optional Session Performance panel parsing and WAL fallback derivation.

use std::collections::BTreeMap;

use hexcore_protocol::json::Json;

use crate::session_meta::EvidenceItem;
pub use crate::web_perf_render::push_perf_panel_html;
use crate::web_records::{index_tool_records, is_tool_result_error};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerfLane {
    pub lane: String,
    pub model: String,
    pub origin: String,
    pub requested_tier: String,
    pub effective_tier: String,
    pub custody: String,
    pub calls: u32,
    pub input: u64,
    pub cached_read: u64,
    pub output: u64,
    pub reasoning: u64,
    pub visible_output: u64,
    pub kv_hit_pct: u8,
    pub cost_uusd: u64,
    pub wall_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerfToolRow {
    pub name: String,
    pub calls: u64,
    pub errs: u64,
    pub ms: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnPerfEntry {
    pub turn_id: u64,
    pub input: u64,
    pub cached_read: u64,
    pub kv_hit_pct: u8,
    pub output: u64,
    pub cost_uusd: u64,
    pub wall_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionPerfReport {
    pub has_data: bool,
    pub wal_derived: bool,
    pub profile: String,
    pub provider: String,
    pub requested_tier: String,
    pub effective_tier: String,
    pub custody: String,
    pub reasoning_effort: String,
    pub total_input: u64,
    pub total_cached_read: u64,
    pub kv_hit_pct: u8,
    pub total_output: u64,
    pub total_reasoning: u64,
    pub total_visible: u64,
    pub zone2_ctx_pct: u8,
    pub total_wall_ms: u64,
    pub avg_tok_per_sec: u64,
    pub total_cost_uusd: u64,
    pub pricing_known: bool,
    pub total_tool_calls: u64,
    pub total_tool_errors: u64,
    pub total_tool_bytes: u64,
    pub overhead_x10: u64,
    pub pre_ground_local_hits: u32,
    pub pre_ground_web_queries: u32,
    pub pre_ground_saved_bytes: u64,
    pub lanes: Vec<PerfLane>,
    pub by_tool: Vec<PerfToolRow>,
    pub turns: Vec<TurnPerfEntry>,
}

fn j_str(obj: &Json, key: &str) -> String {
    obj.field(key)
        .and_then(Json::as_str)
        .map_or_else(String::new, str::to_owned)
}

fn j_u64(obj: &Json, key: &str) -> u64 {
    let Some(v) = obj.field(key).and_then(Json::as_u64) else {
        return 0;
    };
    v
}

fn pct_of(part: u64, whole: u64) -> u8 {
    part.saturating_mul(100)
        .checked_div(whole)
        .map_or(0, |v| v.min(100) as u8)
}

fn add_tool(
    map: &mut BTreeMap<String, PerfToolRow>,
    name: String,
    calls: u64,
    errs: u64,
    ms: u64,
    bytes: u64,
) {
    let e = map.entry(name.clone()).or_insert(PerfToolRow {
        name,
        calls: 0,
        errs: 0,
        ms: 0,
        bytes: 0,
    });
    e.calls = e.calls.saturating_add(calls);
    e.errs = e.errs.saturating_add(errs);
    e.ms = e.ms.saturating_add(ms);
    e.bytes = e.bytes.saturating_add(bytes);
}

fn lane_rank(lane: &str) -> u8 {
    match lane {
        "runner" => 0,
        "synthesis" => 1,
        "sidecar" => 2,
        "arbiter" => 3,
        "tie_breaker" => 4,
        _ => 5,
    }
}

fn add_lane(map: &mut BTreeMap<(String, String), PerfLane>, ln: &Json) {
    let (lane, model) = (j_str(ln, "lane"), j_str(ln, "model"));
    let e = map.entry((lane.clone(), model.clone())).or_default();
    e.lane = lane;
    e.model = model;
    e.origin = j_str(ln, "origin");
    e.requested_tier = j_str(ln, "requested_tier");
    e.effective_tier = j_str(ln, "effective_tier");
    e.custody = j_str(ln, "custody");
    e.calls = e.calls.saturating_add(1);
    e.input = e.input.saturating_add(j_u64(ln, "input"));
    e.cached_read = e.cached_read.saturating_add(j_u64(ln, "cached_read"));
    e.output = e.output.saturating_add(j_u64(ln, "output"));
    e.reasoning = e.reasoning.saturating_add(j_u64(ln, "reasoning"));
    e.visible_output = e.visible_output.saturating_add(j_u64(ln, "visible_output"));
    e.cost_uusd = e.cost_uusd.saturating_add(j_u64(ln, "cost_uusd"));
    e.wall_ms = e.wall_ms.saturating_add(j_u64(ln, "wall_ms"));
    e.kv_hit_pct = pct_of(e.cached_read, e.input);
}

fn finalize_report(r: &mut SessionPerfReport, map: BTreeMap<String, PerfToolRow>) {
    r.kv_hit_pct = pct_of(r.total_cached_read, r.total_input);
    if let Some(tps) = r
        .total_output
        .saturating_mul(1_000)
        .checked_div(r.total_wall_ms)
    {
        r.avg_tok_per_sec = tps;
    }
    let denom = r.total_visible.max(1);
    r.overhead_x10 = r
        .total_reasoning
        .saturating_add(r.total_tool_bytes / 4)
        .saturating_mul(10)
        / denom;
    let mut rows: Vec<PerfToolRow> = map.into_values().collect();
    rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    r.by_tool = rows;
}

pub fn build_session_perf_from_events(
    events: &[(u64, &str, &str)],
    records: Option<&[Json]>,
) -> SessionPerfReport {
    let mut r = SessionPerfReport::default();
    let mut tool_map: BTreeMap<String, PerfToolRow> = BTreeMap::new();
    let mut lane_map: BTreeMap<(String, String), PerfLane> = BTreeMap::new();
    for &(turn_id, title, summary) in events {
        if title != "perf · turn" {
            continue;
        }
        let Ok(j) = Json::parse(summary) else {
            continue;
        };
        ingest_turn_json(&mut r, &mut tool_map, &mut lane_map, turn_id, &j);
    }
    if r.has_data {
        let mut lanes: Vec<PerfLane> = lane_map.into_values().collect();
        lanes.sort_by(|a, b| {
            lane_rank(&a.lane)
                .cmp(&lane_rank(&b.lane))
                .then_with(|| a.model.cmp(&b.model))
        });
        r.lanes = lanes;
        finalize_report(&mut r, tool_map);
        return r;
    }
    derive_wal_fallback(records)
}

fn ingest_turn_json(
    r: &mut SessionPerfReport,
    tool_map: &mut BTreeMap<String, PerfToolRow>,
    lane_map: &mut BTreeMap<(String, String), PerfLane>,
    turn_id: u64,
    j: &Json,
) {
    r.has_data = true;
    r.profile = j_str(j, "profile");
    r.provider = j_str(j, "provider");
    r.requested_tier = j_str(j, "requested_tier");
    r.effective_tier = j_str(j, "effective_tier");
    r.custody = j_str(j, "custody");
    r.reasoning_effort = j_str(j, "reasoning_effort");
    r.total_cost_uusd = r.total_cost_uusd.saturating_add(j_u64(j, "cost_uusd"));
    r.pricing_known = j.field("pricing_known").and_then(Json::as_bool) == Some(true);
    let (mut ti, mut tc, mut to, mut t_ms) = (0u64, 0u64, 0u64, 0u64);
    if let Some(tk) = j.field("tokens") {
        ti = j_u64(tk, "input");
        tc = j_u64(tk, "cached_read");
        to = j_u64(tk, "output");
        r.total_input = r.total_input.saturating_add(ti);
        r.total_cached_read = r.total_cached_read.saturating_add(tc);
        r.total_output = r.total_output.saturating_add(to);
        r.total_reasoning = r.total_reasoning.saturating_add(j_u64(tk, "reasoning"));
        r.total_visible = r.total_visible.saturating_add(j_u64(tk, "visible_output"));
        r.zone2_ctx_pct = j_u64(tk, "zone2_ctx_pct").min(100) as u8;
    }
    if let Some(tm) = j.field("timing") {
        t_ms = j_u64(tm, "wall_ms");
        r.total_wall_ms = r.total_wall_ms.saturating_add(t_ms);
    }
    if let Some(pg) = j.field("pre_ground") {
        r.pre_ground_local_hits = r
            .pre_ground_local_hits
            .saturating_add(j_u64(pg, "local_hits") as u32);
        r.pre_ground_web_queries = r
            .pre_ground_web_queries
            .saturating_add(j_u64(pg, "web_queries") as u32);
        r.pre_ground_saved_bytes = r
            .pre_ground_saved_bytes
            .saturating_add(j_u64(pg, "saved_bytes"));
    }
    if let Some(lanes) = j.field("lanes").and_then(Json::as_array) {
        for ln in lanes {
            add_lane(lane_map, ln);
        }
    }
    if let Some(tl) = j.field("tools") {
        r.total_tool_calls = r.total_tool_calls.saturating_add(j_u64(tl, "calls"));
        r.total_tool_errors = r.total_tool_errors.saturating_add(j_u64(tl, "errors"));
        r.total_tool_bytes = r
            .total_tool_bytes
            .saturating_add(j_u64(tl, "payload_bytes"));
        if let Some(arr) = tl.field("by_tool").and_then(Json::as_array) {
            for row in arr {
                add_tool(
                    tool_map,
                    j_str(row, "name"),
                    j_u64(row, "calls"),
                    j_u64(row, "errs"),
                    j_u64(row, "ms"),
                    j_u64(row, "bytes"),
                );
            }
        }
    }
    r.turns.push(TurnPerfEntry {
        turn_id: j_u64(j, "turn_id").max(turn_id),
        input: ti,
        cached_read: tc,
        kv_hit_pct: pct_of(tc, ti),
        output: to,
        cost_uusd: j_u64(j, "cost_uusd"),
        wall_ms: t_ms,
    });
}

pub(crate) fn build_session_perf(
    evidence: &[EvidenceItem],
    records: Option<&[Json]>,
) -> SessionPerfReport {
    let pairs: Vec<(u64, &str, &str)> = evidence
        .iter()
        .map(|e| (e.turn_id, e.title.as_str(), e.summary.as_str()))
        .collect();
    build_session_perf_from_events(&pairs, records)
}

fn derive_wal_fallback(records: Option<&[Json]>) -> SessionPerfReport {
    let Some(recs) = records.filter(|s| !s.is_empty()) else {
        return SessionPerfReport::default();
    };
    let (proposed, _) = index_tool_records(recs);
    let mut r = SessionPerfReport {
        has_data: true,
        wal_derived: true,
        ..SessionPerfReport::default()
    };
    let mut map: BTreeMap<String, PerfToolRow> = BTreeMap::new();
    for rec in recs {
        match rec.field("kind").and_then(Json::as_str) {
            Some("assistant_message") => {
                r.total_visible = r
                    .total_visible
                    .saturating_add((j_str(rec, "visible_text").len() as u64) / 4);
                r.total_reasoning = r
                    .total_reasoning
                    .saturating_add((j_str(rec, "reasoning_content").len() as u64) / 4);
            }
            Some("tool_call_settled") => {
                let name = rec
                    .field("tool_call_id")
                    .and_then(Json::as_u64)
                    .and_then(|id| proposed.get(&id).copied())
                    .map_or("tool", |(n, _)| n);
                let prev = j_str(rec, "inline_preview");
                let err = u64::from(is_tool_result_error(rec, &prev));
                let bytes = prev.len() as u64;
                r.total_tool_calls = r.total_tool_calls.saturating_add(1);
                r.total_tool_errors = r.total_tool_errors.saturating_add(err);
                r.total_tool_bytes = r.total_tool_bytes.saturating_add(bytes);
                add_tool(&mut map, name.to_owned(), 1, err, 0, bytes);
            }
            _ => {}
        }
    }
    r.total_output = r.total_visible.saturating_add(r.total_reasoning);
    finalize_report(&mut r, map);
    r
}
