//! Ratatui `TestBackend` verifier oracle for `milieu-tui` `graph-ir` visual rendering.

use graph_ir::{
    Direction, GraphEdge, GraphGroup, GraphNode, LayerBand, LayerItem, MatrixCell, NodeStatus,
    SeqActor, SeqEvent, StepNode, VisualDocument, VisualSpec, encode_document,
};
use milieu_tui::markdown::render_markdown;
use milieu_tui::theme::TuiTheme;
use milieu_tui::visual_render::render_visual_lines;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

fn sample_docs() -> Vec<VisualDocument> {
    vec![
        VisualDocument {
            title: String::from("Turn Flow"),
            caption: None,
            metrics: Vec::new(),
            spec: VisualSpec::Pipeline {
                steps: vec![
                    StepNode {
                        id: String::from("a"),
                        label: String::from("Plan"),
                        subtitle: Some(String::from("Z1")),
                        status: NodeStatus::Ok,
                        detail: None,
                        file_ref: None,
                    },
                    StepNode {
                        id: String::from("b"),
                        label: String::from("Verify"),
                        subtitle: None,
                        status: NodeStatus::Active,
                        detail: None,
                        file_ref: None,
                    },
                ],
                direction: Some(Direction::LeftToRight),
            },
        },
        VisualDocument {
            title: String::from("Rings"),
            caption: None,
            metrics: Vec::new(),
            spec: VisualSpec::Layers {
                bands: vec![LayerBand {
                    id: String::from("b1"),
                    label: String::from("Kernel"),
                    subtitle: None,
                    status: NodeStatus::Ok,
                    items: vec![LayerItem {
                        id: String::from("i1"),
                        label: String::from("graph-ir"),
                        subtitle: None,
                        status: NodeStatus::Ok,
                        detail: None,
                        file_ref: None,
                    }],
                }],
            },
        },
        VisualDocument {
            title: String::from("Compare"),
            caption: None,
            metrics: Vec::new(),
            spec: VisualSpec::Matrix {
                rows: vec![String::from("graphlay")],
                cols: vec![String::from("License"), String::from("Rust")],
                cells: vec![MatrixCell {
                    row: 0,
                    col: 0,
                    text: String::from("MIT"),
                    status: NodeStatus::Ok,
                    detail: None,
                }],
            },
        },
        VisualDocument {
            title: String::from("Protocol"),
            caption: None,
            metrics: Vec::new(),
            spec: VisualSpec::Sequence {
                actors: vec![
                    SeqActor {
                        id: String::from("u"),
                        label: String::from("Milieu"),
                        subtitle: None,
                        status: NodeStatus::Active,
                    },
                    SeqActor {
                        id: String::from("h"),
                        label: String::from("HexCore"),
                        subtitle: None,
                        status: NodeStatus::Ok,
                    },
                ],
                events: vec![SeqEvent {
                    from: String::from("u"),
                    to: String::from("h"),
                    label: String::from("Submit"),
                    note: None,
                    status: NodeStatus::Ok,
                }],
            },
        },
        VisualDocument {
            title: String::from("Topology"),
            caption: None,
            metrics: Vec::new(),
            spec: VisualSpec::Graph {
                nodes: vec![
                    GraphNode {
                        id: String::from("n1"),
                        label: String::from("Gateway"),
                        subtitle: None,
                        status: NodeStatus::Ok,
                        group: Some(String::from("g1")),
                        detail: None,
                        file_ref: None,
                    },
                    GraphNode {
                        id: String::from("n2"),
                        label: String::from("Runtime"),
                        subtitle: None,
                        status: NodeStatus::Active,
                        group: None,
                        detail: None,
                        file_ref: None,
                    },
                ],
                edges: vec![GraphEdge {
                    from: String::from("n1"),
                    to: String::from("n2"),
                    label: Some(String::from("UDS")),
                    dashed: false,
                    status: NodeStatus::Ok,
                }],
                groups: vec![GraphGroup {
                    id: String::from("g1"),
                    label: String::from("UI"),
                    parent: None,
                    status: NodeStatus::Ok,
                }],
                direction: None,
            },
        },
    ]
}

