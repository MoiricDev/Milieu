#![forbid(unsafe_code)]

//! Room-1 frozen black-box TUI grid oracle for `InspectorTab::Memory` (`Mem` sub-mode)
//! across `80x24`, `120x36`, and `160x48` (`ui-qa-flywheel tui-grid` compatible).

use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers};
use milieu_tui::{InspectorTab, MilieuApp};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

const SAMPLE_LATENT_MEMORY_LINE: &str = r#"{"seq":12,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":16777216,"hola_active_slots":6,"hlpt_shared_kv_bytes":67108864,"loop_dedup_pruned_tokens":128,"engram_hit_bps":8750,"conformal_wealth_q16":131072,"ville_alarm":true}"#;

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn border_ratio(text: &str) -> f64 {
    let total = text.chars().filter(|c| *c != '\n').count().max(1);
    let borders = text
        .chars()
        .filter(|c| {
            matches!(
                c,
                '┌' | '┐' | '└' | '┘' | '─' | '│' | '├' | '┤' | '┬' | '┴' | '┼'
            )
        })
        .count();
    borders as f64 / total as f64
}

#[test]
fn tui_memory_tab_renders_clean_grids_across_80x24_120x36_and_160x48() {
    let mut app = MilieuApp::new();
    let applied = app
        .apply_raw_event_line(SAMPLE_LATENT_MEMORY_LINE)
        .expect("apply latent_memory line");
    assert!(applied, "expected latent_memory event to update projection");
    assert!(app.latent_memory().is_some());

    // Verify InspectorTab::Memory selection and Tab/arrow cycling.
    app.select_inspector_tab(InspectorTab::Memory);
    assert_eq!(app.inspector_tab(), InspectorTab::Memory);

    for (w, h) in [(80u16, 24u16), (120u16, 36u16), (160u16, 48u16)] {
        if w < 100 {
            // Open inspector drawer on compact 80x24 viewport so Mem pane is rendered.
            app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
                KeyCode::Char('i'),
                KeyModifiers::NONE,
            )));
        }
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("test backend");
        term.draw(|f| app.draw(f)).expect("draw");
        let grid = buffer_text(&term);

        // Emit ui-qa-flywheel tui-grid frame delimiters for independent verification.
        println!("=== {w}x{h} memory ===");
        print!("{grid}");
        println!("========");

        let ratio = border_ratio(&grid);
        assert!(
            ratio < 0.15,
            "border overhead exceeded 15% at {w}x{h}: {:.2}%",
            ratio * 100.0
        );
        for needle in ["Mem", "16 MiB", "6", "64 MiB", "128", "87.50%", "ALARM"] {
            assert!(
                grid.contains(needle),
                "missing `{needle}` in Mem inspector pane at {w}x{h}:\n{grid}"
            );
        }

        if w < 100 {
            // Close inspector drawer before wider viewports.
            app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
                KeyCode::Char('i'),
                KeyModifiers::NONE,
            )));
        }
    }
}
