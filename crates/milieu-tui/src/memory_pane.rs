//! TUI `Mem` (`InspectorTab::Memory`) latent-memory & loop-shift diagnostics renderer.

use milieu_core::{
    LatentMemorySnapshot, ProjectionStepOutcome, format_bps_pct, format_bytes_compact,
    format_q16_factor, format_q16_metric,
};
use ratatui::text::{Line, Span};

use crate::theme::TuiTheme;
use crate::ui_state::MilieuApp;
use crate::workbench_panes::clip;

impl MilieuApp {
    /// Applies a raw JSON event line directly through `milieu-core` (including `"latent_memory"`
    /// envelopes projected from `hexcore_protocol::json::Json`), returning `true` when state changed.
    pub fn apply_raw_event_line(&mut self, line: &str) -> Result<bool, String> {
        let outcome = self
            .projection
            .apply_raw_event_line(line)
            .map_err(|err| err.detail)?;
        Ok(!matches!(
            outcome,
            ProjectionStepOutcome::IgnoredDuplicate { .. }
        ))
    }
}

pub(crate) fn render_memory_lines(
    mem: Option<&LatentMemorySnapshot>,
    t: &TuiTheme,
    area_width: u16,
    mut lines: Vec<Line<'static>>,
) -> Vec<Line<'static>> {
    let bg = t.bg_panel;
    let max_val = usize::from(area_width).saturating_sub(9);
    let Some(mem) = mem else {
        lines.push(Line::from(Span::styled(
            "  no latent memory telemetry",
            t.muted(bg),
        )));
        return lines;
    };

    let gdn = format_bytes_compact(mem.gdn_state_bytes);
    let hola = format!("{} slots", mem.hola_active_slots);
    let hlpt = format_bytes_compact(mem.hlpt_shared_kv_bytes);
    let dedup = format!("{} tok", mem.loop_dedup_pruned_tokens);
    let engram = format_bps_pct(mem.engram_hit_bps);
    let kl_shift = mem
        .loop_kl_shift_q16
        .map_or_else(|| String::from("—"), format_q16_metric);
    let council_jsd = mem
        .council_jsd_q16
        .map_or_else(|| String::from("—"), format_q16_metric);
    let wealth = format_q16_factor(mem.conformal_wealth_q16);
    let (alarm_lbl, alarm_style) = if mem.ville_alarm {
        ("ALARM", t.bold(t.state_err, bg))
    } else {
        ("ok", t.fg(t.state_ok, bg))
    };

    for (label, val) in [
        (" gdn    ", gdn),
        (" hola   ", hola),
        (" hlpt   ", hlpt),
        (" dedup  ", dedup),
        (" engram ", engram),
        (" kl_shf ", kl_shift),
        (" c_jsd  ", council_jsd),
        (" wealth ", wealth),
    ] {
        lines.push(Line::from(vec![
            Span::styled(label, t.muted(bg)),
            Span::styled(clip(&val, max_val), t.fg(t.fg_primary, bg)),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled(" ville  ", t.muted(bg)),
        Span::styled(alarm_lbl, alarm_style),
    ]));
    lines
}
