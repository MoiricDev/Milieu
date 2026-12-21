//! Wrapped visual-row stream renderer and scroll-bound computation for `MilieuApp`.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthChar;

use crate::markdown::render_markdown;
use crate::theme::TuiTheme;
use crate::ui_state::{MilieuApp, TimelineEntry};
use crate::workbench_panes::clip;

pub(crate) fn stream_max_scroll(app: &MilieuApp) -> usize {
    let (w, h) = app.last_stream_dims.get();
    let visual = build_visual_stream_lines(app, w.max(1));
    visual.len().saturating_sub(usize::from(h.max(1)))
}

pub(crate) fn render_stream_pane(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    app.last_stream_dims
        .set((area.width.max(1), area.height.max(1)));
    let visual = build_visual_stream_lines(app, area.width.max(1));
    let visible = usize::from(area.height);
    let max_scroll = visual.len().saturating_sub(visible);
    let scroll = app.scroll_from_bottom.min(max_scroll);
    let offset = max_scroll.saturating_sub(scroll);
    let slice: Vec<Line<'static>> = visual.into_iter().skip(offset).take(visible).collect();
    frame.render_widget(Paragraph::new(slice).style(t.canvas()), area);
}

fn build_visual_stream_lines(app: &MilieuApp, area_width: u16) -> Vec<Line<'static>> {
    let t = &app.theme;
    let max_w = usize::from(area_width.max(1));
    let md_width = area_width.saturating_sub(1).max(1);
    let mut logical: Vec<Line<'static>> = Vec::new();
    let total_arch = app.ui_state.archived_blocks.len();
    for (idx, block) in app.ui_state.archived_blocks.iter().enumerate() {
        let marker = if block.expanded { "▾" } else { "▸" };
        let focus = total_arch > 1 && app.archived_focus == Some(idx);
        logical.push(Line::from(vec![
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
                logical.push(Line::from(Span::styled(
                    format!("   {dl}"),
                    t.fg(t.fg_primary, t.bg_canvas),
                )));
            }
        }
    }
    for entry in &app.timeline {
        render_entry(entry, md_width, t, &mut logical);
    }
    let mut visual = Vec::with_capacity(logical.len());
    for line in logical {
        wrap_line(line, max_w, &mut visual);
    }
    visual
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
            output_preview,
            truncated,
            expanded,
            ..
        } => {
            if !*running
                && tool_name == "emit_visual"
                && let Ok(outer) = hexcore_protocol::json::Json::parse(output_preview)
                && outer
                    .field("ok")
                    .and_then(hexcore_protocol::json::Json::as_bool)
                    == Some(true)
                && let Some(vjson) = outer
                    .field("visual_json")
                    .and_then(hexcore_protocol::json::Json::as_str)
                && let Ok(doc) = graph_ir::decode_document(vjson)
                && graph_ir::validate_document(&doc).is_ok()
            {
                out.extend(crate::visual_render::render_visual_lines(&doc, width, t));
                return;
            }
            let (glyph, gcol) = if *running {
                ("◐", t.state_warn)
            } else {
                ("✓", t.state_ok)
            };
            let dur = duration_ms.map_or_else(String::new, |ms| format!("  {ms} ms"));
            let chevron = if output_preview.is_empty() {
                ""
            } else if *expanded {
                " ▾"
            } else {
                " ▸"
            };
            let target = clip(
                args_preview,
                usize::from(width).saturating_sub(tool_name.len() + 16),
            );
            out.push(Line::from(vec![
                Span::styled(format!(" {glyph} "), t.fg(gcol, bg)),
                Span::styled(tool_name.clone(), t.fg(t.fg_primary, bg)),
                Span::styled(format!(" {target}{dur}{chevron}"), t.muted(bg)),
            ]));
            if *expanded && !output_preview.is_empty() {
                for ol in output_preview.lines() {
                    out.push(Line::from(Span::styled(format!("   {ol}"), t.muted(bg))));
                }
            }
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

/// Wraps one logical Ratatui [`Line`] into exact `<= max_w`-column visual rows at word boundaries.
pub(crate) fn wrap_line(line: Line<'static>, max_w: usize, out: &mut Vec<Line<'static>>) {
    let w = max_w.max(1);
    if line.spans.is_empty() || line.spans.iter().all(|s| s.content.is_empty()) {
        out.push(Line::from(""));
        return;
    }
    wrap_spans(line.spans, w, out);
}

type WrapToken = (bool, Vec<(String, Style)>, usize);

pub(crate) fn wrap_spans(spans: Vec<Span<'static>>, max_w: usize, out: &mut Vec<Line<'static>>) {
    let mut words: Vec<WrapToken> = Vec::new();
    for span in spans {
        let style = span.style;
        let mut iter = span.content.chars().peekable();
        while let Some(&first) = iter.peek() {
            let is_ws = first.is_whitespace();
            let mut chunk = String::new();
            let mut w = 0usize;
            while let Some(&ch) = iter.peek() {
                if ch.is_whitespace() != is_ws {
                    break;
                }
                iter.next();
                chunk.push(ch);
                w += UnicodeWidthChar::width(ch).unwrap_or(1);
            }
            if let Some(last) = words.last_mut()
                && last.0 == is_ws
            {
                last.1.push((chunk, style));
                last.2 += w;
            } else {
                words.push((is_ws, vec![(chunk, style)], w));
            }
        }
    }

    let mut line_spans: Vec<Span<'static>> = Vec::new();
    let mut col = 0usize;
    let mut wrapped = false;
    for (is_ws, parts, tok_w) in words {
        if is_ws && wrapped && col == 0 {
            continue;
        }
        if !is_ws && col > 0 && col + tok_w > max_w && tok_w <= max_w {
            out.push(Line::from(std::mem::take(&mut line_spans)));
            col = 0;
            wrapped = true;
        }
        if col + tok_w <= max_w {
            for (text, style) in parts {
                line_spans.push(Span::styled(text, style));
            }
            col += tok_w;
        } else {
            for (text, style) in parts {
                let mut buf = String::new();
                for ch in text.chars() {
                    let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
                    if col + cw > max_w && (!buf.is_empty() || !line_spans.is_empty()) {
                        if !buf.is_empty() {
                            line_spans.push(Span::styled(std::mem::take(&mut buf), style));
                        }
                        out.push(Line::from(std::mem::take(&mut line_spans)));
                        col = 0;
                        wrapped = true;
                        if ch.is_whitespace() {
                            continue;
                        }
                    }
                    buf.push(ch);
                    col += cw;
                }
                if !buf.is_empty() {
                    line_spans.push(Span::styled(buf, style));
                }
            }
        }
    }
    if !line_spans.is_empty() {
        out.push(Line::from(line_spans));
    }
}
