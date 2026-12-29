#![forbid(unsafe_code)]

//! Room-1 frozen TUI grid oracle for `loop_kl_shift_q16` and `council_jsd_q16` in
//! `InspectorTab::Memory` (`Mem`) across `80x24`, `120x36`, and `160x48`
//! (`ui-qa-flywheel tui-grid` compatible).

use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers};
use milieu_tui::{InspectorTab, MilieuApp};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

const R101_LATENT_MEMORY_LINE: &str = r#"{"seq":18,"work_item_id":"1","type":"latent_memory","gdn_state_bytes":16777216,"hola_active_slots":6,"hlpt_shared_kv_bytes":67108864,"loop_dedup_pruned_tokens":128,"engram_hit_bps":8750,"conformal_wealth_q16":1310720,"ville_alarm":true,"loop_kl_shift_q16":16384,"council_jsd_q16":8192}"#;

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
fn tui_mem_inspector_renders_loop_kl_shift_and_council_jsd_across_80x24_120x36_160x48() {
    let mut app = MilieuApp::new();
    let applied = app
        .apply_raw_event_line(R101_LATENT_MEMORY_LINE)
        .expect("apply r101 latent_memory line");
    assert!(applied);

    let snap = app.latent_memory().expect("latent_memory projected");
    assert_eq!(snap.loop_kl_shift_q16, Some(16_384));
    assert_eq!(snap.council_jsd_q16, Some(8_192));

    app.select_inspector_tab(InspectorTab::Memory);
    assert_eq!(app.inspector_tab(), InspectorTab::Memory);

    for (w, h) in [(80u16, 24u16), (120u16, 36u16), (160u16, 48u16)] {
        if w < 100 {
            app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
                KeyCode::Char('i'),
                KeyModifiers::NONE,
            )));
        }
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("test backend");
        term.draw(|f| app.draw(f)).expect("draw");
        let grid = buffer_text(&term);

        println!("=== {w}x{h} memory ===");
        print!("{grid}");
        println!("========");

        let ratio = border_ratio(&grid);
        assert!(
            ratio < 0.15,
            "border overhead exceeded 15% at {w}x{h}: {:.2}%",
            ratio * 100.0
        );
        for needle in [
            "Mem",
            "16 MiB",
            "6 slots",
            "64 MiB",
            "128 tok",
            "87.50%",
            "kl_shf",
            "0.2500 (16384)",
            "c_jsd",
            "0.1250 (8192)",
            "20.00x",
            "ALARM",
        ] {
            assert!(
                grid.contains(needle),
                "missing `{needle}` in Mem inspector pane at {w}x{h}:\n{grid}"
            );
        }

        if w < 100 {
            app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
                KeyCode::Char('i'),
                KeyModifiers::NONE,
            )));
        }
    }
}
