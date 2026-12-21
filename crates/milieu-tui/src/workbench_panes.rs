//! First-party Helix/Ghostty/Linear-craft hairline panes for `ui_render.rs`.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use crate::markdown::render_markdown;
use crate::theme::TuiTheme;
use crate::ui_state::{FocusPane, InspectorTab, MilieuApp, TimelineEntry};

pub(crate) fn render_sessions_rail(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let bg = t.bg_panel;
    let focused = app.focus_pane == FocusPane::Sessions;
    let mut lines = Vec::with_capacity(usize::from(area.height));
    lines.push(Line::from(vec![
        Span::styled(
            if focused { " ▎" } else { "  " },
            t.fg(t.accent_primary, bg),
        ),
        Span::styled(
            "Sessions",
            if focused {
                t.bold(t.fg_primary, bg)
            } else {
                t.muted(bg)
            },
        ),
    ]));
    for item in &app.runs_view.work_items {
        let row_bg = if item.active { t.bg_elevated } else { bg };
        let rail = if item.active { "▎" } else { " " };
        let (glyph, gcol) = match item.turn_status.as_str() {
            "parked" => ("◐", t.state_warn),
            "live" | "active" => ("●", t.state_ok),
            _ => ("·", t.fg_muted),
        };
        let max_name = usize::from(area.width).saturating_sub(5);
        let name = clip(&item.name, max_name);
        lines.push(Line::from(vec![
            Span::styled(rail, t.fg(t.accent_primary, row_bg)),
            Span::styled(
                format!(" {name} "),
                if item.active {
                    t.fg(t.fg_primary, row_bg)
                } else {
                    t.muted(row_bg)
                },
            ),
            Span::styled(glyph, t.fg(gcol, row_bg)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines).style(t.panel()), area);
}

pub(crate) fn render_inspector_pane(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let bg = t.bg_panel;
    let mut tabs = vec![Span::styled(" ", t.panel())];
    for (tab, label) in [
        (InspectorTab::Trace, "Trace"),
        (InspectorTab::Evidence, "Evid"),
        (InspectorTab::Runs, "Runs"),
    ] {
        let active = app.inspector_tab == tab;
        tabs.push(Span::styled(
            format!("{label} "),
            if active {
                t.bold(t.fg_primary, bg)
            } else {
                t.muted(bg)
            },
        ));
    }
    let mut lines = vec![Line::from(tabs)];
    match app.inspector_tab {
        InspectorTab::Trace => {
            let tools: Vec<_> = app
                .timeline
                .iter()
                .rev()
                .filter_map(|e| match e {
                    TimelineEntry::ToolCall {
                        tool_name,
                        duration_ms,
                        running,
                        ..
                    } => Some((tool_name, duration_ms, *running)),
                    _ => None,
                })
                .take(8)
                .collect();
            for (name, ms, running) in tools {
                let dur = ms.map_or_else(
                    || String::from(if running { "…" } else { "—" }),
                    |m| format!("{m}ms"),
                );
                let name_s = clip(name, usize::from(area.width).saturating_sub(10));
                lines.push(Line::from(vec![
                    Span::styled(
                        if running { " ◐ " } else { " ✓ " },
                        t.fg(if running { t.state_warn } else { t.state_ok }, bg),
                    ),
                    Span::styled(format!("{name_s} "), t.fg(t.fg_primary, bg)),
                    Span::styled(dur, t.muted(bg)),
                ]));
            }
            lines.push(Line::from(vec![
                Span::styled(" kv    ", t.muted(bg)),
                Span::styled(app.ui_state.kv_label.clone(), t.fg(t.fg_primary, bg)),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" cost  ", t.muted(bg)),
                Span::styled(app.ui_state.cost_label.clone(), t.fg(t.fg_primary, bg)),
            ]));
        }
        InspectorTab::Evidence => {
            lines.push(Line::from(vec![
                Span::styled(" ✓ ", t.fg(t.state_ok, bg)),
                Span::styled("10/10 tokens", t.fg(t.fg_primary, bg)),
            ]));
            lines.push(Line::from(vec![
                Span::styled("   mode  ", t.muted(bg)),
                Span::styled(t.mode.label(), t.fg(t.fg_primary, bg)),
            ]));
            lines.push(Line::from(vec![
                Span::styled("   lat   ", t.muted(bg)),
                Span::styled(app.ui_state.latency_label.clone(), t.fg(t.fg_primary, bg)),
            ]));
        }
        InspectorTab::Runs => {
            for item in &app.runs_view.work_items {
                lines.push(Line::from(vec![
                    Span::styled(" · ", t.muted(bg)),
                    Span::styled(clip(&item.name, 16), t.fg(t.fg_primary, bg)),
                    Span::styled(format!(" {}", item.turn_status), t.muted(bg)),
                ]));
            }
        }
    }
    frame.render_widget(Paragraph::new(lines).style(t.panel()), area);
}

pub(crate) fn render_stream_pane(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let width = area.width.saturating_sub(2).max(1);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let total_arch = app.ui_state.archived_blocks.len();
    for (idx, block) in app.ui_state.archived_blocks.iter().enumerate() {
        let marker = if block.expanded { "▾" } else { "▸" };
        let focus = total_arch > 1 && app.archived_focus == Some(idx);
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {marker} Archived #{}: ", block.id),
                if focus {
                    t.bold(t.accent_primary, t.bg_canvas)
                } else {
                    t.muted(t.bg_canvas)
                },
            ),
            Span::styled(block.summary.clone(), t.muted(t.bg_canvas)),
        ]));
        if block.expanded {
            for dl in block.details.lines() {
                lines.push(Line::from(Span::styled(
                    format!("   {dl}"),
                    t.fg(t.fg_primary, t.bg_canvas),
                )));
            }
        }
    }
    for entry in &app.timeline {
        render_entry(entry, width, t, &mut lines);
    }
    let total = lines.len();
    let visible = usize::from(area.height);
    let offset = total
        .saturating_sub(visible)
        .saturating_sub(app.scroll_from_bottom);
    let slice: Vec<Line<'static>> = lines.into_iter().skip(offset).take(visible).collect();
    frame.render_widget(
        Paragraph::new(slice)
            .style(t.canvas())
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn render_entry(entry: &TimelineEntry, width: u16, t: &TuiTheme, out: &mut Vec<Line<'static>>) {
    let bg = t.bg_canvas;
    match entry {
        TimelineEntry::User { text, steer } => {
            let prefix = if *steer { " ↪ " } else { " ▎ " };
            for l in text.lines() {
                out.push(Line::from(vec![
                    Span::styled(prefix, t.fg(t.accent_primary, bg)),
                    Span::styled(l.to_owned(), t.fg(t.fg_primary, bg)),
                ]));
            }
        }
        TimelineEntry::Reasoning {
            text, provisional, ..
        } => {
            let mut style = t.italic(t.fg_muted, bg);
            if *provisional {
                style = style.add_modifier(Modifier::DIM);
            }
            for l in text.lines() {
                out.push(Line::from(Span::styled(format!("   {l}"), style)));
            }
        }
        TimelineEntry::Assistant {
            text, provisional, ..
        } => {
            let mut rendered = render_markdown(text.trim_start_matches('\n'), width, t);
            if rendered.is_empty() {
                rendered.push(Line::from(""));
            }
            if *provisional {
                for line in &mut rendered {
                    for span in &mut line.spans {
                        span.style = span.style.add_modifier(Modifier::DIM);
                    }
                }
            }
            out.extend(rendered);
        }
        TimelineEntry::ToolCall {
            tool_name,
            args_preview,
            running,
            duration_ms,
            truncated,
            ..
        } => {
            let (glyph, gcol) = if *running {
                ("◐", t.state_warn)
            } else {
                ("✓", t.state_ok)
            };
            let dur = duration_ms.map_or_else(String::new, |ms| format!("  {ms} ms"));
            let target = clip(
                args_preview,
                usize::from(width).saturating_sub(tool_name.len() + 14),
            );
            out.push(Line::from(vec![
                Span::styled(format!(" {glyph} "), t.fg(gcol, bg)),
                Span::styled(tool_name.clone(), t.fg(t.fg_primary, bg)),
                Span::styled(format!(" {target}{dur}"), t.muted(bg)),
            ]));
            if let Some((spilled_ref, omitted_bytes)) = truncated {
                out.push(Line::from(Span::styled(
                    format!("   truncated: {omitted_bytes}B omitted ({spilled_ref})"),
                    t.fg(t.state_warn, bg),
                )));
            }
        }
        TimelineEntry::Status { text } => {
            out.push(Line::from(Span::styled(format!("   {text}"), t.muted(bg))));
        }
        TimelineEntry::SoftInterrupt {
            source,
            client_id,
            note,
        } => {
            let mut spans = vec![
                Span::styled(" ◐ ", t.bold(t.state_warn, bg)),
                Span::styled(
                    format!("soft_interrupt {source} "),
                    t.fg(t.accent_primary, bg),
                ),
            ];
            if let Some(cid) = client_id {
                spans.push(Span::styled(format!("{cid} "), t.bold(t.fg_primary, bg)));
            }
            spans.push(Span::styled(note.clone(), t.fg(t.fg_primary, bg)));
            out.push(Line::from(spans));
        }
    }
}

pub(crate) fn render_palette_overlay(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let h = 6u16.min(area.height);
    let rect = Rect::new(area.x, area.y, area.width, h);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(" ▎ ", t.fg(t.accent_primary, t.bg_elevated)),
            Span::styled(format!("Command › {}", app.palette_query), t.elevated()),
        ]),
        Line::from(Span::styled(
            "   theme   toggle obsidian / paper",
            t.muted(t.bg_elevated),
        )),
        Line::from(Span::styled(
            "   runs    open read-only runs & sessions",
            t.muted(t.bg_elevated),
        )),
        Line::from(Span::styled(
            "   steer   switch composer lane to steer",
            t.muted(t.bg_elevated),
        )),
        Line::from(Span::styled(
            "   esc     close palette",
            t.muted(t.bg_elevated),
        )),
    ];
    frame.render_widget(Paragraph::new(lines).style(t.elevated()), rect);
}

fn clip(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
