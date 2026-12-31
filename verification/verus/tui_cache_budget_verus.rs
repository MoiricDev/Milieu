// @verus-mirror: crates/milieu-tui/src/stream_cache.rs sha256=9be9e1da4df4a0061bd848eb3305bb810cc5cb8498b9179fb3e073bc6212fc05
// @verus-mirror: crates/milieu-tui/src/ui_render.rs sha256=eac1416d7ac706e14789fac1b1384157eb44efcb01b41a748e25777acf804b33
//
// Verus SMT formal verification mirror for `milieu-tui` layout budgets & stream memoization:
//   - `DESIGN.md` border-cell overhead `< 15%` (`< 288` of `1920` at `80×24`; `< 720` of `4800` at `120×40`)
//   - Stream pane height `>= 60%` for `80×24` and `120×40` (including multiline composer heights `2` / `3`)
//   - Scroll viewport clamping soundness (`offset + visible_take <= total_visual_lines`)
//   - Sealed-entry cache validity across append-only streaming deltas and invalidation on width/theme/shrink

use vstd::prelude::*;

verus! {

pub open spec fn spec_composer_height(wide: bool, multiline: bool) -> int {
    if wide {
        if multiline { 3 } else { 2 }
    } else if multiline {
        2
    } else {
        1
    }
}

pub open spec fn spec_stream_rows_height(total_h: u16, wide: bool, multiline: bool) -> int {
    (total_h as int) - 3 - spec_composer_height(wide, multiline)
}

pub open spec fn spec_border_cells(total_w: u16, total_h: u16, wide: bool, multiline: bool) -> int {
    if wide {
        (total_w as int) + 2 * spec_stream_rows_height(total_h, wide, multiline)
    } else {
        total_w as int
    }
}

pub open spec fn spec_cache_valid_on_sync(
    cached_width: u16,
    new_width: u16,
    cached_theme_id: u8,
    new_theme_id: u8,
    cached_sealed_len: usize,
    new_timeline_len: usize,
) -> bool {
    cached_width == new_width
        && cached_theme_id == new_theme_id
        && new_timeline_len >= cached_sealed_len
}

pub fn composer_height(wide: bool, multiline: bool) -> (h: u16)
    ensures
        h as int == spec_composer_height(wide, multiline),
        wide && multiline ==> h == 3u16,
        wide && !multiline ==> h == 2u16,
        !wide && multiline ==> h == 2u16,
        !wide && !multiline ==> h == 1u16,
        h >= 1u16 && h <= 3u16,
{
    if wide {
        if multiline { 3 } else { 2 }
    } else if multiline {
        2
    } else {
        1
    }
}

pub fn stream_rows_height(total_h: u16, wide: bool, multiline: bool) -> (sh: u16)
    requires
        total_h >= 6u16,
    ensures
        sh as int == spec_stream_rows_height(total_h, wide, multiline),
        total_h == 24u16 && !wide ==> (sh >= 19u16 && sh * 100 >= total_h * 60),
        total_h == 40u16 && wide ==> (sh >= 34u16 && sh * 100 >= total_h * 60),
{
    let ch = composer_height(wide, multiline);
    total_h - 3 - ch
}

pub fn border_cells_count(total_w: u16, total_h: u16, wide: bool, multiline: bool) -> (b: u32)
    requires
        total_h >= 6u16,
    ensures
        b as int == spec_border_cells(total_w, total_h, wide, multiline),
        !wide ==> b == total_w as u32,
        wide ==> b as int == (total_w as int) + 2 * spec_stream_rows_height(total_h, wide, multiline),
{
    if wide {
        let sh = stream_rows_height(total_h, wide, multiline) as u32;
        (total_w as u32) + 2 * sh
    } else {
        total_w as u32
    }
}

pub open spec fn spec_clamp_scroll_offset(
    total_visual_lines: usize,
    visible: usize,
    scroll_from_bottom: usize,
) -> (usize, usize) {
    let max_scroll = if total_visual_lines > visible {
        (total_visual_lines - visible) as usize
    } else {
        0usize
    };
    let clamped = if scroll_from_bottom > max_scroll {
        max_scroll
    } else {
        scroll_from_bottom
    };
    let offset = (max_scroll - clamped) as usize;
    let remaining = (total_visual_lines - offset) as usize;
    let take = if remaining < visible { remaining } else { visible };
    (offset, take)
}

pub fn clamp_scroll_offset(
    total_visual_lines: usize,
    visible: usize,
    scroll_from_bottom: usize,
) -> (offset_and_take: (usize, usize))
    ensures
        offset_and_take == spec_clamp_scroll_offset(total_visual_lines, visible, scroll_from_bottom),
        ({
            let (offset, take) = offset_and_take;
            &&& offset <= total_visual_lines
            &&& take <= visible
            &&& offset + take <= total_visual_lines
            &&& (total_visual_lines <= visible ==> (offset == 0 && take == total_visual_lines))
        }),
{
    let max_scroll = if total_visual_lines > visible {
        total_visual_lines - visible
    } else {
        0
    };
    let clamped = if scroll_from_bottom > max_scroll {
        max_scroll
    } else {
        scroll_from_bottom
    };
    let offset = max_scroll - clamped;
    let remaining = total_visual_lines - offset;
    let take = if remaining < visible {
        remaining
    } else {
        visible
    };
    (offset, take)
}

pub fn cache_valid_on_sync(
    cached_width: u16,
    new_width: u16,
    cached_theme_id: u8,
    new_theme_id: u8,
    cached_sealed_len: usize,
    new_timeline_len: usize,
) -> (reuse_prefix: bool)
    ensures
        cached_width != new_width ==> !reuse_prefix,
        cached_theme_id != new_theme_id ==> !reuse_prefix,
        new_timeline_len < cached_sealed_len ==> !reuse_prefix,
        reuse_prefix == (cached_width == new_width
            && cached_theme_id == new_theme_id
            && new_timeline_len >= cached_sealed_len),
{
    cached_width == new_width
        && cached_theme_id == new_theme_id
        && new_timeline_len >= cached_sealed_len
}

pub fn sealed_prefix_after_append(
    cached_sealed_len: usize,
    old_timeline_len: usize,
    appended_deltas: usize,
    width_same: bool,
    theme_same: bool,
) -> (retained_len: usize)
    requires
        cached_sealed_len <= old_timeline_len,
        old_timeline_len <= usize::MAX - appended_deltas,
    ensures
        width_same && theme_same ==> retained_len == cached_sealed_len,
        (!width_same || !theme_same) ==> retained_len == 0,
{
    let new_len = old_timeline_len + appended_deltas;
    if width_same && theme_same && new_len >= cached_sealed_len {
        cached_sealed_len
    } else {
        0
    }
}

pub fn sealed_prefix_after_shrink(
    cached_sealed_len: usize,
    new_timeline_len: usize,
) -> (retained_len: usize)
    ensures
        new_timeline_len < cached_sealed_len ==> retained_len == 0,
        new_timeline_len >= cached_sealed_len ==> retained_len == cached_sealed_len,
{
    if new_timeline_len < cached_sealed_len {
        0
    } else {
        cached_sealed_len
    }
}

pub fn total_sealed_rows_bound(archived_rows: usize, sealed_rows: usize, tail_rows: usize)
    -> (sum: usize)
    requires
        archived_rows <= usize::MAX - sealed_rows,
        archived_rows + sealed_rows <= usize::MAX - tail_rows,
    ensures
        sum == archived_rows + sealed_rows + tail_rows,
        sum >= archived_rows,
        sum >= sealed_rows,
{
    archived_rows + sealed_rows + tail_rows
}

proof fn lemma_border_ratio_80x24_under_15_pct(multiline: bool)
    ensures
        spec_border_cells(80, 24, false, multiline) == 80,
        80 * 100 < 1920 * 15,
        spec_stream_rows_height(24, false, multiline) >= 19,
        spec_stream_rows_height(24, false, multiline) * 100 >= 24 * 60,
{
}

proof fn lemma_border_ratio_120x40_under_15_pct(multiline: bool)
    ensures
        spec_border_cells(120, 40, true, multiline) <= 190,
        190 * 100 < 4800 * 15,
        spec_stream_rows_height(40, true, multiline) >= 34,
        spec_stream_rows_height(40, true, multiline) * 100 >= 40 * 60,
{
}

proof fn lemma_cache_monotone_on_width_theme_match(
    w: u16,
    t: u8,
    cached: usize,
    cur_len: usize,
)
    requires
        cached <= cur_len,
    ensures
        spec_cache_valid_on_sync(w, w, t, t, cached, cur_len),
        !spec_cache_valid_on_sync(w, w, t, (t ^ 1u8), cached, cur_len),
{
    assert(t != (t ^ 1u8)) by (bit_vector);
}

proof fn lemma_viewport_bounds_always_in_range(
    total: usize,
    visible: usize,
    scroll: usize,
)
    ensures
        spec_clamp_scroll_offset(total, visible, scroll).0
            + spec_clamp_scroll_offset(total, visible, scroll).1 <= total,
        total <= visible ==> spec_clamp_scroll_offset(total, visible, scroll).0 == 0,
{
}

} // verus!
