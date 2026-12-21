//! Verifier oracle for `milieu-visual` two-tier rendering and `graphlay` geometry.

use graph_ir::{
    Direction, GraphEdge, GraphGroup, GraphNode, LayerBand, LayerItem, MatrixCell, MetricChip,
    NodeStatus, SeqActor, SeqEvent, StepNode, VisualDocument, VisualSpec,
};
use milieu_visual::{
    GraphLayoutEngine, GraphlayEngine, build_turn_pipeline_visual, render_visual_html,
};

fn assert_csp_clean(html: &str) {
    assert!(!html.contains("<script"), "script tag leaked: {html}");
    assert!(!html.contains("style=\""), "inline style leaked: {html}");
    assert!(!html.contains("style='"), "inline style leaked: {html}");
    assert!(!html.contains("onerror="), "handler leaked: {html}");
    assert!(
        !html.contains('#') || !has_hex_color(html),
        "raw hex color leaked: {html}"
    );
}

fn has_hex_color(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'#' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
            let len = j - (i + 1);
            if matches!(len, 3 | 6 | 8) {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn assert_no_node_overlap(positioned: &milieu_visual::PositionedGraph) {
    for (i, a) in positioned.nodes.iter().enumerate() {
        for b in &positioned.nodes[i + 1..] {
            let x_ov = a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5;
            let y_ov = a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5;
            assert!(
                !(x_ov && y_ov),
                "nodes `{}` and `{}` overlap: ({:.1},{:.1},{:.1}x{:.1}) vs ({:.1},{:.1},{:.1}x{:.1})",
                a.id,
                b.id,
                a.x,
                a.y,
                a.w,
                a.h,
                b.x,
                b.y,
                b.w,
                b.h
            );
        }
    }
}

#[test]
fn renders_all_four_tier1_specs_csp_clean_and_accessible() {
    let pipe = VisualDocument {
        title: String::from("Turn Flow"),
        caption: Some(String::from("Live turn progression")),
        metrics: vec![MetricChip {
            label: String::from("steps"),
            value: String::from("3"),
            status: NodeStatus::Ok,
        }],
        spec: VisualSpec::Pipeline {
            steps: vec![
                StepNode {
                    id: String::from("p"),
                    label: String::from("Plan"),
                    subtitle: Some(String::from("Zone 1")),
                    status: NodeStatus::Ok,
                    detail: Some(String::from("Bounded plan step")),
                    file_ref: None,
                },
                StepNode {
                    id: String::from("e"),
                    label: String::from("Execute"),
                    subtitle: None,
                    status: NodeStatus::Active,
                    detail: None,
                    file_ref: Some(String::from("runtime.rs")),
                },
                StepNode {
                    id: String::from("v"),
                    label: String::from("Verify"),
                    subtitle: None,
                    status: NodeStatus::Planned,
                    detail: None,
                    file_ref: None,
                },
            ],
            direction: Some(Direction::LeftToRight),
        },
    };
    let pipe_html = render_visual_html(&pipe).expect("pipeline html");
    assert_csp_clean(&pipe_html);
    assert!(pipe_html.contains("vg-pipeline"));
    assert!(pipe_html.contains("data-vg-expand=\"1\""));
    assert!(!pipe_html.contains("data-vg-export-svg"));

    let layers = VisualDocument {
        title: String::from("Hexagonal Layers"),
        caption: None,
        metrics: Vec::new(),
        spec: VisualSpec::Layers {
            bands: vec![LayerBand {
                id: String::from("k"),
                label: String::from("Kernel"),
                subtitle: Some(String::from("no_std")),
                status: NodeStatus::Ok,
                items: vec![LayerItem {
                    id: String::from("ir"),
                    label: String::from("graph-ir"),
                    subtitle: None,
                    status: NodeStatus::Ok,
                    detail: None,
                    file_ref: None,
                }],
            }],
        },
    };
    let layers_html = render_visual_html(&layers).expect("layers html");
    assert_csp_clean(&layers_html);
    assert!(layers_html.contains("vg-layers"));

    let matrix = VisualDocument {
        title: String::from("Layout Options"),
        caption: None,
        metrics: Vec::new(),
        spec: VisualSpec::Matrix {
            rows: vec![String::from("graphlay")],
            cols: vec![String::from("License"), String::from("WASM")],
            cells: vec![MatrixCell {
                row: 0,
                col: 0,
                text: String::from("MIT/Apache-2.0"),
                status: NodeStatus::Ok,
                detail: Some(String::from("Permissive")),
            }],
        },
    };
    let matrix_html = render_visual_html(&matrix).expect("matrix html");
    assert_csp_clean(&matrix_html);
    assert!(matrix_html.contains("data-label=\"License\""));
    assert!(matrix_html.contains("data-label=\"WASM\""));

    let seq = VisualDocument {
        title: String::from("UDS Exchange"),
        caption: None,
        metrics: Vec::new(),
        spec: VisualSpec::Sequence {
            actors: vec![
                SeqActor {
                    id: String::from("ui"),
                    label: String::from("Milieu"),
                    subtitle: None,
                    status: NodeStatus::Active,
                },
                SeqActor {
                    id: String::from("rt"),
                    label: String::from("HexCore"),
                    subtitle: None,
                    status: NodeStatus::Ok,
                },
            ],
            events: vec![SeqEvent {
                from: String::from("ui"),
                to: String::from("rt"),
                label: String::from("SubmitPrompt"),
                note: Some(String::from("seq 1")),
                status: NodeStatus::Ok,
            }],
        },
    };
    let seq_html = render_visual_html(&seq).expect("seq html");
    assert_csp_clean(&seq_html);
    assert!(seq_html.contains("vg-seq"));
}

#[test]
fn graphlay_produces_non_overlapping_dag_and_cyclic_layouts_with_hulls() {
    let nodes = vec![
        GraphNode {
            id: String::from("n1"),
            label: String::from("Ingress"),
            subtitle: Some(String::from("Gateway")),
            status: NodeStatus::Ok,
            group: Some(String::from("g_ui")),
            detail: Some(String::from("HTTP/SSE")),
            file_ref: None,
        },
        GraphNode {
            id: String::from("n2"),
            label: String::from("Core Loop"),
            subtitle: Some(String::from("Sans-IO")),
            status: NodeStatus::Active,
            group: Some(String::from("g_rt")),
            detail: Some(String::from("Turn reducer")),
            file_ref: None,
        },
        GraphNode {
            id: String::from("n3"),
            label: String::from("Verifier"),
            subtitle: Some(String::from("Tier 0")),
            status: NodeStatus::Warn,
            group: Some(String::from("g_rt")),
            detail: Some(String::from("Retry on fail")),
            file_ref: None,
        },
    ];
    let edges = vec![
        GraphEdge {
            from: String::from("n1"),
            to: String::from("n2"),
            label: Some(String::from("UDS")),
            dashed: false,
            status: NodeStatus::Ok,
        },
        GraphEdge {
            from: String::from("n2"),
            to: String::from("n3"),
            label: Some(String::from("check")),
            dashed: false,
            status: NodeStatus::Active,
        },
        GraphEdge {
            from: String::from("n3"),
            to: String::from("n2"),
            label: Some(String::from("retry")),
            dashed: true,
            status: NodeStatus::Warn,
        },
    ];
    let groups = vec![
        GraphGroup {
            id: String::from("g_ui"),
            label: String::from("Milieu"),
            parent: None,
            status: NodeStatus::Ok,
        },
        GraphGroup {
            id: String::from("g_rt"),
            label: String::from("HexCore"),
            parent: None,
            status: NodeStatus::Active,
        },
    ];

    let lr = GraphlayEngine
        .layout(&nodes, &edges, &groups, Direction::LeftToRight)
        .expect("LR layout");
    let tb = GraphlayEngine
        .layout(&nodes, &edges, &groups, Direction::TopToBottom)
        .expect("TB layout");

    assert_no_node_overlap(&lr);
    assert_no_node_overlap(&tb);
    assert_eq!(lr.groups.len(), 2);
    assert!(lr.edges.iter().any(|e| e.reversed));

    let doc = VisualDocument {
        title: String::from("System Graph"),
        caption: None,
        metrics: Vec::new(),
        spec: VisualSpec::Graph {
            nodes,
            edges,
            groups,
            direction: Some(Direction::LeftToRight),
        },
    };
    let html = render_visual_html(&doc).expect("graph html");
    assert_csp_clean(&html);
    assert!(html.contains("vg-svg vg-lr"));
    assert!(html.contains("vg-svg vg-tb"));
    assert!(html.contains("data-vg-export-svg=\"1\""));
    assert!(html.contains("is-dashed"));
}

#[test]
fn escapes_xss_payloads_and_builds_runtime_pipeline() {
    let doc = VisualDocument {
        title: String::from("<script>alert(1)</script>"),
        caption: Some(String::from("\" onerror=\"alert(2)")),
        metrics: Vec::new(),
        spec: VisualSpec::Pipeline {
            steps: vec![StepNode {
                id: String::from("a"),
                label: String::from("<b>Bad</b>"),
                subtitle: None,
                status: NodeStatus::Err,
                detail: Some(String::from("x\" onmouseover=\"y")),
                file_ref: None,
            }],
            direction: None,
        },
    };
    let html = render_visual_html(&doc).expect("escaped html");
    assert!(!html.contains("<script>"));
    assert!(!html.contains("<b>Bad</b>"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(html.contains("&quot; onerror=&quot;"));

    let live = build_turn_pipeline_visual(
        "tandem",
        &[
            ("Route", "runner", NodeStatus::Ok),
            ("Tools", "2 calls", NodeStatus::Active),
        ],
    );
    let live_html = render_visual_html(&live).expect("live pipeline");
    assert!(live_html.contains("Turn · tandem"));
}
