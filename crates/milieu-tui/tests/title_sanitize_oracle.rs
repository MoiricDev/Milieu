#![forbid(unsafe_code)]

//! Room-1 Frozen-Proof verifier oracle ensuring TUI session snapshot titles strip
//! `[SUGGESTED_WEB_QUERIES]`, `[PRE_GROUNDED_LOCAL_CANON]`, `[PRE_GROUNDED_EVIDENCE]`,
//! and `[Prior Session Handoff]` preambles across `80×24` and `120×40` layouts.

use hexcore_protocol::{ResponseResult, TurnLifecycleStatus, VisibleRecord, VisibleRecordKind};
use milieu_core::StreamProjection;
use milieu_tui::{MilieuApp, WorkItemView};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

const STREAM_EPOCH: &str = "0123456789abcdef0123456789abcdef";
const BANNED_PREAMBLES: &[&str] = &[
    "[SUGGESTED_WEB_QUERIES]",
    "[PRE_GROUNDED_LOCAL_CANON]",
    "[PRE_GROUNDED_EVIDENCE]",
    "[Prior Session Handoff]",
];

fn snapshot_with_first_user_message(wid: u128, content: &str) -> StreamProjection {
    let mut proj = StreamProjection::new();
    proj.on_hello(STREAM_EPOCH, wid);
    proj.apply_snapshot_response(&ResponseResult::Snapshot {
        snapshot_seq: 3,
        stream_epoch: String::from(STREAM_EPOCH),
        work_item_id: wid,
        turn_status: TurnLifecycleStatus::Sealed,
        active_head: None,
        visible_records: vec![VisibleRecord {
            id: 1,
            seq: 1,
            parent_id: None,
            turn_id: Some(1),
            payload: VisibleRecordKind::UserMessage {
                content: String::from(content),
            },
        }],
        in_flight: None,
        parked: None,
    })
    .expect("apply snapshot projection");
    proj
}

struct RenderedFrame {
    full: String,
    top_bar: String,
    sessions_rail: String,
    border_ratio: f64,
}

fn render_frame(app: &MilieuApp, width: u16, height: u16) -> RenderedFrame {
    let mut term = Terminal::new(TestBackend::new(width, height)).expect("test backend");
    term.draw(|frame| app.draw(frame)).expect("draw frame");
    let buf = term.backend().buffer();
    let mut full = String::new();
    let mut top_bar = String::new();
    let mut sessions_rail = String::new();
    let mut borders = 0usize;
    let total = (usize::from(width) * usize::from(height)).max(1);

    for y in 0..height {
        for x in 0..width {
            let sym = buf[(x, y)].symbol();
            if matches!(
                sym,
                "┌" | "┐" | "└" | "┘" | "─" | "│" | "├" | "┤" | "┬" | "┴" | "┼"
            ) {
                borders += 1;
            }
            full.push_str(sym);
            if y == 0 {
                top_bar.push_str(sym);
            }
            if width >= 100 && y >= 1 && y + 3 < height && x < 22 {
                sessions_rail.push_str(sym);
            }
        }
        full.push('\n');
        if width >= 100 && y >= 1 && y + 3 < height {
            sessions_rail.push('\n');
        }
    }

    RenderedFrame {
        full,
        top_bar,
        sessions_rail,
        border_ratio: borders as f64 / total as f64,
    }
}

fn assert_title_surface_clean(app: &mut MilieuApp, expected_short: &str, expected_runs: &str) {
    let f80 = render_frame(app, 80, 24);
    assert!(
        f80.border_ratio < 0.15,
        "80x24 border ratio {:.4} exceeded 15%",
        f80.border_ratio
    );
    let f120 = render_frame(app, 120, 40);
    assert!(
        f120.border_ratio < 0.15,
        "120x40 border ratio {:.4} exceeded 15%",
        f120.border_ratio
    );

    let title_surfaces = format!("{}\n{}", f120.sessions_rail, f120.top_bar);
    for banned in BANNED_PREAMBLES {
        assert!(
            !title_surfaces.contains(banned),
            "TUI title surface leaked preamble `{banned}`:\n{title_surfaces}"
        );
    }
    assert!(
        title_surfaces
            .to_ascii_lowercase()
            .contains(&expected_short.to_ascii_lowercase()),
        "expected sanitized snapshot title `{expected_short}` in TUI title surface:\n{title_surfaces}"
    );

    app.open_runs_view();
    let runs120 = render_frame(app, 120, 40);
    for banned in BANNED_PREAMBLES {
        assert!(
            !runs120.full.contains(banned),
            "TUI Runs view leaked preamble `{banned}`:\n{}",
            runs120.full
        );
    }
    assert!(
        runs120
            .full
            .to_ascii_lowercase()
            .contains(&expected_runs.to_ascii_lowercase()),
        "expected sanitized snapshot title `{expected_runs}` in TUI Runs view:\n{}",
        runs120.full
    );
}

