//! Ratatui frame rendering for [`MilieuApp`] across Chat, Approval, and Runs views.

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use crate::approval_render::render_approval_overlay;
use crate::runs::render_runs_overlay;
use crate::ui_state::{ActiveView, MilieuApp, TimelineEntry};
use crate::upstream::markdown;
use crate::upstream::message::fill_bg;
use crate::upstream::theme::Theme;

/// Renders the current [`MilieuApp`] state onto a ratatui [`Frame`].
pub fn draw_app(app: &MilieuApp, frame: &mut Frame<'_>) {
    let area = frame.area();
    let has_notice = app.ui_state.status_notice.is_some();
    let constraints = if has_notice {
        vec![
            Constraint::Min(4),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(1),
        ]
    } else {
        vec![
            Constraint::Min(4),
            Constraint::Length(3),
            Constraint::Length(1),
        ]
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    render_timeline(app, frame, chunks[0]);
    let (composer_idx, status_idx) = if has_notice {
        if let Some(notice) = &app.ui_state.status_notice {
            let line = Line::from(Span::styled(
                format!(" {notice}"),
                app.theme.bold_fg(app.theme.warning),
            ));
            frame.render_widget(Paragraph::new(line), chunks[1]);
        }
        (2, 3)
    } else {
        (1, 2)
    };

    let composer_block = Block::default()
        .title(" Prompt ")
        .borders(Borders::ALL)
        .border_style(app.theme.input_border_style());
    frame.render_widget(
        Paragraph::new(app.composer.as_str())
            .block(composer_block)
            .wrap(Wrap { trim: false }),
        chunks[composer_idx],
    );

    let turn_badge = if app.ui_state.is_provisional {
        "provisional"
    } else {
        "idle"
    };
    let footer = Line::from(vec![
        Span::styled(" cost: ", app.theme.fg(app.theme.muted)),
        Span::styled(
            app.ui_state.cost_label.clone(),
            app.theme.bold_fg(app.theme.text),
        ),
        Span::styled(
            format!("  |  state: {turn_badge}"),
            app.theme.fg(app.theme.dim),
        ),
        Span::styled("  |  [F2] Runs", app.theme.fg(app.theme.muted)),
    ]);
    frame.render_widget(Paragraph::new(footer), chunks[status_idx]);

    match app.ui_state.active_view {
        ActiveView::Approval => {
            if let Some(overlay) = &app.approval_overlay {
                render_approval_overlay(frame, area, overlay, &app.theme);
            }
        }
        ActiveView::Runs => {
            render_runs_overlay(frame, area, &app.runs_view, &app.theme);
        }
        ActiveView::Chat => {}
    }
}

fn render_timeline(app: &MilieuApp, frame: &mut Frame<'_>, area: ratatui::layout::Rect) {
    let width = area.width.max(1);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let total_archived = app.ui_state.archived_blocks.len();

    for (idx, block) in app.ui_state.archived_blocks.iter().enumerate() {
        let marker = if block.expanded { "[-]" } else { "[+]" };
        let focus = if total_archived > 1 && app.archived_focus == Some(idx) {
            ">"
        } else {
            ""
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{focus}{marker} Archived #{}: ", block.id),
                app.theme.bold_fg(app.theme.muted),
            ),
            Span::styled(block.summary.clone(), app.theme.fg(app.theme.dim)),
        ]));
        if block.expanded {
            for detail_line in block.details.lines() {
                lines.push(Line::from(Span::styled(
                    format!("    {detail_line}"),
                    app.theme.fg(app.theme.text),
                )));
            }
        }
    }

    for entry in &app.timeline {
        render_entry(entry, width, &app.theme, &mut lines);
        lines.push(Line::from(""));
    }

    let total = lines.len();
    let visible = area.height as usize;
    let offset = if total <= visible {
        0
    } else {
        total
            .saturating_sub(visible)
            .saturating_sub(app.scroll_from_bottom)
    };
    let slice: Vec<Line<'static>> = lines.into_iter().skip(offset).take(visible).collect();
    frame.render_widget(Paragraph::new(slice), area);
}

fn render_entry(entry: &TimelineEntry, width: u16, theme: &Theme, out: &mut Vec<Line<'static>>) {
    match entry {
        TimelineEntry::User { text, steer } => {
            let bg = theme.bg(theme.user_message_bg);
            let fg = bg.fg(theme.user_message_text.to_ratatui());
            let prefix = if *steer { " ↪ steer: " } else { " > " };
            let mut block = Vec::new();
            for l in text.lines() {
                block.push(Line::from(Span::styled(format!("{prefix}{l}"), fg)));
            }
            if block.is_empty() {
                block.push(Line::from(Span::styled(prefix, fg)));
            }
            fill_bg(&mut block, bg, width);
            out.extend(block);
        }
        TimelineEntry::Reasoning {
            text, provisional, ..
        } => {
            let mut style = theme.italic_fg(theme.thinking_text);
            if *provisional {
                style = style.add_modifier(Modifier::DIM);
            }
            let header = if *provisional {
                " Thinking..."
            } else {
                " Thought"
            };
            out.push(Line::from(Span::styled(header, style)));
            for l in text.lines() {
                out.push(Line::from(Span::styled(format!(" {l}"), style)));
            }
        }
        TimelineEntry::Assistant {
            text, provisional, ..
        } => {
            let trimmed = text.trim_start_matches('\n');
            let mut rendered = markdown::render(trimmed, width, theme);
            if rendered.is_empty() {
                rendered.push(Line::from(""));
            }
            if *provisional {
                let dim = Style::default().add_modifier(Modifier::DIM);
                for line in &mut rendered {
                    for span in &mut line.spans {
                        span.style = span.style.patch(dim);
                    }
                }
            }
            out.extend(rendered);
        }
        TimelineEntry::ToolCall {
            tool_name,
            args_preview,
            running,
            output_preview,
            truncated,
            ..
        } => {
            let state = if *running { "running" } else { "done" };
            out.push(Line::from(vec![
                Span::styled(format!("[tool:{state}] "), theme.bold_fg(theme.accent)),
                Span::styled(tool_name.clone(), theme.fg(theme.tool_title)),
                Span::styled(format!(" {args_preview}"), theme.fg(theme.muted)),
            ]));
            if !output_preview.is_empty() {
                out.push(Line::from(Span::styled(
                    format!("  {output_preview}"),
                    theme.fg(theme.tool_output),
                )));
            }
            if let Some((spilled_ref, omitted_bytes)) = truncated {
                out.push(Line::from(Span::styled(
                    format!("  [truncated: {omitted_bytes}B omitted, ref={spilled_ref}]"),
                    theme.fg(theme.warning),
                )));
            }
        }
        TimelineEntry::Status { text } => {
            out.push(Line::from(Span::styled(
                format!(" {text}"),
                theme.status_style(),
            )));
        }
        TimelineEntry::SoftInterrupt {
            source,
            client_id,
            note,
        } => {
            let mut spans = vec![
                Span::styled("[soft_interrupt] ", theme.bold_fg(theme.warning)),
                Span::styled(format!("source={source} "), theme.fg(theme.accent)),
            ];
            if let Some(cid) = client_id {
                spans.push(Span::styled(
                    format!("client={cid} "),
                    theme.bold_fg(theme.text),
                ));
            }
            spans.push(Span::styled(note.clone(), theme.fg(theme.text)));
            out.push(Line::from(spans));
        }
    }
}
