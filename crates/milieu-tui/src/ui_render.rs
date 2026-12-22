//! First-party `DESIGN.md` Ratatui renderer (`80×24` single-col & `120×40` 3-pane split).

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::approval_render::render_approval_overlay;
use crate::runs::render_runs_overlay;
use crate::stream_pane::render_stream_pane;
use crate::ui_state::{ActiveView, MilieuApp};
use crate::workbench_panes::{render_inspector_pane, render_palette_overlay, render_sessions_rail};

/// Renders [`MilieuApp`] onto `frame` obeying `< 15%` border-cell overhead (`DESIGN.md`).
pub fn draw_app(app: &MilieuApp, frame: &mut Frame<'_>) {
    let area = frame.area();
    if area.width < 12 || area.height < 6 {
        return;
    }
    let t = &app.theme;
    let wide = area.width >= 100;
    let multiline = app.composer.contains('\n');
    let composer_h: u16 = if wide {
        if multiline { 3 } else { 2 }
    } else if multiline {
        2
    } else {
        1
    };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(composer_h),
            Constraint::Length(1),
        ])
        .split(area);

    render_top_bar(frame, app, rows[0], wide);

    if wide {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(22),
                Constraint::Length(1),
                Constraint::Min(40),
                Constraint::Length(1),
                Constraint::Length(33),
            ])
            .split(rows[1]);
        render_sessions_rail(frame, app, cols[0]);
        render_v_hairline(frame, t.bg_panel, t.border_hairline, cols[1]);
        render_stream_pane(frame, app, cols[2]);
        render_v_hairline(frame, t.bg_panel, t.border_hairline, cols[3]);
        render_inspector_pane(frame, app, cols[4]);
        render_composer_divider(frame, app, rows[2], Some((cols[1].x, cols[3].x)));
    } else if app.show_sessions_drawer {
        render_sessions_rail(frame, app, rows[1]);
        render_composer_divider(frame, app, rows[2], None);
    } else if app.show_inspector_drawer {
        render_inspector_pane(frame, app, rows[1]);
        render_composer_divider(frame, app, rows[2], None);
    } else {
        render_stream_pane(frame, app, rows[1]);
        render_composer_divider(frame, app, rows[2], None);
    }

    render_composer(frame, app, rows[3]);
    render_keybar(frame, app, rows[4], wide);

    if app.show_palette {
        render_palette_overlay(frame, app, rows[1]);
    }
    match app.ui_state.active_view {
        ActiveView::Approval => {
            if let Some(overlay) = &app.approval_overlay {
                render_approval_overlay(frame, area, overlay, t);
            }
        }
        ActiveView::Runs => render_runs_overlay(frame, area, &app.runs_view, t),
        ActiveView::Chat => {}
    }
}

fn render_top_bar(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect, wide: bool) {
    let t = &app.theme;
    let state_color = if app.ui_state.is_provisional {
        t.state_warn
    } else {
        t.state_ok
    };
    let status = if app.ui_state.is_provisional {
        "provisional"
    } else {
        "idle"
    };
    let left = vec![
        Span::styled(" ● ", t.fg(state_color, t.bg_panel)),
        Span::styled("milieu", t.bold(t.fg_primary, t.bg_panel)),
        Span::styled(
            if wide {
                format!(
                    " · {status} · {} · {} · {}",
                    app.ui_state.profile_label,
                    t.mode.label(),
                    app.ui_state.cost_label
                )
            } else {
                format!(
                    " · {status} · {} · {}",
                    app.ui_state.profile_label, app.ui_state.cost_label
                )
            },
            t.muted(t.bg_panel),
        ),
    ];
    let right = if wide {
        format!(
            "{} · KV {} · {} ",
            app.ui_state.tokens_label, app.ui_state.kv_label, app.ui_state.latency_label
        )
    } else {
        format!("{} ", app.ui_state.tokens_label)
    };
    let mut spans = left;
    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    let pad = usize::from(area.width).saturating_sub(used + right.chars().count());
    spans.push(Span::styled(" ".repeat(pad), t.panel()));
    spans.push(Span::styled(right, t.muted(t.bg_panel)));
    frame.render_widget(Paragraph::new(Line::from(spans)).style(t.panel()), area);
}

