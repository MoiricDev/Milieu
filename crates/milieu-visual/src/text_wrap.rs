//! Pure `alloc` word wrapping and bounding-box measurement helpers for Tier-2 SVG graphs.

use alloc::string::String;
use alloc::vec::Vec;

use graph_ir::Direction;

/// Greedily wraps `text` on whitespace up to `max_lines`, breaking overlong single words.
/// Appends `…` to the final line only when content is truncated.
#[must_use]
pub(crate) fn wrap_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || max_chars == 0 || max_lines == 0 {
        return Vec::new();
    }
    let mut chunks: Vec<String> = Vec::new();
    for word in trimmed.split_whitespace() {
        let wlen = word.chars().count();
        if wlen <= max_chars {
            chunks.push(String::from(word));
        } else {
            let mut cur = String::new();
            let mut count = 0usize;
            for ch in word.chars() {
                if count >= max_chars {
                    chunks.push(cur);
                    cur = String::new();
                    count = 0;
                }
                cur.push(ch);
                count += 1;
            }
            if !cur.is_empty() {
                chunks.push(cur);
            }
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut cur_len = 0usize;
    let mut truncated = false;

    for (idx, chunk) in chunks.iter().enumerate() {
        let clen = chunk.chars().count();
        if current.is_empty() {
            current.push_str(chunk);
            cur_len = clen;
        } else if cur_len + 1 + clen <= max_chars {
            current.push(' ');
            current.push_str(chunk);
            cur_len += 1 + clen;
        } else if lines.len() + 1 >= max_lines {
            truncated = true;
            break;
        } else {
            lines.push(current);
            current = String::from(chunk.as_str());
            cur_len = clen;
        }
        if lines.len() + 1 == max_lines && idx + 1 == chunks.len() {
            break;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if truncated && let Some(last) = lines.last_mut() {
        if last.chars().count() >= max_chars {
            let _popped = last.pop();
        }
        last.push('…');
    }
    lines
}

/// Wraps node title/subtitle and returns `(title_lines, subtitle_lines, box_w, box_h)`.
#[must_use]
pub(crate) fn measure_node_layout(
    label: &str,
    subtitle: Option<&str>,
    dir: Direction,
) -> (Vec<String>, Vec<String>, f64, f64) {
    let (title_max, sub_max, min_w, max_w, pad_w) = match dir {
        Direction::LeftToRight => (20usize, 22usize, 136.0, 196.0, 26.0),
        Direction::TopToBottom => (17usize, 19usize, 118.0, 176.0, 24.0),
    };
    let title_lines = wrap_lines(label, title_max, 3);
    let sub_lines = subtitle.map_or_else(Vec::new, |s| wrap_lines(s, sub_max, 2));

    let longest_title_px = title_lines
        .iter()
        .map(|l| l.chars().count() as f64 * 7.6)
        .fold(0.0_f64, f64::max);
    let longest_sub_px = sub_lines
        .iter()
        .map(|l| l.chars().count() as f64 * 6.8)
        .fold(0.0_f64, f64::max);
    let content_w = longest_title_px.max(longest_sub_px) + pad_w;
    let w = content_w.clamp(min_w, max_w).max(content_w);

    let sub_h = if sub_lines.is_empty() {
        0.0
    } else {
        4.0 + sub_lines.len() as f64 * 14.0
    };
    let h = (12.0 + title_lines.len().max(1) as f64 * 16.5 + sub_h + 12.0).max(44.0);
    (title_lines, sub_lines, w, h)
}

/// Wraps an edge label and returns `(lines, pill_w, pill_h)`.
#[must_use]
pub(crate) fn measure_edge_label(label: &str, dir: Direction) -> (Vec<String>, f64, f64) {
    let max_chars = match dir {
        Direction::LeftToRight => 14usize,
        Direction::TopToBottom => 13usize,
    };
    let lines = wrap_lines(label, max_chars, 2);
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1) as f64;
    let w = (longest * 6.5 + 10.0).max(28.0);
    let h = lines.len().max(1) as f64 * 13.5 + 5.0;
    (lines, w, h)
}

/// Minimum container width required to fit a group's header pill cleanly.
#[must_use]
pub(crate) fn measure_group_title_width(label: &str) -> f64 {
    (label.chars().count() as f64 * 7.2 + 28.0).max(104.0)
}
