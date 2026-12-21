//! Unified-diff hunk parser and HTML emitter for Milieu Workbench approval cards.

use core::fmt::{self, Write as _};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffLineKind {
    Context,
    Addition,
    Deletion,
}

impl DiffLineKind {
    const fn glyph(self) -> char {
        match self {
            Self::Context => ' ',
            Self::Addition => '+',
            Self::Deletion => '-',
        }
    }
}

struct DiffLine {
    kind: DiffLineKind,
    old_line: Option<u32>,
    new_line: Option<u32>,
    content: String,
}

impl DiffLine {
    const fn anchor_line(&self) -> Option<u32> {
        match self.new_line {
            Some(n) => Some(n),
            None => self.old_line,
        }
    }
}

struct DiffHunk {
    file_path: String,
    additions: u32,
    deletions: u32,
    lines: Vec<DiffLine>,
}

pub(crate) fn wfmt(out: &mut String, args: fmt::Arguments<'_>) {
    if out.write_fmt(args).is_err() {
        // String::write_fmt is infallible.
    }
}

pub(crate) fn push_html_escaped(out: &mut String, raw: &str) {
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

pub(crate) fn render_diff_hunk_deck_html(
    turn_id: u64,
    raw_diff: &str,
    fallback_path: Option<&str>,
) -> String {
    let hunks = parse_unified_diff(raw_diff, fallback_path);
    if hunks.is_empty() {
        return String::new();
    }
    let total = hunks.len();
    let mut out = String::with_capacity(1024 + raw_diff.len());
    wfmt(
        &mut out,
        format_args!(
            "<div class=\"hx-hunk-deck\" data-hunk-deck=\"{turn_id}\" data-hunk-count=\"{total}\" data-hunk-idx=\"0\"><div class=\"hx-hunk-top\"><span class=\"hx-hunk-title mono\">Diff Review</span><span class=\"meta mono num\">Tap line to steer · {total} hunk(s)</span></div>"
        ),
    );
    for (idx, hunk) in hunks.iter().enumerate() {
        let hidden = if idx > 0 { " hidden" } else { "" };
        wfmt(
            &mut out,
            format_args!(
                "<div class=\"hx-hunk-slide\" data-hunk-slide=\"{idx}\"{hidden}><div class=\"hx-hunk-hdr\"><span class=\"hx-hunk-file mono\">"
            ),
        );
        push_html_escaped(&mut out, &hunk.file_path);
        wfmt(
            &mut out,
            format_args!(
                "</span><span class=\"meta mono num\">Hunk {}/{total} · +{} -{}</span></div><div class=\"hx-diff-scroll\"><table class=\"hx-diff-tbl\"><tbody>",
                idx + 1,
                hunk.additions,
                hunk.deletions
            ),
        );
        for line in &hunk.lines {
            let cls = match line.kind {
                DiffLineKind::Addition => "hx-diff-row is-add",
                DiffLineKind::Deletion => "hx-diff-row is-del",
                DiffLineKind::Context => "hx-diff-row",
            };
            let clean_path = strip_git_prefix(hunk.file_path.trim());
            let ln = line.anchor_line().unwrap_or(1);
            wfmt(
                &mut out,
                format_args!("<tr class=\"{cls}\" data-steer-anchor=\"@"),
            );
            push_html_escaped(&mut out, clean_path);
            wfmt(&mut out, format_args!(":L{ln}\"><td class=\"hx-diff-ln\">"));
            if let Some(o) = line.old_line {
                wfmt(&mut out, format_args!("{o}"));
            }
            out.push_str("</td><td class=\"hx-diff-ln\">");
            if let Some(n) = line.new_line {
                wfmt(&mut out, format_args!("{n}"));
            }
            wfmt(
                &mut out,
                format_args!(
                    "</td><td class=\"hx-diff-sig\">{}</td><td class=\"hx-diff-code\">",
                    line.kind.glyph()
                ),
            );
            push_html_escaped(&mut out, &line.content);
            out.push_str("</td></tr>");
        }
        out.push_str("</tbody></table></div></div>");
    }
    if total > 1 {
        wfmt(
            &mut out,
            format_args!(
                "<div class=\"hx-hunk-nav\"><button type=\"button\" class=\"btn\" data-hunk-prev=\"1\">← Prev</button><span class=\"meta mono num\" data-hunk-counter=\"1\">1 / {total}</span><button type=\"button\" class=\"btn\" data-hunk-next=\"1\">Next →</button></div>"
            ),
        );
    }
    out.push_str("</div>");
    out
}

fn parse_unified_diff(raw_diff: &str, fallback_path: Option<&str>) -> Vec<DiffHunk> {
    let mut current_file = fallback_path
        .map(strip_git_prefix)
        .filter(|s| !s.is_empty())
        .map_or_else(|| String::from("workspace"), str::to_string);
    let mut hunks: Vec<DiffHunk> = Vec::new();
    let mut old_ln = 1u32;
    let mut new_ln = 1u32;

    for raw_line in raw_diff.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(rest) = line.strip_prefix("+++ ") {
            let candidate = strip_git_prefix(rest.split('\t').next().unwrap_or(rest).trim());
            if !candidate.is_empty() && candidate != "/dev/null" {
                current_file = candidate.to_string();
            }
            continue;
        }
        if line.starts_with("--- ")
            || line.starts_with("diff --git ")
            || line.starts_with("index ")
            || line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("\\ No newline")
        {
            continue;
        }
        if line.starts_with("@@") {
            let (o_s, n_s) = parse_hunk_range_header(line);
            old_ln = o_s;
            new_ln = n_s;
            hunks.push(DiffHunk {
                file_path: current_file.clone(),
                additions: 0,
                deletions: 0,
                lines: Vec::new(),
            });
            continue;
        }
        if hunks.is_empty() && (line.starts_with('+') || line.starts_with('-')) {
            old_ln = 1;
            new_ln = 1;
            hunks.push(DiffHunk {
                file_path: current_file.clone(),
                additions: 0,
                deletions: 0,
                lines: Vec::new(),
            });
        }
        let Some(active) = hunks.last_mut() else {
            continue;
        };
        if let Some(added) = line.strip_prefix('+') {
            active.additions = active.additions.saturating_add(1);
            active.lines.push(DiffLine {
                kind: DiffLineKind::Addition,
                old_line: None,
                new_line: Some(new_ln),
                content: added.to_string(),
            });
            new_ln = new_ln.saturating_add(1);
        } else if let Some(removed) = line.strip_prefix('-') {
            active.deletions = active.deletions.saturating_add(1);
            active.lines.push(DiffLine {
                kind: DiffLineKind::Deletion,
                old_line: Some(old_ln),
                new_line: None,
                content: removed.to_string(),
            });
            old_ln = old_ln.saturating_add(1);
        } else {
            let ctx = line.strip_prefix(' ').unwrap_or(line);
            active.lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_line: Some(old_ln),
                new_line: Some(new_ln),
                content: ctx.to_string(),
            });
            old_ln = old_ln.saturating_add(1);
            new_ln = new_ln.saturating_add(1);
        }
    }
    hunks.retain(|h| !h.lines.is_empty());
    hunks
}

fn strip_git_prefix(path: &str) -> &str {
    path.strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(path)
}

fn parse_hunk_range_header(header: &str) -> (u32, u32) {
    let body = header.strip_prefix("@@").unwrap_or(header).trim_start();
    let ranges = body.split("@@").next().unwrap_or("");
    let mut old_start = 1u32;
    let mut new_start = 1u32;
    for token in ranges.split_whitespace() {
        if let Some(rest) = token.strip_prefix('-') {
            old_start = parse_range_start(rest);
        } else if let Some(rest) = token.strip_prefix('+') {
            new_start = parse_range_start(rest);
        }
    }
    (old_start, new_start)
}

fn parse_range_start(spec: &str) -> u32 {
    let num_str = spec.split(',').next().unwrap_or(spec);
    match num_str.parse::<u32>() {
        Ok(0) | Err(_) => 1,
        Ok(n) => n,
    }
}
