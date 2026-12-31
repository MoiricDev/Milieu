#![forbid(unsafe_code)]

//! Room-1 failing-first oracle for sealed-entry stream line memoization (`milieu-tui`).
//!
//! Asserts `MilieuApp::stream_cache_stats(&self) -> (usize, u64, u64)`:
//! - `(sealed_cached_count, cache_hits, cache_rebuilds)`
//! - 60-turn (> 100k char) transcript caches all sealed entries after initial render
//! - 50 consecutive streaming `TextDelta` frames cause 0 sealed-entry rebuilds
//! - 20 scroll motions cause 0 sealed-entry rebuilds
//! - `ToolCall.expanded` toggle invalidates cache cleanly
//! - `Retract` removes retracted text cleanly
//! - Dark and Warm-Light `TestBackend` cell grids share identical text layout
//! - Bounded wall time for 50 streaming + 50 scroll renders

use std::time::{Duration, Instant};

use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers};
use hexcore_protocol::{
    EventPayload, ResponseResult, SequencedEvent, TurnDoneStatus, TurnLifecycleStatus,
    TurnStopReason, VisibleRecord, VisibleRecordKind,
};
use milieu_core::StreamProjection;
use milieu_tui::{MilieuApp, ThemeMode};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;

fn ev(seq: u64, payload: EventPayload) -> SequencedEvent {
    SequencedEvent {
        seq,
        work_item_id: 1,
        payload,
    }
}