#[test]
fn tui_renders_all_visual_specs_within_budget_at_80x24_and_120x40() {
    let theme = TuiTheme::obsidian();
    for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
        let mut all_lines = Vec::new();
        for doc in sample_docs() {
            let lines = render_visual_lines(&doc, w, &theme);
            assert!(!lines.is_empty(), "empty render for {}", doc.title);
            for line in &lines {
                let lw: usize = line
                    .spans
                    .iter()
                    .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
                    .sum();
                assert!(
                    lw <= usize::from(w),
                    "line exceeds width {w}: {lw} cols in `{}`",
                    doc.title
                );
            }
            all_lines.extend(lines);
        }
        let backend = TestBackend::new(w, h);
        let mut term = Terminal::new(backend).expect("terminal");
        term.draw(|f| {
            f.render_widget(Paragraph::new(all_lines.clone()), f.area());
        })
        .expect("draw");
        let buf = term.backend().buffer();
        let mut border_cells = 0usize;
        let total = usize::from(w) * usize::from(h);
        for y in 0..h {
            for x in 0..w {
                let sym = buf[(x, y)].symbol();
                if matches!(sym, "─" | "│" | "┌" | "┐" | "└" | "┘" | "├" | "┤" | "┼")
                {
                    border_cells += 1;
                }
            }
        }
        assert!(
            border_cells * 100 / total < 15,
            "border overhead too high at {w}x{h}: {border_cells}/{total}"
        );
    }
}

#[test]
fn markdown_routes_visual_fences_through_tui_visual_renderer() {
    let theme = TuiTheme::obsidian();
    let doc = sample_docs().into_iter().next().expect("pipeline doc");
    let json = encode_document(&doc);
    let md = format!("Before\n\n```visual\n{json}\n```\n\nAfter");
    let lines = render_markdown(&md, 80, &theme);
    let joined: String = lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("Turn Flow"), "missing title: {joined}");
    assert!(joined.contains("Plan"), "missing step: {joined}");
    assert!(
        !joined.contains("\"spec\""),
        "raw JSON leaked into TUI: {joined}"
    );
}

#[test]
fn settled_emit_visual_tool_call_renders_card_without_raw_json() {
    let inner = r#"{"title":"Turn Lifecycle","spec":{"kind":"pipeline","direction":"lr","steps":[{"id":"i","label":"Ingress","status":"ok"},{"id":"v","label":"Verify","status":"active"}]}}"#;
    let outer = format!(
        "{{\"ok\":true,\"kind\":\"pipeline\",\"title\":\"Turn Lifecycle\",\"count\":2,\"visual_json\":{}}}",
        inner
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .chars()
            .fold(String::from("\""), |mut a, c| {
                a.push(c);
                a
            })
            + "\""
    );
    let mut app = milieu_tui::MilieuApp::new();
    let ev = hexcore_protocol::SequencedEvent {
        seq: 1,
        work_item_id: 1,
        payload: hexcore_protocol::EventPayload::ToolCallCard {
            turn_id: 1,
            call_id: String::from("tc-7"),
            tool_name: String::from("emit_visual"),
            args_preview: String::from("{}"),
            running: false,
            duration_ms: Some(2),
            output_preview: outer,
            truncated: None,
            exit_code: Some(0),
            stdout_sha256: None,
            diff_preview: None,
        },
    };
    app.apply_protocol_event(&ev);
    let backend = TestBackend::new(80, 24);
    let mut term = Terminal::new(backend).expect("terminal");
    term.draw(|f| app.draw(f)).expect("draw");
    let buf = term.backend().buffer();
    let screen: String = (0..24)
        .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        screen.contains("Turn Lifecycle"),
        "missing title:\n{screen}"
    );
    assert!(screen.contains("Ingress"), "missing step:\n{screen}");
    assert!(
        !screen.contains("visual_json"),
        "raw visual_json leaked:\n{screen}"
    );
}
