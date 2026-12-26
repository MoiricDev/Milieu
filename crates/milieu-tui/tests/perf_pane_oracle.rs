//! Room-1 verifier oracle for the optional TUI `Perf` inspector tab at `80×24` and `120×40`.

use hexcore_protocol::{EventPayload, EvidenceAdmission, SequencedEvent};
use milieu_tui::{InspectorTab, MilieuApp};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn make_perf_event(seq: u64, turn_id: u64) -> SequencedEvent {
    let summary = r#"{"turn_id":1,"profile":"tandem","provider":"fireworks","requested_tier":"flex","effective_tier":"standard","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"standard","tier":"standard","custody":"remote-serverless"}],"tokens":{"input":12000,"cached_read":9000,"uncached_input":3000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":75,"zone2_ctx_pct":10},"timing":{"wall_ms":4000,"tok_per_sec":200,"steps":2},"cost_uusd":2500,"pricing_known":true,"tools":{"calls":2,"errors":0,"payload_bytes":2048,"overhead_x10":34,"by_tool":[{"name":"web_verify_fact","calls":2,"errs":0,"ms":400,"bytes":2048}]},"pre_ground":{"local_hits":1,"web_queries":1,"saved_bytes":800}}"#;
    SequencedEvent {
        work_item_id: 1,
        seq,
        payload: EventPayload::EvidencePublished {
            turn_id,
            title: String::from("perf · turn"),
            summary: String::from(summary),
            artifact_ref: None,
            admission: EvidenceAdmission::Checked,
            exit: None,
        },
    }
}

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
fn tui_perf_tab_renders_economics_origin_and_tools_without_polluting_evidence() {
    let mut app = MilieuApp::new();
    app.apply_protocol_event(&make_perf_event(1, 1));
    assert!(
        app.evidence_items().is_empty(),
        "perf · turn must not pollute Evidence list"
    );
    app.select_inspector_tab(InspectorTab::Perf);
    assert_eq!(app.inspector_tab(), InspectorTab::Perf);

    for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("test backend");
        term.draw(|f| app.draw(f)).expect("draw");
        let text = buffer_text(&term);
        assert!(
            border_ratio(&text) < 0.15,
            "border overhead exceeded 15% at {w}x{h}: {:.2}%",
            border_ratio(&text) * 100.0
        );
        if w >= 120 {
            for needle in ["Perf", "75%", "fireworks", "flex", "deepseek", "web_verify"] {
                assert!(
                    text.contains(needle),
                    "missing `{needle}` at {w}x{h}:\n{text}"
                );
            }
        }
    }

    app.set_show_perf_tab(false);
    assert_eq!(
        app.inspector_tab(),
        InspectorTab::Trace,
        "hiding Perf tab while active must fall back to Trace"
    );
}

#[test]
fn tui_trace_models_shows_per_model_economics_and_toggles_with_m_key() {
    use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers};
    use milieu_tui::FocusPane;

    let mut app = MilieuApp::new();
    let summary = r#"{"turn_id":1,"profile":"tandem","provider":"fireworks","requested_tier":"flex","effective_tier":"flex","custody":"remote-serverless","reasoning_effort":"medium","lanes":[{"lane":"runner","model":"deepseek-v4p1-flash-1214","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":12000,"cached_read":9000,"output":800,"reasoning":500,"visible_output":300,"kv_hit_pct":75,"cost_uusd":2500,"wall_ms":4000},{"lane":"sidecar","model":"glm-5p3-flash","origin":"fireworks","requested_tier":"flex","effective_tier":"flex","tier":"flex","custody":"remote-serverless","input":400,"cached_read":0,"output":60,"reasoning":10,"visible_output":50,"kv_hit_pct":0,"cost_uusd":150,"wall_ms":400}],"tokens":{"input":12400,"cached_read":9000,"uncached_input":3400,"output":860,"reasoning":510,"visible_output":350,"kv_hit_pct":72,"zone2_ctx_pct":10},"timing":{"wall_ms":4400,"tok_per_sec":195,"steps":2},"cost_uusd":2650,"pricing_known":true,"tools":{"calls":0,"errors":0,"payload_bytes":0,"overhead_x10":1,"by_tool":[]},"pre_ground":{"local_hits":0,"web_queries":0,"saved_bytes":0}}"#;
    app.apply_protocol_event(&SequencedEvent {
        work_item_id: 1,
        seq: 1,
        payload: EventPayload::EvidencePublished {
            turn_id: 1,
            title: String::from("perf · turn"),
            summary: String::from(summary),
            artifact_ref: None,
            admission: EvidenceAdmission::Checked,
            exit: None,
        },
    });
    app.select_inspector_tab(InspectorTab::Trace);
    // Focus Inspector with Tab (Stream -> Inspector)
    app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
        KeyCode::Tab,
        KeyModifiers::NONE,
    )));
    assert_eq!(app.focus_pane(), FocusPane::Inspector);

    for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("test backend");
        term.draw(|f| app.draw(f)).expect("draw");
        let text = buffer_text(&term);
        assert!(
            border_ratio(&text) < 0.15,
            "border overhead exceeded 15% at {w}x{h}"
        );
        if w >= 120 {
            for needle in ["models [m] on", "deepseek", "glm-5p3", "75%", "$0.0025"] {
                assert!(
                    text.contains(needle),
                    "Trace missing `{needle}` at {w}x{h}:\n{text}"
                );
            }
        }
    }

    // Toggle off with 'm'
    app.handle_terminal_event(TermEvent::Key(KeyEvent::new(
        KeyCode::Char('m'),
        KeyModifiers::NONE,
    )));
    let mut term = Terminal::new(TestBackend::new(120, 40)).expect("test backend");
    term.draw(|f| app.draw(f)).expect("draw");
    let text = buffer_text(&term);
    assert!(
        text.contains("models [m] off"),
        "expected 'models [m] off' after toggle:\n{text}"
    );
    assert!(
        !text.contains("glm-5p3"),
        "model rows must be hidden when toggled off:\n{text}"
    );
}
