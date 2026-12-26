#![forbid(unsafe_code)]

//! Flat, hairline-bordered Ratatui Inspector `Perf` pane (`< 15%` border overhead).

use std::collections::BTreeMap;

use hexcore_protocol::{VisibleRecord, VisibleRecordKind, json::Json};
use ratatui::text::{Line, Span};

use crate::theme::TuiTheme;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TuiPerfTool {
    pub name: String,
    pub calls: u64,
    pub errs: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TuiPerfLane {
    pub lane: String,
    pub model: String,
    pub requested_tier: String,
    pub effective_tier: String,
    pub input: u64,
    pub cached_read: u64,
    pub output: u64,
    pub kv_hit_pct: u8,
    pub cost_uusd: u64,
    pub wall_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TuiPerfReport {
    pub has_data: bool,
    pub wal_derived: bool,
    pub profile: String,
    pub provider: String,
    pub requested_tier: String,
    pub effective_tier: String,
    pub custody: String,
    pub model: String,
    pub input: u64,
    pub cached_read: u64,
    pub kv_hit_pct: u8,
    pub output: u64,
    pub reasoning: u64,
    pub visible: u64,
    pub cost_uusd: u64,
    pub wall_ms: u64,
    pub lanes: Vec<TuiPerfLane>,
    pub tools: Vec<TuiPerfTool>,
}

fn j_str(j: &Json, key: &str) -> String {
    j.field(key)
        .and_then(Json::as_str)
        .map_or_else(String::new, str::to_owned)
}

fn j_u64(j: &Json, key: &str) -> u64 {
    let Some(v) = j.field(key).and_then(Json::as_u64) else {
        return 0;
    };
    v
}

impl TuiPerfReport {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn ingest_perf_evidence(&mut self, _turn_id: u64, summary_json: &str) {
        let Ok(j) = Json::parse(summary_json) else {
            return;
        };
        if self.wal_derived {
            self.clear();
        }
        self.has_data = true;
        self.wal_derived = false;
        self.profile = j_str(&j, "profile");
        self.provider = j_str(&j, "provider");
        self.requested_tier = j_str(&j, "requested_tier");
        self.effective_tier = j_str(&j, "effective_tier");
        self.custody = j_str(&j, "custody");
        self.cost_uusd = self.cost_uusd.saturating_add(j_u64(&j, "cost_uusd"));
        if let Some(lanes) = j.field("lanes").and_then(Json::as_array) {
            if let Some(first) = lanes.first() {
                self.model = j_str(first, "model");
            }
            let mut map: BTreeMap<(String, String), TuiPerfLane> = self
                .lanes
                .drain(..)
                .map(|l| ((l.lane.clone(), l.model.clone()), l))
                .collect();
            for ln in lanes {
                let (lane, model) = (j_str(ln, "lane"), j_str(ln, "model"));
                let e = map.entry((lane.clone(), model.clone())).or_default();
                e.lane = lane;
                e.model = model;
                e.requested_tier = j_str(ln, "requested_tier");
                e.effective_tier = j_str(ln, "effective_tier");
                e.input = e.input.saturating_add(j_u64(ln, "input"));
                e.cached_read = e.cached_read.saturating_add(j_u64(ln, "cached_read"));
                e.output = e.output.saturating_add(j_u64(ln, "output"));
                e.cost_uusd = e.cost_uusd.saturating_add(j_u64(ln, "cost_uusd"));
                e.wall_ms = e.wall_ms.saturating_add(j_u64(ln, "wall_ms"));
                e.kv_hit_pct = e
                    .cached_read
                    .saturating_mul(100)
                    .checked_div(e.input)
                    .map_or(0, |v| v.min(100) as u8);
            }
            let rank = |l: &str| match l {
                "runner" => 0,
                "synthesis" => 1,
                "sidecar" => 2,
                "arbiter" => 3,
                "tie_breaker" => 4,
                _ => 5,
            };
            let mut rows: Vec<TuiPerfLane> = map.into_values().collect();
            rows.sort_by(|a, b| {
                rank(&a.lane)
                    .cmp(&rank(&b.lane))
                    .then_with(|| a.model.cmp(&b.model))
            });
            self.lanes = rows;
        }
        if let Some(tk) = j.field("tokens") {
            self.input = self.input.saturating_add(j_u64(tk, "input"));
            self.cached_read = self.cached_read.saturating_add(j_u64(tk, "cached_read"));
            self.output = self.output.saturating_add(j_u64(tk, "output"));
            self.reasoning = self.reasoning.saturating_add(j_u64(tk, "reasoning"));
            self.visible = self.visible.saturating_add(j_u64(tk, "visible_output"));
            self.kv_hit_pct = self
                .cached_read
                .saturating_mul(100)
                .checked_div(self.input)
                .map_or(0, |v| v.min(100) as u8);
        }
        if let Some(tm) = j.field("timing") {
            self.wall_ms = self.wall_ms.saturating_add(j_u64(tm, "wall_ms"));
        }
        if let Some(arr) = j
            .field("tools")
            .and_then(|t| t.field("by_tool"))
            .and_then(Json::as_array)
        {
            let mut map: BTreeMap<String, TuiPerfTool> =
                self.tools.drain(..).map(|t| (t.name.clone(), t)).collect();
            for row in arr {
                let name = j_str(row, "name");
                let e = map.entry(name.clone()).or_insert(TuiPerfTool {
                    name,
                    calls: 0,
                    errs: 0,
                    bytes: 0,
                });
                e.calls = e.calls.saturating_add(j_u64(row, "calls"));
                e.errs = e.errs.saturating_add(j_u64(row, "errs"));
                e.bytes = e.bytes.saturating_add(j_u64(row, "bytes"));
            }
            let mut rows: Vec<TuiPerfTool> = map.into_values().collect();
            rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
            self.tools = rows;
        }
    }

    pub fn derive_from_snapshot(&mut self, records: &[VisibleRecord]) {
        if self.has_data && !self.wal_derived {
            return;
        }
        if records.is_empty() {
            return;
        }
        let mut proposed: BTreeMap<String, String> = BTreeMap::new();
        let mut map: BTreeMap<String, TuiPerfTool> = BTreeMap::new();
        let (mut vis, mut reas) = (0u64, 0u64);
        for rec in records {
            match &rec.payload {
                VisibleRecordKind::AssistantMessage {
                    visible_text,
                    reasoning_content,
                    ..
                } => {
                    vis = vis.saturating_add((visible_text.len() / 4) as u64);
                    if let Some(rc) = reasoning_content {
                        reas = reas.saturating_add((rc.len() / 4) as u64);
                    }
                }
                VisibleRecordKind::ToolCallProposed {
                    tool_call_id,
                    tool_name,
                    ..
                } => {
                    proposed.insert(tool_call_id.to_string(), tool_name.clone());
                }
                VisibleRecordKind::ToolCallSettled {
                    tool_call_id,
                    inline_preview,
                    ..
                } => {
                    let name = proposed
                        .get(&tool_call_id.to_string())
                        .cloned()
                        .unwrap_or_else(|| String::from("tool"));
                    let e = map.entry(name.clone()).or_insert(TuiPerfTool {
                        name,
                        calls: 0,
                        errs: 0,
                        bytes: 0,
                    });
                    e.calls = e.calls.saturating_add(1);
                    e.bytes = e.bytes.saturating_add(inline_preview.len() as u64);
                }
                _ => {}
            }
        }
        self.has_data = true;
        self.wal_derived = true;
        self.visible = vis;
        self.reasoning = reas;
        self.output = vis.saturating_add(reas);
        let mut rows: Vec<TuiPerfTool> = map.into_values().collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.bytes));
        self.tools = rows;
    }
}

