//! Compact, border-light `graph-ir` visual renderer for Ratatui (`80x24` & `120x40`).
//!
//! Styled strictly through [`TuiTheme`] using accent rails instead of boxed frames.

use graph_ir::{NodeStatus, VisualDocument, VisualSpec};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::theme::TuiTheme;

/// Renders a validated [`VisualDocument`] into wrapped, width-bounded Ratatui lines.
#[must_use]
pub fn render_visual_lines(
    doc: &VisualDocument,
    width: u16,
    theme: &TuiTheme,
) -> Vec<Line<'static>> {
    let max_w = usize::from(width.max(16));
    let bg = theme.bg_panel;
    let mut lines = Vec::new();
    let kind = doc.spec.kind_str();
    let hdr_budget = max_w.saturating_sub(kind.len() + 6);
    lines.push(Line::from(vec![
        Span::styled("▎ ", theme.fg(theme.accent_primary, bg)),
        Span::styled(
            clip_cols(&doc.title, hdr_budget),
            theme.bold(theme.fg_primary, bg),
        ),
        Span::styled(format!(" [{kind}] "), theme.muted(bg)),
    ]));

    match &doc.spec {
        VisualSpec::Pipeline { steps, .. } => {
            for (idx, step) in steps.iter().enumerate() {
                let prefix = if idx == 0 { "  " } else { "→ " };
                let (glyph, col) = status_glyph(step.status, theme);
                let mut text = step.label.clone();
                if let Some(sub) = &step.subtitle {
                    text.push_str(" · ");
                    text.push_str(sub);
                }
                let body = clip_cols(&text, max_w.saturating_sub(6));
                lines.push(Line::from(vec![
                    Span::styled(prefix, theme.muted(bg)),
                    Span::styled(format!("{glyph} "), theme.fg(col, bg)),
                    Span::styled(body, theme.fg(theme.fg_primary, bg)),
                ]));
            }
        }
        VisualSpec::Layers { bands } => {
            for band in bands {
                let (_, bcol) = status_glyph(band.status, theme);
                let label = clip_cols(&band.label, max_w.saturating_sub(4));
                lines.push(Line::from(vec![
                    Span::styled("  ", theme.panel()),
                    Span::styled(label, theme.bold(bcol, bg)),
                ]));
                for item in &band.items {
                    let (glyph, icol) = status_glyph(item.status, theme);
                    let mut text = item.label.clone();
                    if let Some(sub) = &item.subtitle {
                        text.push_str(" · ");
                        text.push_str(sub);
                    }
                    let body = clip_cols(&text, max_w.saturating_sub(6));
                    lines.push(Line::from(vec![
                        Span::styled("    ", theme.panel()),
                        Span::styled(format!("{glyph} "), theme.fg(icol, bg)),
                        Span::styled(body, theme.fg(theme.fg_primary, bg)),
                    ]));
                }
            }
        }
        VisualSpec::Matrix { rows, cols, cells } => {
            let col_count = cols.len() + 1;
            let col_w = (max_w.saturating_sub(4) / col_count.max(1)).max(4);
            let mut hdr = String::from("  ");
            hdr.push_str(&pad_cols("", col_w));
            for c in cols {
                hdr.push_str(&pad_cols(c, col_w));
            }
            lines.push(Line::from(Span::styled(
                clip_cols(&hdr, max_w),
                theme.bold(theme.fg_muted, bg),
            )));
            for (ri, rname) in rows.iter().enumerate() {
                let mut row_s = String::from("  ");
                row_s.push_str(&pad_cols(rname, col_w));
                for ci in 0..cols.len() {
                    let val = cells
                        .iter()
                        .find(|c| c.row == ri && c.col == ci)
                        .map_or("—", |c| c.text.as_str());
                    row_s.push_str(&pad_cols(val, col_w));
                }
                lines.push(Line::from(Span::styled(
                    clip_cols(&row_s, max_w),
                    theme.fg(theme.fg_primary, bg),
                )));
            }
        }
        VisualSpec::Sequence { actors, events } => {
            for (idx, ev) in events.iter().enumerate() {
                let from_lbl = actors
                    .iter()
                    .find(|a| a.id == ev.from)
                    .map_or(ev.from.as_str(), |a| a.label.as_str());
                let to_lbl = actors
                    .iter()
                    .find(|a| a.id == ev.to)
                    .map_or(ev.to.as_str(), |a| a.label.as_str());
                let (_, col) = status_glyph(ev.status, theme);
                let txt = format!("{:02} {from_lbl} → {to_lbl}: {}", idx + 1, ev.label);
                lines.push(Line::from(vec![
                    Span::styled("  ", theme.panel()),
                    Span::styled(clip_cols(&txt, max_w.saturating_sub(2)), theme.fg(col, bg)),
                ]));
            }
        }
        VisualSpec::Graph {
            nodes,
            edges,
            groups,
            ..
        } => {
            if !groups.is_empty() {
                let gtxt: Vec<&str> = groups.iter().map(|g| g.label.as_str()).collect();
                lines.push(Line::from(Span::styled(
                    clip_cols(&format!("  groups: {}", gtxt.join(" | ")), max_w),
                    theme.muted(bg),
                )));
            }
            for node in nodes {
                let (glyph, col) = status_glyph(node.status, theme);
                let mut text = node.label.clone();
                if let Some(sub) = &node.subtitle {
                    text.push_str(" · ");
                    text.push_str(sub);
                }
                lines.push(Line::from(vec![
                    Span::styled("  ", theme.panel()),
                    Span::styled(format!("{glyph} "), theme.fg(col, bg)),
                    Span::styled(
                        clip_cols(&text, max_w.saturating_sub(5)),
                        theme.fg(theme.fg_primary, bg),
                    ),
                ]));
            }
            for edge in edges {
                let from_lbl = nodes
                    .iter()
                    .find(|n| n.id == edge.from)
                    .map_or(edge.from.as_str(), |n| n.label.as_str());
                let to_lbl = nodes
                    .iter()
                    .find(|n| n.id == edge.to)
                    .map_or(edge.to.as_str(), |n| n.label.as_str());
                let arrow = if edge.dashed { "⇢" } else { "→" };
                let lbl = edge
                    .label
                    .as_deref()
                    .map_or_else(String::new, |l| format!(" ({l})"));
                let txt = format!("    {from_lbl} {arrow} {to_lbl}{lbl}");
                lines.push(Line::from(Span::styled(
                    clip_cols(&txt, max_w),
                    theme.muted(bg),
                )));
            }
        }
    }

    if let Some(cap) = &doc.caption {
        lines.push(Line::from(Span::styled(
            clip_cols(&format!("  {cap}"), max_w),
            Style::default().fg(theme.fg_muted).bg(bg),
        )));
    }
    lines
}

fn status_glyph(status: NodeStatus, theme: &TuiTheme) -> (&'static str, ratatui::style::Color) {
    match status {
        NodeStatus::Ok => ("✓", theme.state_ok),
        NodeStatus::Active => ("●", theme.accent_primary),
        NodeStatus::Warn => ("◐", theme.state_warn),
        NodeStatus::Err => ("✕", theme.state_err),
        NodeStatus::Planned => ("○", theme.fg_muted),
        NodeStatus::Neutral => ("·", theme.fg_muted),
    }
}

fn clip_cols(s: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(s) <= max_cols {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut used = 0usize;
    let limit = max_cols.saturating_sub(1);
    for ch in s.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn pad_cols(s: &str, target: usize) -> String {
    let inner = target.saturating_sub(1);
    let mut out = clip_cols(s, inner);
    let pad = target.saturating_sub(UnicodeWidthStr::width(out.as_str()));
    for _ in 0..pad {
        out.push(' ');
    }
    out
}