fn render_v_hairline(
    frame: &mut Frame<'_>,
    bg: ratatui::style::Color,
    fg: ratatui::style::Color,
    area: Rect,
) {
    let lines: Vec<Line<'static>> = (0..area.height)
        .map(|_| {
            Line::from(Span::styled(
                "│",
                ratatui::style::Style::default().bg(bg).fg(fg),
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_composer_divider(
    frame: &mut Frame<'_>,
    app: &MilieuApp,
    area: Rect,
    junctions: Option<(u16, u16)>,
) {
    let t = &app.theme;
    let w = usize::from(area.width);
    let mut chars: Vec<char> = vec!['─'; w];
    if let Some((j1, j2)) = junctions {
        if usize::from(j1) < w {
            chars[usize::from(j1)] = '┴';
        }
        if usize::from(j2) < w {
            chars[usize::from(j2)] = '┴';
        }
    }
    let mode = if app.ui_state.is_provisional || app.ui_state.active_turn_id.is_some() {
        "steer"
    } else {
        "ready"
    };
    let tag = format!(" prompt · {mode} ");
    let start = if junctions.is_some() { 24usize } else { 2usize };
    if start + tag.len() < w {
        for (i, ch) in tag.chars().enumerate() {
            chars[start + i] = ch;
        }
    }
    let line_str: String = chars.into_iter().collect();
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(line_str, t.hairline(t.bg_canvas)))),
        area,
    );
}

fn render_composer(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    if app.composer.is_empty() {
        let lines = vec![Line::from(vec![
            Span::styled(" › ", t.fg(t.accent_primary, t.bg_elevated)),
            Span::styled("█", t.fg(t.accent_primary, t.bg_elevated)),
        ])];
        frame.render_widget(Paragraph::new(lines).style(t.elevated()), area);
        return;
    }

    let cursor = app.composer_cursor.min(app.composer.len());
    let mut rendered: Vec<Line<'static>> = Vec::new();
    let mut cursor_line = 0usize;
    let mut byte_offset = 0usize;

    for (idx, seg) in app.composer.split('\n').enumerate() {
        let line_start = byte_offset;
        let line_end = line_start + seg.len();
        let prefix = if idx == 0 { " › " } else { "   " };
        let mut spans = vec![Span::styled(prefix, t.fg(t.accent_primary, t.bg_elevated))];

        if cursor >= line_start && cursor <= line_end {
            cursor_line = idx;
            let rel = cursor - line_start;
            let before = &seg[..rel];
            let after = &seg[rel..];
            if !before.is_empty() {
                spans.push(Span::styled(before.to_owned(), t.elevated()));
            }
            if let Some(ch) = after.chars().next() {
                let ch_len = ch.len_utf8();
                spans.push(Span::styled(ch.to_string(), t.accent_btn()));
                let tail = &after[ch_len..];
                if !tail.is_empty() {
                    spans.push(Span::styled(tail.to_owned(), t.elevated()));
                }
            } else {
                spans.push(Span::styled("█", t.fg(t.accent_primary, t.bg_elevated)));
            }
        } else {
            spans.push(Span::styled(seg.to_owned(), t.elevated()));
        }

        rendered.push(Line::from(spans));
        byte_offset = line_end + 1;
    }

    let cap = usize::from(area.height.max(1));
    let start = if cursor_line >= cap {
        cursor_line + 1 - cap
    } else {
        0
    };
    let visible: Vec<Line<'static>> = rendered.into_iter().skip(start).take(cap).collect();
    frame.render_widget(Paragraph::new(visible).style(t.elevated()), area);
}

fn render_keybar(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect, wide: bool) {
    let t = &app.theme;
    let in_flight = app.ui_state.is_provisional || app.ui_state.active_turn_id.is_some();
    let line = if let Some(notice) = &app.ui_state.status_notice {
        Line::from(Span::styled(
            format!(" {notice}"),
            t.bold(t.state_warn, t.bg_panel),
        ))
    } else if in_flight {
        Line::from(vec![
            Span::styled(" ⏎", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" steer  ", t.muted(t.bg_panel)),
            Span::styled("^X", t.fg(t.state_warn, t.bg_panel)),
            Span::styled(" abort  ", t.muted(t.bg_panel)),
            Span::styled("^D", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" detach  ", t.muted(t.bg_panel)),
            Span::styled("^O", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" tool  ", t.muted(t.bg_panel)),
            Span::styled("^K", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" cmd", t.muted(t.bg_panel)),
        ])
    } else if wide {
        Line::from(vec![
            Span::styled(" ⏎", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" send  ", t.muted(t.bg_panel)),
            Span::styled("⌥⏎", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" steer  ", t.muted(t.bg_panel)),
            Span::styled("⇥", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" pane  ", t.muted(t.bg_panel)),
            Span::styled("f2", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" runs  ", t.muted(t.bg_panel)),
            Span::styled("^O", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" tool  ", t.muted(t.bg_panel)),
            Span::styled("^T", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" theme  ", t.muted(t.bg_panel)),
            Span::styled("^K", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" cmd", t.muted(t.bg_panel)),
        ])
    } else {
        Line::from(vec![
            Span::styled(" ⏎", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" send ", t.muted(t.bg_panel)),
            Span::styled("i", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" insp ", t.muted(t.bg_panel)),
            Span::styled("^B", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" sess ", t.muted(t.bg_panel)),
            Span::styled("^T", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" theme ", t.muted(t.bg_panel)),
            Span::styled("^K", t.fg(t.fg_primary, t.bg_panel)),
            Span::styled(" cmd", t.muted(t.bg_panel)),
        ])
    };
    frame.render_widget(Paragraph::new(line).style(t.panel()), area);
}
