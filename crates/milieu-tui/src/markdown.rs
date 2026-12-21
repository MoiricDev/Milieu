//! Compact first-party Markdown & GFM table renderer styled strictly through [`TuiTheme`].

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::stream_pane::wrap_spans;
use crate::theme::TuiTheme;

struct TableState {
    in_head: bool,
    head: Vec<String>,
    rows: Vec<Vec<String>>,
    current_row: Vec<String>,
    current_cell: String,
    in_cell: bool,
}

impl TableState {
    fn new() -> Self {
        Self {
            in_head: false,
            head: Vec::new(),
            rows: Vec::new(),
            current_row: Vec::new(),
            current_cell: String::new(),
            in_cell: false,
        }
    }

    fn render(self, max_w: usize, theme: &TuiTheme, out: &mut Vec<Line<'static>>) {
        let mut col_count = self.head.len();
        for row in &self.rows {
            col_count = col_count.max(row.len());
        }
        if col_count == 0 {
            return;
        }
        let mut widths = vec![1usize; col_count];
        for (i, cell) in self.head.iter().enumerate() {
            widths[i] = widths[i].max(UnicodeWidthStr::width(cell.trim()));
        }
        for row in &self.rows {
            for (i, cell) in row.iter().enumerate() {
                widths[i] = widths[i].max(UnicodeWidthStr::width(cell.trim()));
            }
        }
        let gutter = 2usize;
        let budget = max_w.saturating_sub(2 + gutter * col_count.saturating_sub(1));
        let sum: usize = widths.iter().sum();
        if sum > budget && budget >= col_count {
            let cap = (budget / col_count).max(3);
            for w in &mut widths {
                if *w > cap {
                    *w = cap;
                }
            }
        }
        if !self.head.is_empty() {
            let hdr_line = format_table_row(&self.head, &widths);
            out.push(Line::from(Span::styled(
                hdr_line,
                theme.bold(theme.fg_primary, theme.bg_canvas),
            )));
            let rule_w: usize = widths.iter().sum::<usize>() + gutter * col_count.saturating_sub(1);
            let rule = format!("  {}", "─".repeat(rule_w.min(max_w.saturating_sub(2))));
            out.push(Line::from(Span::styled(
                rule,
                theme.hairline(theme.bg_canvas),
            )));
        }
        for row in &self.rows {
            let body_line = format_table_row(row, &widths);
            out.push(Line::from(Span::styled(
                body_line,
                theme.fg(theme.fg_primary, theme.bg_canvas),
            )));
        }
    }
}

fn format_table_row(cells: &[String], widths: &[usize]) -> String {
    let mut out = String::from("  ");
    for (idx, &col_w) in widths.iter().enumerate() {
        if idx > 0 {
            out.push_str("  ");
        }
        let raw = cells.get(idx).map_or("", |s| s.trim());
        let fitted = fit_cell(raw, col_w);
        let pad = col_w.saturating_sub(UnicodeWidthStr::width(fitted.as_str()));
        out.push_str(&fitted);
        for _ in 0..pad {
            out.push(' ');
        }
    }
    out
}

fn fit_cell(s: &str, max_w: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_w {
        return s.to_owned();
    }
    if max_w == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0usize;
    let target = max_w.saturating_sub(1);
    for ch in s.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        if used + w > target {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Renders a Markdown string (with GFM tables) into wrapped Ratatui lines for `width` columns.
#[must_use]
pub fn render_markdown(input: &str, width: u16, theme: &TuiTheme) -> Vec<Line<'static>> {
    let max_w = usize::from(width.max(8));
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut style_stack: Vec<Style> = vec![theme.canvas()];
    let mut in_code_block = false;
    let mut in_visual_fence = false;
    let mut visual_buf = String::new();
    let mut list_prefix: Option<&'static str> = None;
    let mut table: Option<TableState> = None;

    let flush = |cur: &mut Vec<Span<'static>>, out: &mut Vec<Line<'static>>| {
        if !cur.is_empty() {
            let taken = std::mem::take(cur);
            wrap_spans(taken, max_w, out);
        }
    };

    for event in Parser::new_ext(input, Options::ENABLE_TABLES) {
        if let Some(tbl) = &mut table {
            match event {
                Event::Start(Tag::TableHead) => tbl.in_head = true,
                Event::End(TagEnd::TableHead) => {
                    if !tbl.current_row.is_empty() {
                        tbl.head = std::mem::take(&mut tbl.current_row);
                    }
                    tbl.in_head = false;
                }
                Event::Start(Tag::TableRow) => tbl.current_row.clear(),
                Event::End(TagEnd::TableRow) => {
                    let row = std::mem::take(&mut tbl.current_row);
                    if tbl.in_head {
                        tbl.head = row;
                    } else {
                        tbl.rows.push(row);
                    }
                }
                Event::Start(Tag::TableCell) => {
                    tbl.current_cell.clear();
                    tbl.in_cell = true;
                }
                Event::End(TagEnd::TableCell) => {
                    tbl.in_cell = false;
                    tbl.current_row.push(std::mem::take(&mut tbl.current_cell));
                }
                Event::Text(text) | Event::Code(text) if tbl.in_cell => {
                    tbl.current_cell.push_str(&text);
                }
                Event::SoftBreak | Event::HardBreak if tbl.in_cell => {
                    tbl.current_cell.push(' ');
                }
                Event::End(TagEnd::Table) => {
                    if let Some(done) = table.take() {
                        done.render(max_w, theme, &mut lines);
                    }
                }
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(tag) => match tag {
                Tag::Table(_) => {
                    flush(&mut current, &mut lines);
                    table = Some(TableState::new());
                }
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
                Tag::CodeBlock(kind) => {
                    flush(&mut current, &mut lines);
                    let is_visual = match kind {
                        CodeBlockKind::Fenced(lang) => lang
                            .split_whitespace()
                            .next()
                            .is_some_and(|w| w.eq_ignore_ascii_case("visual")),
                        CodeBlockKind::Indented => false,
                    };
                    if is_visual {
                        in_visual_fence = true;
                        visual_buf.clear();
                    } else {
                        in_code_block = true;
                        style_stack.push(theme.fg(theme.fg_primary, theme.bg_panel));
                    }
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
                    if in_visual_fence {
                        in_visual_fence = false;
                        if let Ok(doc) = graph_ir::decode_document(&visual_buf)
                            && graph_ir::validate_document(&doc).is_ok()
                        {
                            lines.extend(crate::visual_render::render_visual_lines(
                                &doc, width, theme,
                            ));
                        } else {
                            let fallback_style = theme.fg(theme.fg_muted, theme.bg_panel);
                            for raw_line in visual_buf.lines() {
                                wrap_spans(
                                    vec![Span::styled(format!("  {raw_line}"), fallback_style)],
                                    max_w,
                                    &mut lines,
                                );
                            }
                        }
                        visual_buf.clear();
                    } else {
                        in_code_block = false;
                        style_stack.pop();
                        flush(&mut current, &mut lines);
                    }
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
                if in_visual_fence {
                    visual_buf.push_str(&text);
                    continue;
                }
                let style = style_stack.last().copied().unwrap_or(theme.canvas());
                if in_code_block {
                    for raw_line in text.lines() {
                        let padded = format!("  {raw_line}");
                        wrap_spans(vec![Span::styled(padded, style)], max_w, &mut lines);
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