fn buffer_text(term: &Terminal<TestBackend>) -> String {
    let buf = term.backend().buffer();
    let mut out = String::with_capacity((buf.area.width as usize + 1) * buf.area.height as usize);
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn populate_large_transcript(app: &mut MilieuApp) -> u64 {
    let mut seq = 1u64;
    let body = "Deterministic sealed transcript paragraph with Markdown **bold**, `code`, and table context. ".repeat(20);
    assert!(body.len() > 1700);
    for turn in 1..=60u64 {
        app.apply_protocol_event(&ev(seq, EventPayload::TurnStarted { turn_id: turn }));
        seq += 1;
        app.apply_protocol_event(&ev(
            seq,
            EventPayload::TextDelta {
                turn_id: turn,
                delta: format!("Turn {turn}: {body}"),
            },
        ));
        seq += 1;
        if turn == 30 {
            app.apply_protocol_event(&ev(
                seq,
                EventPayload::ToolCallCard {
                    turn_id: turn,
                    running: false,
                    call_id: String::from("tc-30"),
                    tool_name: String::from("read_file"),
                    args_preview: String::from("src/lib.rs"),
                    exit_code: Some(0),
                    duration_ms: Some(12),
                    stdout_sha256: None,
                    diff_preview: None,
                    output_preview: String::from("fn main() {}\nline-two"),
                    truncated: None,
                },
            ));
            seq += 1;
        }
        app.apply_protocol_event(&ev(
            seq,
            EventPayload::TurnDone {
                turn_id: turn,
                success: true,
                stop_reason: TurnStopReason::Completed,
                pending_soft_interrupts: 0,
                status: TurnDoneStatus::Sealed,
            },
        ));
        seq += 1;
    }
    seq
}

#[test]
fn tui_sealed_stream_memo_zero_rebuilds_on_deltas_and_scrolls() {
    let mut app = MilieuApp::new();
    let mut seq = populate_large_transcript(&mut app);

    let mut term_120 = Terminal::new(TestBackend::new(120, 40)).expect("term 120");
    term_120.draw(|f| app.draw(f)).expect("initial draw 120");

    let (sealed_count, hits_0, rebuilds_0) = app.stream_cache_stats();
    assert!(
        sealed_count >= 60,
        "expected >= 60 cached sealed entries, got {sealed_count}"
    );
    let _ = hits_0;

    // 50 consecutive streaming TextDelta frames on active turn 61.
    app.apply_protocol_event(&ev(seq, EventPayload::TurnStarted { turn_id: 61 }));
    seq += 1;
    let start_stream = Instant::now();
    let mut prev_hits = app.stream_cache_stats().1;
    for i in 0..50u64 {
        app.apply_protocol_event(&ev(
            seq,
            EventPayload::TextDelta {
                turn_id: 61,
                delta: format!("tok{i} "),
            },
        ));
        seq += 1;
        term_120.draw(|f| app.draw(f)).expect("stream draw");
        let (_, hits, rebuilds) = app.stream_cache_stats();
        assert_eq!(
            rebuilds, rebuilds_0,
            "sealed-entry rebuild occurred on streaming delta {i}"
        );
        assert!(
            hits > prev_hits,
            "cache hits must strictly grow on delta {i}: {hits} <= {prev_hits}"
        );
        prev_hits = hits;
    }
    let stream_elapsed = start_stream.elapsed();

    // 20 scroll motions via PageUp/PageDown cause zero sealed-entry rebuilds and move scroll_from_bottom.
    let start_scroll = Instant::now();
    let mut saw_scrolled = false;
    for i in 0..20usize {
        let code = if i < 10 {
            KeyCode::PageUp
        } else {
            KeyCode::PageDown
        };
        app.handle_terminal_event(TermEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)));
        if i < 10 && app.scroll_from_bottom() > 0 {
            saw_scrolled = true;
        }
        term_120.draw(|f| app.draw(f)).expect("scroll draw");
        let (_, _, rebuilds) = app.stream_cache_stats();
        assert_eq!(
            rebuilds, rebuilds_0,
            "sealed-entry rebuild occurred on scroll motion {i}"
        );
    }
    assert!(
        saw_scrolled,
        "PageUp must move app.scroll_from_bottom() > 0 during scrolling"
    );
    // 30 extra scroll redraws to hit 50 streaming + 50 scroll budget check.
    for _ in 0..30usize {
        term_120.draw(|f| app.draw(f)).expect("extra scroll draw");
    }
    let total_elapsed = stream_elapsed + start_scroll.elapsed();
    // Unoptimized debug builds repaint full Ratatui cell grids on PageUp/PageDown (~2.6 ms/frame);
    // 400 ms still fails fast on any O(N^2) uncached re-layout regression.
    assert!(
        total_elapsed < Duration::from_millis(400),
        "memoized 50 streaming + 50 scroll renders exceeded 400 ms: {total_elapsed:?}"
    );

    // Retract removes retracted tokens cleanly without corrupting sealed cache.
    let retract_to = seq - 25;
    app.apply_protocol_event(&ev(
        seq,
        EventPayload::Retract {
            turn_id: 61,
            to_seq: retract_to,
        },
    ));
    term_120.draw(|f| app.draw(f)).expect("retract draw");
    assert_eq!(
        app.stream_cache_stats().2,
        rebuilds_0,
        "retracting provisional tail must not invalidate or rebuild sealed prefix"
    );
    let retracted_text = buffer_text(&term_120);
    assert!(
        !retracted_text.contains("tok49"),
        "retracted token tok49 must not remain visible"
    );
    assert!(
        retracted_text.contains("tok0"),
        "retained token tok0 must survive retract:\n{retracted_text}"
    );

    // Toggling ToolCall.expanded invalidates sealed cache and displays tool output preview.
    app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
        KeyCode::Char('o'),
        KeyModifiers::NONE,
    )));
    term_120.draw(|f| app.draw(f)).expect("toggle tool expand");
    let (_, _, rebuilds_after_toggle) = app.stream_cache_stats();
    assert!(
        rebuilds_after_toggle > rebuilds_0,
        "toggling ToolCall.expanded must invalidate sealed cache"
    );
    // Scroll upward via PageUp until turn 30's expanded tool card enters the viewport.
    let mut saw_expanded_preview = buffer_text(&term_120).contains("line-two");
    for _ in 0..200usize {
        if saw_expanded_preview {
            break;
        }
        app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
            KeyCode::PageUp,
            KeyModifiers::NONE,
        )));
        term_120.draw(|f| app.draw(f)).expect("scroll to tool card");
        if buffer_text(&term_120).contains("line-two") {
            saw_expanded_preview = true;
        }
    }
    let expanded_text = buffer_text(&term_120);
    assert!(
        saw_expanded_preview,
        "expanding ToolCall via 'o' must render 'line-two' preview when scrolled into view:\n{expanded_text}"
    );

    // Dark vs Warm-Light TestBackend cell text equivalence.
    let dark_text = buffer_text(&term_120);
    app.set_theme_mode(ThemeMode::WarmLight);
    term_120.draw(|f| app.draw(f)).expect("warm-light draw");
    let light_text = buffer_text(&term_120);
    let (_, _, rebuilds_after_theme) = app.stream_cache_stats();
    assert!(
        rebuilds_after_theme > rebuilds_after_toggle,
        "changing theme_mode must invalidate sealed cache"
    );
    assert_eq!(
        dark_text.lines().skip(1).collect::<Vec<_>>(),
        light_text.lines().skip(1).collect::<Vec<_>>(),
        "stream body text layout must match identically between Dark and Warm-Light"
    );

    // 80x24 width change invalidates cleanly.
    let mut term_80 = Terminal::new(TestBackend::new(80, 24)).expect("term 80");
    term_80.draw(|f| app.draw(f)).expect("draw 80");
    let (_, _, rebuilds_after_resize) = app.stream_cache_stats();
    assert!(
        rebuilds_after_resize > rebuilds_after_theme,
        "changing viewport width must invalidate sealed cache"
    );
}

