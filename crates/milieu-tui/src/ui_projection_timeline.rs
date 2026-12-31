//! Timeline delta, retract, sealing, compaction, and tool-card mutation helpers for [`MilieuApp`].

use ratatui::Frame;

use crate::ui_state::{MilieuApp, TimelineEntry};

impl MilieuApp {
    #[must_use]
    pub fn scroll_from_bottom(&self) -> usize {
        self.scroll_from_bottom
    }

    /// Returns `(sealed_cached_count, cache_hits, cache_rebuilds)`.
    #[must_use]
    pub fn stream_cache_stats(&self) -> (usize, u64, u64) {
        let c = self.stream_cache.borrow();
        (c.sealed_len(), c.cache_hits(), c.cache_rebuilds())
    }

    pub fn draw(&self, frame: &mut Frame<'_>) {
        crate::ui_render::draw_app(self, frame);
    }

    pub(crate) fn apply_retract_from_projection(&mut self) {
        let mut first_removed: Option<usize> = None;
        let mut idx = 0usize;
        self.timeline.retain(|e| {
            let drop_it = matches!(
                e,
                TimelineEntry::Assistant {
                    provisional: true,
                    ..
                } | TimelineEntry::Reasoning {
                    provisional: true,
                    ..
                }
            );
            if drop_it && first_removed.is_none() {
                first_removed = Some(idx);
            }
            idx += 1;
            !drop_it
        });
        if let Some(pos) = first_removed {
            self.stream_cache.borrow_mut().invalidate_from(pos);
        }
        let mut tid = 0u64;
        if let Some(id) = self.projection.active_turn_id() {
            tid = id;
        }
        if !self.projection.provisional_reasoning().is_empty() {
            let txt = self.projection.provisional_reasoning().to_owned();
            self.append_reasoning_delta(tid, &txt);
        }
        if !self.projection.provisional_text().is_empty() {
            let txt = self.projection.provisional_text().to_owned();
            self.append_text_delta(tid, &txt);
        }
    }

    pub(crate) fn append_reasoning_delta(&mut self, turn_id: u64, delta: &str) {
        self.ui_state.is_provisional = true;
        if let Some(TimelineEntry::Reasoning {
            turn_id: tid,
            text,
            provisional: true,
        }) = self.timeline.last_mut()
            && *tid == turn_id
        {
            text.push_str(delta);
            return;
        }
        self.timeline.push(TimelineEntry::Reasoning {
            turn_id,
            text: String::from(delta),
            provisional: true,
        });
    }

    pub(crate) fn append_text_delta(&mut self, turn_id: u64, delta: &str) {
        self.ui_state.is_provisional = true;
        if let Some(TimelineEntry::Assistant {
            turn_id: tid,
            text,
            provisional: true,
        }) = self.timeline.last_mut()
            && *tid == turn_id
        {
            text.push_str(delta);
            return;
        }
        self.timeline.push(TimelineEntry::Assistant {
            turn_id,
            text: String::from(delta),
            provisional: true,
        });
    }

    pub(crate) fn seal_provisional(&mut self) {
        self.ui_state.is_provisional = false;
        for entry in &mut self.timeline {
            if let TimelineEntry::Reasoning { provisional, .. }
            | TimelineEntry::Assistant { provisional, .. } = entry
            {
                *provisional = false;
            }
        }
    }

    pub(crate) fn push_compaction_from_snapshot(&mut self, content: &str) {
        if self
            .ui_state
            .archived_blocks
            .iter()
            .any(|b| b.details == content)
        {
            return;
        }
        let summary = if let Some((first, rest)) = content.split_once('\n')
            && !rest.trim().is_empty()
            && !first.trim().is_empty()
        {
            first.trim().to_owned()
        } else {
            String::from("Compacted context summary")
        };
        self.push_archived_compaction(summary, content);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upsert_tool_call(
        &mut self,
        call_id: &str,
        tool_name: &str,
        args_preview: &str,
        running: bool,
        duration_ms: Option<u64>,
        output_preview: &str,
        truncated: Option<(String, u64)>,
    ) {
        if !call_id.is_empty()
            && let Some((
                idx,
                TimelineEntry::ToolCall {
                    running: pr,
                    duration_ms: pd,
                    output_preview: po,
                    truncated: pt,
                    ..
                },
            )) = self.timeline.iter_mut().enumerate().rev().find(|(_, e)| {
                matches!(e, TimelineEntry::ToolCall { call_id: cid, .. } if cid == call_id)
            })
        {
            *pr = running;
            *pd = duration_ms;
            *po = String::from(output_preview);
            *pt = truncated;
            self.stream_cache.borrow_mut().invalidate_from(idx);
            return;
        }
        self.timeline.push(TimelineEntry::ToolCall {
            call_id: String::from(call_id),
            tool_name: String::from(tool_name),
            args_preview: String::from(args_preview),
            running,
            duration_ms,
            output_preview: String::from(output_preview),
            truncated,
            expanded: false,
        });
    }
}
