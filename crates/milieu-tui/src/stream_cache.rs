//! Sealed-entry visual-row memoization cache for `MilieuApp` stream rendering.

use std::borrow::Cow;

use ratatui::text::{Line, Span};

use crate::stream_cache_sig::{EntrySig, compute_archived_sig, is_sealable};
use crate::stream_pane::{render_entry, wrap_line};
use crate::theme::ThemeMode;
use crate::ui_state::MilieuApp;

struct CachedEntryLines {
    sig: EntrySig,
    row_start: usize,
    row_end: usize,
    lines: Vec<Line<'static>>,
}

/// Memoizes wrapped visual rows for archived blocks and the contiguous sealed timeline prefix.
pub(crate) struct StreamRenderCache {
    area_width: Option<u16>,
    theme_mode: Option<ThemeMode>,
    archived_sig: Option<u64>,
    archived_lines: Vec<Line<'static>>,
    sealed_entries: Vec<CachedEntryLines>,
    sealed_total_rows: usize,
    cache_hits: u64,
    cache_rebuilds: u64,
}

impl Default for StreamRenderCache {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamRenderCache {
    pub(crate) fn new() -> Self {
        Self {
            area_width: None,
            theme_mode: None,
            archived_sig: None,
            archived_lines: Vec::new(),
            sealed_entries: Vec::new(),
            sealed_total_rows: 0,
            cache_hits: 0,
            cache_rebuilds: 0,
        }
    }

    pub(crate) fn sealed_len(&self) -> usize {
        self.sealed_entries.len()
    }

    pub(crate) fn cache_hits(&self) -> u64 {
        self.cache_hits
    }

    pub(crate) fn cache_rebuilds(&self) -> u64 {
        self.cache_rebuilds
    }

    pub(crate) fn invalidate_all(&mut self) {
        self.archived_sig = None;
        self.archived_lines.clear();
        self.sealed_entries.clear();
        self.sealed_total_rows = 0;
    }

    pub(crate) fn invalidate_from(&mut self, index: usize) {
        if index < self.sealed_entries.len() {
            self.sealed_entries.truncate(index);
            self.sealed_total_rows = self.sealed_entries.last().map_or(0, |e| e.row_end);
        }
    }

    pub(crate) fn total_sealed_rows(&self) -> usize {
        self.archived_lines.len() + self.sealed_total_rows
    }

    pub(crate) fn sync(&mut self, app: &MilieuApp, area_width: u16) {
        let w = area_width.max(1);
        let max_w = usize::from(w);
        let md_width = w.saturating_sub(1).max(1);

        if self.area_width != Some(w) || self.theme_mode != Some(app.theme.mode) {
            self.invalidate_all();
            self.area_width = Some(w);
            self.theme_mode = Some(app.theme.mode);
        }

        let arch_sig = compute_archived_sig(app);
        if self.archived_sig != Some(arch_sig) {
            self.archived_lines.clear();
            let mut logical = Vec::new();
            render_archived_blocks(app, &mut logical);
            for line in logical {
                wrap_line(line, max_w, &mut self.archived_lines);
            }
            self.archived_sig = Some(arch_sig);
        }

        if app.timeline.len() < self.sealed_entries.len() {
            self.sealed_entries.clear();
            self.sealed_total_rows = 0;
        }

        let mut logical = Vec::new();
        for (i, entry) in app.timeline.iter().enumerate() {
            if !is_sealable(entry) {
                self.invalidate_from(i);
                break;
            }
            let sig = EntrySig::of(entry);
            if let Some(cached) = self.sealed_entries.get(i) {
                if cached.sig == sig {
                    self.cache_hits = self.cache_hits.saturating_add(1);
                    continue;
                }
                self.invalidate_from(i);
            }
            logical.clear();
            render_entry(entry, md_width, &app.theme, &mut logical);
            let mut wrapped = Vec::with_capacity(logical.len());
            for line in logical.drain(..) {
                wrap_line(line, max_w, &mut wrapped);
            }
            let row_start = self.sealed_total_rows;
            let row_end = row_start + wrapped.len();
            self.sealed_total_rows = row_end;
            self.sealed_entries.push(CachedEntryLines {
                sig,
                row_start,
                row_end,
                lines: wrapped,
            });
            self.cache_rebuilds = self.cache_rebuilds.saturating_add(1);
        }
    }

    pub(crate) fn render_tail(
        &self,
        app: &MilieuApp,
        area_width: u16,
        out: &mut Vec<Line<'static>>,
    ) {
        let start = self.sealed_entries.len();
        if start >= app.timeline.len() {
            return;
        }
        let w = area_width.max(1);
        let max_w = usize::from(w);
        let md_width = w.saturating_sub(1).max(1);
        let mut logical = Vec::new();
        for entry in &app.timeline[start..] {
            render_entry(entry, md_width, &app.theme, &mut logical);
        }
        for line in logical {
            wrap_line(line, max_w, out);
        }
    }

    pub(crate) fn collect_slice<'a>(
        &'a self,
        offset: usize,
        visible: usize,
        tail: &'a [Line<'static>],
    ) -> Vec<Line<'a>> {
        if visible == 0 {
            return Vec::new();
        }
        let end = offset.saturating_add(visible);
        let mut slice = Vec::with_capacity(visible);

        let arch_len = self.archived_lines.len();
        if offset < arch_len {
            let take_end = end.min(arch_len);
            for line in &self.archived_lines[offset..take_end] {
                slice.push(borrow_line(line));
            }
        }

        let sealed_end = arch_len + self.sealed_total_rows;
        if offset < sealed_end && end > arch_len {
            let rel_start = offset.saturating_sub(arch_len);
            let rel_end = end.min(sealed_end).saturating_sub(arch_len);
            let first_idx = self
                .sealed_entries
                .partition_point(|e| e.row_end <= rel_start);
            for entry in &self.sealed_entries[first_idx..] {
                if entry.row_start >= rel_end {
                    break;
                }
                let local_start = rel_start.saturating_sub(entry.row_start);
                let local_end = rel_end.min(entry.row_end).saturating_sub(entry.row_start);
                if local_start < local_end {
                    for line in &entry.lines[local_start..local_end] {
                        slice.push(borrow_line(line));
                    }
                }
            }
        }

        if end > sealed_end && !tail.is_empty() {
            let tail_start = offset.saturating_sub(sealed_end);
            let tail_end = end.saturating_sub(sealed_end).min(tail.len());
            if tail_start < tail_end {
                for line in &tail[tail_start..tail_end] {
                    slice.push(borrow_line(line));
                }
            }
        }

        slice
    }
}

fn borrow_line<'a>(line: &'a Line<'static>) -> Line<'a> {
    let spans: Vec<Span<'a>> = line
        .spans
        .iter()
        .map(|s| Span {
            content: Cow::Borrowed(s.content.as_ref()),
            style: s.style,
        })
        .collect();
    Line {
        style: line.style,
        alignment: line.alignment,
        spans,
    }
}

fn render_archived_blocks(app: &MilieuApp, out: &mut Vec<Line<'static>>) {
    let t = &app.theme;
    let total_arch = app.ui_state.archived_blocks.len();
    for (idx, block) in app.ui_state.archived_blocks.iter().enumerate() {
        let marker = if block.expanded { "▾" } else { "▸" };
        let focus = total_arch > 1 && app.archived_focus == Some(idx);
        out.push(Line::from(vec![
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
                out.push(Line::from(Span::styled(
                    format!("   {dl}"),
                    t.fg(t.fg_primary, t.bg_canvas),
                )));
            }
        }
    }
}
