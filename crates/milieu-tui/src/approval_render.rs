//! Flat hairline Ratatui rendering for [`ApprovalOverlayState`] (zero nested boxes).

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use crate::approval::ApprovalOverlayState;
use crate::theme::TuiTheme;

/// Renders the flat hairline approval view with scrollable line-numbered diff.
pub fn render_approval_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    overlay: &ApprovalOverlayState,
    theme: &TuiTheme,
) {
    if area.height < 4 || area.width < 20 {
        return;
    }
    frame.render_widget(Clear, area);
    let bg = theme.bg_canvas;
    frame.render_widget(Paragraph::new("").style(theme.canvas()), area);

    let p = &overlay.prompt;
    let short_digest = truncate_mid(&p.digest_hex, 12);
    let mut header_color = theme.state_warn;
    let mut status_txt = "Warrant parked";
    if !overlay.digest_verified {
        header_color = theme.state_err;
        status_txt = "Digest mismatch";
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    let top = Line::from(vec![
        Span::styled(" ◐ ", theme.bold(header_color, theme.bg_panel)),
        Span::styled(status_txt, theme.bold(theme.fg_primary, theme.bg_panel)),
        Span::styled(
            format!(" · {} · seq {} · sha {short_digest}", p.tool_name, p.seq),
            theme.muted(theme.bg_panel),
        ),
    ]);
    frame.render_widget(Paragraph::new(top).style(theme.panel()), chunks[0]);

    let mut meta = vec![Line::from(vec![
        Span::styled(" ▎ ", theme.fg(theme.accent_primary, bg)),
        Span::styled(format!("rule {}", p.rule_id), theme.muted(bg)),
        Span::styled("  ", theme.canvas()),
        Span::styled(p.confirm_prompt.clone(), theme.fg(theme.fg_primary, bg)),
    ])];
    if let Some(target) = &p.target_path {
        meta.push(Line::from(vec![
            Span::styled("   target  ", theme.muted(bg)),
            Span::styled(target.clone(), theme.fg(theme.fg_primary, bg)),
        ]));
    } else if let Some(cmd) = &p.command_preview {
        meta.push(Line::from(vec![
            Span::styled("   command ", theme.muted(bg)),
            Span::styled(cmd.clone(), theme.fg(theme.accent_primary, bg)),
        ]));
    }
    if let Some(warn) = &overlay.mismatch_warning {
        meta.push(Line::from(Span::styled(
            format!("   {warn}"),
            theme.bold(theme.state_err, bg),
        )));
    } else {
        let exp = p
            .expires_ms
            .map_or_else(String::new, |ms| format!(" · expires {ms}ms"));
        meta.push(Line::from(vec![
            Span::styled("   ✓ ", theme.fg(theme.state_ok, bg)),
            Span::styled(
                format!("SHA-256 verified ({short_digest}){exp}"),
                theme.fg(theme.state_ok, bg),
            ),
        ]));
    }
    frame.render_widget(
        Paragraph::new(meta)
            .style(theme.canvas())
            .wrap(Wrap { trim: false }),
        chunks[1],
    );

    let rule = "─".repeat(usize::from(area.width));
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(rule.clone(), theme.hairline(bg)))),
        chunks[2],
    );

    if let Some(diff) = &p.unified_diff {
        render_diff_pane(frame, chunks[3], diff, overlay.diff_scroll, theme);
    } else {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "  no unified diff attached",
                theme.muted(bg),
            )))
            .style(theme.canvas()),
            chunks[3],
        );
    }

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(rule, theme.hairline(bg)))),
        chunks[4],
    );

    let mut actions = vec![Span::styled(" ", theme.panel())];
    if overlay.digest_verified {
        actions.push(Span::styled(
            "y",
            theme.bold(theme.state_ok, theme.bg_panel),
        ));
        actions.push(Span::styled(
            " approve once   ",
            theme.muted(theme.bg_panel),
        ));
        if let Some(scope) = overlay.valid_session_scope {
            actions.push(Span::styled(
                "a",
                theme.bold(theme.accent_primary, theme.bg_panel),
            ));
            actions.push(Span::styled(
                format!(" approve {}   ", scope.as_str()),
                theme.muted(theme.bg_panel),
            ));
        }
    }
    actions.push(Span::styled(
        "n/esc",
        theme.bold(theme.state_err, theme.bg_panel),
    ));
    actions.push(Span::styled(" deny   ", theme.muted(theme.bg_panel)));
    if p.unified_diff.is_some() {
        actions.push(Span::styled(
            "j/k",
            theme.fg(theme.fg_primary, theme.bg_panel),
        ));
        actions.push(Span::styled(" scroll", theme.muted(theme.bg_panel)));
    }
    frame.render_widget(
        Paragraph::new(Line::from(actions)).style(theme.panel()),
        chunks[5],
    );
}

fn render_diff_pane(
    frame: &mut Frame<'_>,
    area: Rect,
    diff: &str,
    diff_scroll: usize,
    theme: &TuiTheme,
) {
    let raw_lines: Vec<&str> = diff.lines().collect();
    let total = raw_lines.len();
    let offset = diff_scroll.min(total.saturating_sub(1));
    let cap = usize::from(area.height);
    let mut lines = Vec::with_capacity(cap);
    for (i, line) in raw_lines.into_iter().skip(offset).take(cap).enumerate() {
        let ln = offset + i + 1;
        let style = if line.starts_with('+') && !line.starts_with("+++") {
            theme.fg(theme.state_ok, theme.bg_canvas)
        } else if line.starts_with('-') && !line.starts_with("---") {
            theme.fg(theme.state_err, theme.bg_canvas)
        } else if line.starts_with("@@") {
            theme.fg(theme.accent_primary, theme.bg_canvas)
        } else {
            theme.muted(theme.bg_canvas)
        };
        lines.push(Line::from(vec![
            Span::styled(format!(" {ln:>3} "), theme.muted(theme.bg_canvas)),
            Span::styled(line.to_string(), style),
        ]));
    }
    frame.render_widget(Paragraph::new(lines).style(theme.canvas()), area);
}

pub(crate) fn truncate_mid(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 6 {
        return s.to_owned();
    }
    let head = (max_chars - 1) / 2;
    let tail = max_chars - 1 - head;
    let mut out = String::new();
    for ch in &chars[..head] {
        out.push(*ch);
    }
    out.push('…');
    for ch in &chars[chars.len() - tail..] {
        out.push(*ch);
    }
    out
}
