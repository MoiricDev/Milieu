//! Compact first-party Markdown renderer styled strictly through [`TuiTheme`].

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use crate::theme::TuiTheme;

/// Renders a Markdown string into wrapped Ratatui lines for `width` columns.
#[must_use]
pub fn render_markdown(input: &str, width: u16, theme: &TuiTheme) -> Vec<Line<'static>> {
    let max_w = usize::from(width.max(8));
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut style_stack: Vec<Style> = vec![theme.canvas()];
    let mut in_code_block = false;
    let mut list_prefix: Option<&'static str> = None;

    let flush = |cur: &mut Vec<Span<'static>>, out: &mut Vec<Line<'static>>| {
        if !cur.is_empty() {
            let taken = std::mem::take(cur);
            wrap_spans(taken, max_w, out);
        }
    };

    for event in Parser::new(input) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    flush(&mut current, &mut lines);
                    let color = if matches!(level, HeadingLevel::H1) {
                        theme.accent_primary
                    } else {
                        theme.fg_primary
                    };
                    style_stack.push(theme.bold(color, theme.bg_canvas));
                }
                Tag::Strong => {
                    let top = style_stack.last().copied().unwrap_or(theme.canvas());
                    style_stack.push(top.add_modifier(Modifier::BOLD));
                }
                Tag::Emphasis => {
                    let top = style_stack.last().copied().unwrap_or(theme.canvas());
                    style_stack.push(top.add_modifier(Modifier::ITALIC));
                }
                Tag::CodeBlock(_) => {
                    flush(&mut current, &mut lines);
                    in_code_block = true;
                    style_stack.push(theme.fg(theme.fg_primary, theme.bg_panel));
                }
                Tag::Item => {
                    flush(&mut current, &mut lines);
                    list_prefix = Some("· ");
                }
                Tag::BlockQuote(_) => {
                    flush(&mut current, &mut lines);
                    current.push(Span::styled(
                        "▎ ",
                        theme.fg(theme.accent_primary, theme.bg_canvas),
                    ));
                }
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Heading(_) => {
                    style_stack.pop();
                    flush(&mut current, &mut lines);
                }
                TagEnd::Strong | TagEnd::Emphasis => {
                    style_stack.pop();
                }
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    style_stack.pop();
                    flush(&mut current, &mut lines);
                }
                TagEnd::Paragraph | TagEnd::Item | TagEnd::BlockQuote(_) => {
                    list_prefix = None;
                    flush(&mut current, &mut lines);
                }
                _ => {}
            },
            Event::Code(code) => {
                let s = theme.fg(theme.accent_primary, theme.bg_elevated);
                current.push(Span::styled(code.into_string(), s));
            }
            Event::Text(text) => {
                let style = style_stack.last().copied().unwrap_or(theme.canvas());
                if in_code_block {
                    for raw_line in text.lines() {
                        let padded = format!("  {raw_line}");
                        lines.push(Line::from(Span::styled(padded, style)));
                    }
                } else {
                    if let Some(prefix) = list_prefix.take() {
                        current.push(Span::styled(
                            prefix,
                            theme.fg(theme.accent_primary, theme.bg_canvas),
                        ));
                    }
                    current.push(Span::styled(text.into_string(), style));
                }
            }
            Event::SoftBreak => {
                current.push(Span::styled(
                    " ",
                    style_stack.last().copied().unwrap_or(theme.canvas()),
                ));
            }
            Event::HardBreak => flush(&mut current, &mut lines),
            _ => {}
        }
    }
    flush(&mut current, &mut lines);
    lines
}

fn wrap_spans(spans: Vec<Span<'static>>, max_w: usize, out: &mut Vec<Line<'static>>) {
    let mut line_spans: Vec<Span<'static>> = Vec::new();
    let mut col = 0usize;
    for span in spans {
        let style = span.style;
        let mut buf = String::new();
        for ch in span.content.chars() {
            let w = UnicodeWidthChar::width(ch).unwrap_or(1);
            if col + w > max_w && (!buf.is_empty() || !line_spans.is_empty()) {
                if !buf.is_empty() {
                    line_spans.push(Span::styled(std::mem::take(&mut buf), style));
                }
                out.push(Line::from(std::mem::take(&mut line_spans)));
                col = 0;
            }
            buf.push(ch);
            col += w;
        }
        if !buf.is_empty() {
            line_spans.push(Span::styled(buf, style));
        }
    }
    if !line_spans.is_empty() {
        out.push(Line::from(line_spans));
    }
}