#[test]
fn tui_session_snapshot_title_strips_each_grounding_and_handoff_preamble() {
    let cases = [
        (
            "[SUGGESTED_WEB_QUERIES]\n- blood programming language\n- blood algebraic effects\n\nWhats this new blood programming language about?",
            "whats this new",
            "whats this new blood",
        ),
        (
            "[PRE_GROUNDED_LOCAL_CANON]\n- hexcore (canon): headless session runtime\n\nExplain how warrant digests work",
            "explain how",
            "explain how warrant",
        ),
        (
            "[PRE_GROUNDED_EVIDENCE]\n### rust 2024 edition\n{\"snippet\":\"edition 2024\"}\n\nSummarize edition 2024 changes",
            "summarize",
            "summarize edition 2024",
        ),
        (
            "[Prior Session Handoff]\n## Current Target\nShip TUI.\n\n## Completed Since Last Session\nAdded bridge.\n\nFix wrapped stream scroll clamp",
            "fix wrapped",
            "fix wrapped stream",
        ),
    ];

    for (raw_content, expected_short, expected_runs) in cases {
        let mut app = MilieuApp::new();
        app.set_work_items(vec![WorkItemView {
            work_item_id: String::from("1"),
            name: String::from("default"),
            model_id: String::from("tandem"),
            active: true,
            turn_status: String::from("sealed"),
        }]);
        app.apply_snapshot_projection(snapshot_with_first_user_message(1, raw_content));
        assert_title_surface_clean(&mut app, expected_short, expected_runs);
    }
}

#[test]
fn tui_session_snapshot_title_strips_stacked_preambles_across_sync_orders() {
    let stacked = "\
[Prior Session Handoff]
## Current Target
Audit visual layout.

## Completed Since Last Session
Wired UDS bridge.

[PRE_GROUNDED_LOCAL_CANON]
- milieu-visual (canon): renders visual graph diagrams

[PRE_GROUNDED_EVIDENCE]
### blood programming language
{\"snippet\":\"effect-tracked systems language\"}

[SUGGESTED_WEB_QUERIES]
- blood programming language overview
- blood language syntax

Whats this new blood programming language about?";

    // Order B (`SwitchSession` in `bridge_driver.rs`): `SnapshotSynced` before `Sessions`.
    let mut app = MilieuApp::new();
    app.apply_snapshot_projection(snapshot_with_first_user_message(7, stacked));
    app.set_work_items(vec![WorkItemView {
        work_item_id: String::from("7"),
        name: String::from("session-1766789012"),
        model_id: String::from("sovereign"),
        active: true,
        turn_status: String::from("sealed"),
    }]);
    assert_title_surface_clean(&mut app, "whats this new", "whats this new blood");
}

#[test]
fn tui_disambiguated_timestamp_slug_is_replaced_while_named_slug_is_preserved() {
    let mut app_gen = MilieuApp::new();
    app_gen.set_work_items(vec![WorkItemView {
        work_item_id: String::from("8"),
        name: String::from("session-080318-1"),
        model_id: String::from("tandem"),
        active: true,
        turn_status: String::from("sealed"),
    }]);
    app_gen.apply_snapshot_projection(snapshot_with_first_user_message(
        8,
        "Audit startup profile routing",
    ));
    assert_title_surface_clean(&mut app_gen, "audit startup", "audit startup profile");

    let mut app_named = MilieuApp::new();
    app_named.set_work_items(vec![WorkItemView {
        work_item_id: String::from("9"),
        name: String::from("session-fix-router"),
        model_id: String::from("tandem"),
        active: true,
        turn_status: String::from("sealed"),
    }]);
    app_named.apply_snapshot_projection(snapshot_with_first_user_message(
        9,
        "Audit startup profile routing",
    ));
    assert_title_surface_clean(&mut app_named, "session-fix-router", "session-fix-router");
}
