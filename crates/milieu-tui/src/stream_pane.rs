//! Wrapped visual-row stream renderer and scroll-bound computation for `MilieuApp`.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::markdown::render_markdown;
use crate::theme::TuiTheme;
use crate::ui_state::{MilieuApp, TimelineEntry};
use crate::workbench_panes::clip;

pub(crate) fn stream_max_scroll(app: &MilieuApp) -> usize {
    let (w, h) = app.last_stream_dims.get();
    let width = w.max(1);
    let mut cache = app.stream_cache.borrow_mut();
    cache.sync(app, width);
    let mut tail = Vec::new();
    cache.render_tail(app, width, &mut tail);
    let total = cache.total_sealed_rows() + tail.len();
    total.saturating_sub(usize::from(h.max(1)))
}

pub(crate) fn render_stream_pane(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let width = area.width.max(1);
    app.last_stream_dims.set((width, area.height.max(1)));
    let mut cache = app.stream_cache.borrow_mut();
    cache.sync(app, width);
    let mut tail = Vec::new();
    cache.render_tail(app, width, &mut tail);
    let total = cache.total_sealed_rows() + tail.len();
    let visible = usize::from(area.height);
    let max_scroll = total.saturating_sub(visible);
    let scroll = app.scroll_from_bottom.min(max_scroll);
    let offset = max_scroll.saturating_sub(scroll);
    let slice = cache.collect_slice(offset, visible, &tail);
    render_wrapped_lines(frame, area, &slice, t.canvas());
}

fn render_wrapped_lines(frame: &mut Frame<'_>, area: Rect, lines: &[Line<'_>], base: Style) {
    let buf = frame.buffer_mut();
    let buf_w = usize::from(buf.area.width);
    let buf_x = usize::from(buf.area.x);
    let left = usize::from(area.x.max(buf.area.x));
    let right = usize::from(area.right().min(buf.area.right()));
    let top = area.y.max(buf.area.y);
    let bottom = area.bottom().min(buf.area.bottom());
    for y in top..bottom {
        let dy = usize::from(y - area.y);
        let row_off = usize::from(y - buf.area.y) * buf_w;
        let mut x = left;
        if let Some(line) = lines.get(dy) {
            let line_style = base.patch(line.style);
            for span in &line.spans {
                if x >= right {
                    break;
                }
                let style = line_style.patch(span.style);
                let text = span.content.as_ref();
                if text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                    let take = text.len().min(right - x);
                    for &b in &text.as_bytes()[..take] {
                        let cell = &mut buf.content[row_off + (x - buf_x)];
                        cell.set_char(b as char);
                        cell.set_style(style);
                        x += 1;
                    }
                } else {
                    let (nx, _) = buf.set_stringn(x as u16, y, text, right - x, style);
                    x = usize::from(nx);
                }
            }
        }
        for cell in &mut buf.content[row_off + (x - buf_x)..row_off + (right - buf_x)] {
            cell.reset();
            cell.set_style(base);
        }
    }
}

pub(crate) fn render_entry(
    entry: &TimelineEntry,
    width: u16,
    t: &TuiTheme,
    out: &mut Vec<Line<'static>>,
) {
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
                usize::from(width).saturating_sub(UnicodeWidthStr::width(tool_name.as_str()) + 16),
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