pub(crate) fn render_perf_lines(
    report: &TuiPerfReport,
    t: &TuiTheme,
    width: u16,
    mut lines: Vec<Line<'static>>,
) -> Vec<Line<'static>> {
    let bg = t.bg_panel;
    let max_w = usize::from(width).saturating_sub(2);
    if !report.has_data {
        lines.push(Line::from(Span::styled("  no perf telemetry", t.muted(bg))));
        return lines;
    }
    if report.wal_derived {
        lines.push(Line::from(Span::styled(" WAL-derived", t.muted(bg))));
    } else {
        lines.push(Line::from(vec![
            Span::styled(" kv    ", t.muted(bg)),
            Span::styled(
                format!(
                    "{}% ({}/{})",
                    report.kv_hit_pct, report.cached_read, report.input
                ),
                t.fg(t.fg_primary, bg),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(" cost  ", t.muted(bg)),
            Span::styled(
                format!("${:.4}", report.cost_uusd as f64 / 1_000_000.0),
                t.fg(t.fg_primary, bg),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(" orig  ", t.muted(bg)),
            Span::styled(
                format!("{} {}", report.provider, report.requested_tier),
                t.fg(t.fg_primary, bg),
            ),
        ]));
        if !report.model.is_empty() {
            lines.push(Line::from(Span::styled(
                format!(
                    "  {}",
                    crate::workbench_panes::clip(&report.model, max_w.saturating_sub(2))
                ),
                t.muted(bg),
            )));
        }
    }
    lines.push(Line::from(vec![
        Span::styled(" out   ", t.muted(bg)),
        Span::styled(
            format!(
                "{} ({}r/{}v)",
                report.output, report.reasoning, report.visible
            ),
            t.fg(t.fg_primary, bg),
        ),
    ]));
    for tool in report.tools.iter().take(6) {
        let nm = crate::workbench_panes::clip(&tool.name, max_w.saturating_sub(11));
        lines.push(Line::from(vec![
            Span::styled(format!(" {nm} "), t.fg(t.fg_primary, bg)),
            Span::styled(
                format!("{}c {:.1}K", tool.calls, tool.bytes as f64 / 1024.0),
                t.muted(bg),
            ),
        ]));
    }
    lines
}

pub(crate) fn render_trace_models_lines(
    report: &TuiPerfReport,
    show_models: bool,
    t: &TuiTheme,
    width: u16,
    lines: &mut Vec<Line<'static>>,
) {
    let bg = t.bg_panel;
    let max_w = usize::from(width).saturating_sub(3);
    let state = if show_models { "on" } else { "off" };
    lines.push(Line::from(Span::styled(
        format!(" models [m] {state}"),
        t.bold(t.fg_muted, bg),
    )));
    if !show_models || report.lanes.is_empty() {
        return;
    }
    for ln in &report.lanes {
        let tier = if !ln.requested_tier.is_empty() && ln.requested_tier != ln.effective_tier {
            format!("{}->{}", ln.requested_tier, ln.effective_tier)
        } else {
            ln.effective_tier.clone()
        };
        let hdr = crate::workbench_panes::clip(&format!("{} {}", ln.model, tier), max_w);
        lines.push(Line::from(Span::styled(
            format!("  {hdr}"),
            t.fg(t.fg_primary, bg),
        )));
        let econ = format!(
            "  {}in {}% ${:.4}",
            ln.input,
            ln.kv_hit_pct,
            ln.cost_uusd as f64 / 1_000_000.0
        );
        lines.push(Line::from(Span::styled(
            crate::workbench_panes::clip(&econ, max_w),
            t.muted(bg),
        )));
    }
}