fn row_has_bold(term: &Terminal<TestBackend>, needle: &str) -> bool {
    let buf = term.backend().buffer();
    for y in 0..buf.area.height {
        let mut row_text = String::with_capacity(buf.area.width as usize);
        let mut col_starts = Vec::with_capacity(buf.area.width as usize);
        for x in 0..buf.area.width {
            col_starts.push(row_text.len());
            row_text.push_str(buf[(x, y)].symbol());
        }
        if let Some(pos) = row_text.find(needle) {
            let end = pos + needle.len();
            return col_starts.iter().enumerate().any(|(x, &start)| {
                start >= pos && start < end && buf[(x as u16, y)].modifier.contains(Modifier::BOLD)
            });
        }
    }
    false
}

#[test]
fn tui_reasoning_coalesce_compaction_focus_and_tall_tail_scroll_invariants() {
    // 1. Reasoning/text delta coalescing, turn-ID separation, and post-seal separation.
    let mut app = MilieuApp::new();
    assert!(!app.ui_state().is_provisional);
    let mut seq = 1u64;
    for payload in [
        EventPayload::ReasoningDelta {
            turn_id: 1,
            delta: String::from("thinkA "),
        },
        EventPayload::ReasoningDelta {
            turn_id: 1,
            delta: String::from("thinkB"),
        },
        EventPayload::ReasoningDelta {
            turn_id: 2,
            delta: String::from("thinkTurn2"),
        },
        EventPayload::TextDelta {
            turn_id: 2,
            delta: String::from("ansA "),
        },
        EventPayload::TextDelta {
            turn_id: 2,
            delta: String::from("ansB"),
        },
        EventPayload::TextDelta {
            turn_id: 3,
            delta: String::from("ansTurn3"),
        },
    ] {
        app.apply_protocol_event(&ev(seq, payload));
        if seq == 1 {
            assert!(app.ui_state().is_provisional);
        }
        seq += 1;
    }
    let mut term = Terminal::new(TestBackend::new(120, 35)).expect("term 120x35");
    term.draw(|f| app.draw(f)).expect("coalesce draw");
    let text = buffer_text(&term);
    assert!(text.contains("thinkA thinkB"), "reasoning must coalesce");
    assert!(
        text.contains("thinkTurn2") && !text.contains("thinkBthinkTurn2"),
        "distinct reasoning turn_ids must stay separate"
    );
    assert!(text.contains("ansA ansB"), "text deltas must coalesce");
    assert!(
        text.contains("ansTurn3") && !text.contains("ansBansTurn3"),
        "distinct assistant turn_ids must stay separate"
    );

    app.apply_protocol_event(&ev(
        seq,
        EventPayload::TurnDone {
            turn_id: 3,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    ));
    seq += 1;
    assert!(!app.ui_state().is_provisional);
    app.apply_protocol_event(&ev(
        seq,
        EventPayload::ReasoningDelta {
            turn_id: 2,
            delta: String::from("postSealR"),
        },
    ));
    seq += 1;
    app.apply_protocol_event(&ev(
        seq,
        EventPayload::TextDelta {
            turn_id: 3,
            delta: String::from("postSealT"),
        },
    ));
    seq += 1;
    term.draw(|f| app.draw(f)).expect("post-seal draw");
    let post_seal = buffer_text(&term);
    assert!(!post_seal.contains("thinkTurn2postSealR"));
    assert!(!post_seal.contains("ansTurn3postSealT"));

    // 2. Partial retract preserves surviving provisional reasoning.
    app.apply_protocol_event(&ev(seq, EventPayload::TurnStarted { turn_id: 4 }));
    seq += 1;
    let r_seq = seq;
    app.apply_protocol_event(&ev(
        r_seq,
        EventPayload::ReasoningDelta {
            turn_id: 4,
            delta: String::from("keepReason4"),
        },
    ));
    app.apply_protocol_event(&ev(
        r_seq + 1,
        EventPayload::TextDelta {
            turn_id: 4,
            delta: String::from("dropText4"),
        },
    ));
    app.apply_protocol_event(&ev(
        r_seq + 2,
        EventPayload::Retract {
            turn_id: 4,
            to_seq: r_seq,
        },
    ));
    term.draw(|f| app.draw(f)).expect("partial retract draw");
    let after_ret = buffer_text(&term);
    assert!(after_ret.contains("keepReason4") && !after_ret.contains("dropText4"));

    // 3. Compaction summary blank-header fallback, dedup, and total_arch > 1 focus bolding.
    let mut arch_app = MilieuApp::new();
    let mut proj1 = StreamProjection::new();
    proj1
        .apply_snapshot_response(&ResponseResult::Snapshot {
            snapshot_seq: 10,
            stream_epoch: String::from("ep-arch"),
            work_item_id: 1,
            turn_status: TurnLifecycleStatus::Idle,
            active_head: None,
            visible_records: vec![VisibleRecord {
                id: 1,
                seq: 1,
                parent_id: None,
                turn_id: Some(1),
                payload: VisibleRecordKind::CompactionSummary {
                    summary_text: String::from("   \nBody after blank header"),
                    covered_through_event: 1,
                },
            }],
            in_flight: None,
            parked: None,
        })
        .expect("snapshot 1");
    arch_app.apply_snapshot_projection(proj1);
    assert_eq!(arch_app.ui_state().archived_blocks.len(), 1);
    assert_eq!(
        arch_app.ui_state().archived_blocks[0].summary,
        "Compacted context summary"
    );
    let mut arch_term = Terminal::new(TestBackend::new(120, 30)).expect("arch term");
    arch_term.draw(|f| arch_app.draw(f)).expect("arch draw 1");
    assert!(
        !row_has_bold(&arch_term, "Archived #1"),
        "single archived block must not bold focus"
    );

    let mut proj2 = StreamProjection::new();
    proj2
        .apply_snapshot_response(&ResponseResult::Snapshot {
            snapshot_seq: 20,
            stream_epoch: String::from("ep-arch"),
            work_item_id: 1,
            turn_status: TurnLifecycleStatus::Idle,
            active_head: None,
            visible_records: vec![
                VisibleRecord {
                    id: 1,
                    seq: 1,
                    parent_id: None,
                    turn_id: Some(1),
                    payload: VisibleRecordKind::CompactionSummary {
                        summary_text: String::from("   \nBody after blank header"),
                        covered_through_event: 1,
                    },
                },
                VisibleRecord {
                    id: 2,
                    seq: 2,
                    parent_id: None,
                    turn_id: Some(2),
                    payload: VisibleRecordKind::CompactionSummary {
                        summary_text: String::from("Explicit Header\nSecond body"),
                        covered_through_event: 2,
                    },
                },
            ],
            in_flight: None,
            parked: None,
        })
        .expect("snapshot 2");
    arch_app.apply_snapshot_projection(proj2);
    assert_eq!(arch_app.ui_state().archived_blocks.len(), 2);
    assert_eq!(
        arch_app.ui_state().archived_blocks[1].summary,
        "Explicit Header"
    );
    arch_term.draw(|f| arch_app.draw(f)).expect("arch draw 2");
    assert!(
        !row_has_bold(&arch_term, "Archived #1"),
        "unfocused archived block must not be bold"
    );
    assert!(
        row_has_bold(&arch_term, "Archived #2"),
        "focused archived block must be bold when total_arch > 1"
    );

    // 4. Tall provisional tail scroll bound (stream_max_scroll includes tail rows).
    let mut tail_app = MilieuApp::new();
    tail_app.apply_protocol_event(&ev(1, EventPayload::TurnStarted { turn_id: 1 }));
    tail_app.apply_protocol_event(&ev(
        2,
        EventPayload::TextDelta {
            turn_id: 1,
            delta: String::from("short sealed"),
        },
    ));
    tail_app.apply_protocol_event(&ev(
        3,
        EventPayload::TurnDone {
            turn_id: 1,
            success: true,
            stop_reason: TurnStopReason::Completed,
            pending_soft_interrupts: 0,
            status: TurnDoneStatus::Sealed,
        },
    ));
    tail_app.apply_protocol_event(&ev(4, EventPayload::TurnStarted { turn_id: 2 }));
    let tall = (0..40)
        .map(|i| format!("tail_row_{i:02}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    tail_app.apply_protocol_event(&ev(
        5,
        EventPayload::TextDelta {
            turn_id: 2,
            delta: tall,
        },
    ));
    let mut tail_term = Terminal::new(TestBackend::new(80, 24)).expect("tail term");
    tail_term.draw(|f| tail_app.draw(f)).expect("tail draw 1");
    tail_app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
        KeyCode::PageUp,
        KeyModifiers::NONE,
    )));
    tail_term.draw(|f| tail_app.draw(f)).expect("tail draw 2");
    assert!(
        tail_app.scroll_from_bottom() > 0,
        "PageUp must scroll over a tall provisional tail"
    );
}
