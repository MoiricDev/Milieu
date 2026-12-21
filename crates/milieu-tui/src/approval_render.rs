//! Ratatui rendering for [`ApprovalOverlayState`] with scrollable diff pane.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use crate::approval::ApprovalOverlayState;
use crate::upstream::theme::Theme;

/// Renders the confirmation approval overlay centered over the active terminal frame.
pub fn render_approval_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    overlay: &ApprovalOverlayState,
    theme: &Theme,
) {
    let box_area = centered_rect(area, 92, 86);
    frame.render_widget(Clear, box_area);

    let border_style = if overlay.digest_verified {
        theme.fg(theme.warning)
    } else {
        theme.fg(theme.error)
    };
    let block = Block::default()
        .title(" Approval Required ")
        .borders(Borders::ALL)
        .border_style(border_style);
    let inner = block.inner(box_area);
    frame.render_widget(block, box_area);

    let p = &overlay.prompt;
    let mut meta_lines = vec![Line::from(vec![
        Span::styled("Tool: ", theme.bold_fg(theme.accent)),
        Span::styled(p.tool_name.clone(), theme.fg(theme.text)),
        Span::styled("  Rule: ", theme.bold_fg(theme.accent)),
        Span::styled(p.rule_id.clone(), theme.fg(theme.text)),
        Span::styled(format!("  Seq: {}", p.seq), theme.fg(theme.muted)),
    ])];
    if let Some(exp) = p.expires_ms {
        meta_lines.push(Line::from(vec![
            Span::styled("Expires (ms): ", theme.bold_fg(theme.muted)),
            Span::styled(exp.to_string(), theme.fg(theme.warning)),
        ]));
    }
    if let Some(path) = &p.target_path {
        meta_lines.push(Line::from(vec![
            Span::styled("Target: ", theme.bold_fg(theme.accent)),
            Span::styled(path.clone(), theme.fg(theme.text)),
        ]));
    }
    if let Some(cmd) = &p.command_preview {
        meta_lines.push(Line::from(vec![
            Span::styled("Command: ", theme.bold_fg(theme.accent)),
            Span::styled(cmd.clone(), theme.fg(theme.markdown_code_fg)),
        ]));
    }
    meta_lines.push(Line::from(vec![
        Span::styled("Prompt: ", theme.bold_fg(theme.text)),
        Span::styled(p.confirm_prompt.clone(), theme.fg(theme.text)),
    ]));
    if let Some(warn) = &overlay.mismatch_warning {
        meta_lines.push(Line::from(Span::styled(
            warn.clone(),
            Style::default()
                .fg(theme.error.to_ratatui())
                .add_modifier(Modifier::BOLD),
        )));
    } else {
        meta_lines.push(Line::from(vec![
            Span::styled("Digest: ", theme.bold_fg(theme.success)),
            Span::styled(
                format!("SHA-256 verified ({})", p.digest_hex),
                theme.fg(theme.success),
            ),
        ]));
    }

    let meta_height = (meta_lines.len() as u16).min(inner.height.saturating_sub(2));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(meta_height),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(meta_lines).wrap(Wrap { trim: false }),
        chunks[0],
    );

    if let Some(diff) = &p.unified_diff {
        render_diff_pane(frame, chunks[1], diff, overlay.diff_scroll, theme);
    }

    let mut action_spans = Vec::new();
    if overlay.digest_verified {
        action_spans.push(Span::styled(
            "[y] Approve once  ",
            theme.bold_fg(theme.success),
        ));
        if let Some(scope) = overlay.valid_session_scope {
            action_spans.push(Span::styled(
                format!("[a] Approve ({})  ", scope.as_str()),
                theme.bold_fg(theme.accent),
            ));
        }
    }
    action_spans.push(Span::styled("[n]/Esc Deny", theme.bold_fg(theme.error)));
    if p.unified_diff.is_some() {
        action_spans.push(Span::styled(
            "  [↑/↓/j/k/PgUp/PgDn] Scroll diff",
            theme.fg(theme.muted),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(action_spans)), chunks[2]);
}

fn render_diff_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    diff: &str,
    diff_scroll: usize,
    theme: &Theme,
) {
    let raw_lines: Vec<&str> = diff.lines().collect();
    let total = raw_lines.len();
    let max_offset = total.saturating_sub(1);
    let offset = diff_scroll.min(max_offset);
    let header = if total > area.height.saturating_sub(1) as usize || offset > 0 {
        format!(
            "--- Diff (line {}/{}) ---",
            offset.saturating_add(1).min(total.max(1)),
            total
        )
    } else {
        String::from("--- Diff ---")
    };

    let mut lines = vec![Line::from(Span::styled(header, theme.fg(theme.muted)))];
    let body_cap = area.height.saturating_sub(1) as usize;
    for diff_line in raw_lines.into_iter().skip(offset).take(body_cap) {
        let style = if diff_line.starts_with('+') && !diff_line.starts_with("+++") {
            theme.fg(theme.success)
        } else if diff_line.starts_with('-') && !diff_line.starts_with("---") {
            theme.fg(theme.error)
        } else if diff_line.starts_with("@@") {
            theme.fg(theme.accent)
        } else {
            theme.fg(theme.text)
        };
        lines.push(Line::from(Span::styled(diff_line.to_string(), style)));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn centered_rect(area: Rect, width_pct: u16, height_pct: u16) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - height_pct) / 2),
            Constraint::Percentage(height_pct),
            Constraint::Percentage((100 - height_pct) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - width_pct) / 2),
            Constraint::Percentage(width_pct),
            Constraint::Percentage((100 - width_pct) / 2),
        ])
        .split(vert[1])[1]
}
