//! Verifier oracle for `milieu-visual` two-tier rendering and ELK (`elkrs`) geometry.

use graph_ir::{
    Direction, GraphEdge, GraphGroup, GraphNode, LayerBand, LayerItem, MatrixCell, MetricChip,
    NodeStatus, SeqActor, SeqEvent, StepNode, VisualDocument, VisualSpec,
};
use milieu_visual::{ElkEngine, GraphLayoutEngine, build_turn_pipeline_visual, render_visual_html};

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

fn dist_to_box(pt: milieu_visual::PositionedPoint, n: &milieu_visual::PositionedNode) -> f64 {
    let dx = if pt.x < n.x {
        n.x - pt.x
    } else if pt.x > n.x + n.w {
        pt.x - (n.x + n.w)
    } else {
        0.0
    };
    let dy = if pt.y < n.y {
        n.y - pt.y
    } else if pt.y > n.y + n.h {
        pt.y - (n.y + n.h)
    } else {
        0.0
    };
    (dx * dx + dy * dy).sqrt()
}

fn assert_elk_geometry_invariants(g: &milieu_visual::PositionedGraph, nodes: &[GraphNode]) {
    assert_no_node_overlap(g);
    for (i, a) in g.groups.iter().enumerate() {
        for b in &g.groups[i + 1..] {
            let x_ov = a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5;
            let y_ov = a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5;
            assert!(
                !(x_ov && y_ov),
                "sibling groups `{}` and `{}` overlap in {:?}",
                a.id,
                b.id,
                g.direction
            );
        }
    }
    for n in nodes {
        let Some(gid) = n.group.as_deref() else {
            continue;
        };
        let pn = g
            .nodes
            .iter()
            .find(|x| x.id == n.id)
            .expect("positioned node");
        let pg = g
            .groups
            .iter()
            .find(|x| x.id == gid)
            .expect("positioned group");
        assert!(
            pn.x >= pg.x - 0.5
                && pn.x + pn.w <= pg.x + pg.w + 0.5
                && pn.y >= pg.y + 40.0 - 0.5
                && pn.y + pn.h <= pg.y + pg.h + 0.5,
            "node `{}` ({:.1},{:.1},{:.1}x{:.1}) escapes group `{}` body ({:.1},{:.1},{:.1}x{:.1}) in {:?}",
            pn.id,
            pn.x,
            pn.y,
            pn.w,
            pn.h,
            pg.id,
            pg.x,
            pg.y,
            pg.w,
            pg.h,
            g.direction
        );
    }
    for grp in &g.groups {
        let max_bottom = nodes
            .iter()
            .filter(|n| n.group.as_deref() == Some(grp.id.as_str()))
            .filter_map(|n| g.nodes.iter().find(|pn| pn.id == n.id))
            .map(|pn| pn.y + pn.h)
            .fold(f64::NEG_INFINITY, f64::max);
        if max_bottom.is_finite() {
            let bottom_gap = (grp.y + grp.h) - max_bottom;
            assert!(
                bottom_gap <= 48.0,
                "group `{}` has excessive bottom void {bottom_gap:.1}px in {:?}",
                grp.id,
                g.direction
            );
        }
    }
    for e in &g.edges {
        let src = g.nodes.iter().find(|x| x.id == e.from).expect("src node");
        let dst = g.nodes.iter().find(|x| x.id == e.to).expect("dst node");
        let p0 = *e.points.first().expect("edge start");
        let p1 = *e.points.last().expect("edge end");
        let d0 = dist_to_box(p0, src);
        let d1 = dist_to_box(p1, dst);
        assert!(
            d0 <= 2.5,
            "edge `{}->{}` start ({:.1},{:.1}) detached from src box by {d0:.2}px in {:?}",
            e.from,
            e.to,
            p0.x,
            p0.y,
            g.direction
        );
        assert!(
            d1 <= 2.5,
            "edge `{}->{}` end ({:.1},{:.1}) detached from dst box by {d1:.2}px in {:?}",
            e.from,
            e.to,
            p1.x,
            p1.y,
            g.direction
        );
        if !e.label_lines.is_empty()
            && let Some(a) = e.label_anchor
        {
            let lx0 = a.x - e.label_w / 2.0;
            let lx1 = a.x + e.label_w / 2.0;
            let ly0 = a.y - e.label_h / 2.0;
            let ly1 = a.y + e.label_h / 2.0;
            assert!(
                lx0 >= -0.5 && lx1 <= g.width + 0.5 && ly0 >= -0.5 && ly1 <= g.height + 0.5,
                "edge label `{:?}` outside canvas ({:.1}x{:.1}): anchor=({:.1},{:.1}) size=({:.1}x{:.1})",
                e.label,
                g.width,
                g.height,
                a.x,
                a.y,
                e.label_w,
                e.label_h
            );
            for grp in &g.groups {
                let x_ov = lx0 < grp.x + grp.w - 0.5 && grp.x < lx1 - 0.5;
                let y_ov = ly0 < grp.y + 24.0 - 0.5 && grp.y < ly1 - 0.5;
                assert!(
                    !(x_ov && y_ov),
                    "edge label `{:?}` overlaps header of group `{}` in {:?}",
                    e.label,
                    grp.id,
                    g.direction
                );
            }
        }
    }
}

#[test]
fn renders_all_four_conceptual_specs_csp_clean_and_accessible() {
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
    assert!(pipe_html.contains("vg-step-idx"));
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
fn elk_produces_non_overlapping_dag_and_cyclic_layouts_with_groups() {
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

    let lr = ElkEngine
        .layout(&nodes, &edges, &groups, Direction::LeftToRight)
        .expect("LR layout");
    let tb = ElkEngine
        .layout(&nodes, &edges, &groups, Direction::TopToBottom)
        .expect("TB layout");

    assert_elk_geometry_invariants(&lr, &nodes);
    assert_elk_geometry_invariants(&tb, &nodes);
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
    assert!(html.contains("markerUnits=\"userSpaceOnUse\""));
    assert!(html.contains("vg-grid-"));
    assert!(html.contains("vg-group-hdr-bg"));
    assert!(html.contains("vg-node-rail"));
    assert!(html.contains("vg-port-dot"));
    assert!(html.contains("data-vg-export-svg=\"1\""));
    assert!(html.contains("is-dashed"));
    // Structural SVG layering: inside EACH <svg>, ALL edges must render BEFORE group header labels.
    for svg in html.split("<svg ").skip(1) {
        let end = svg.find("</svg>").expect("svg close");
        let chunk = &svg[..end];
        let last_edge = chunk.rfind("<path class=\"vg-edge").expect("edge path");
        let first_hdr = chunk
            .find("<text class=\"vg-group-label")
            .expect("group label");
        assert!(
            last_edge < first_hdr,
            "SVG edges must paint before group header labels (last_edge={last_edge}, first_hdr={first_hdr})"
        );
    }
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

#[test]
fn dense_four_group_long_label_graph_stays_compact_and_unclipped() {
    let nodes = vec![
        GraphNode {
            id: String::from("text"),
            label: String::from("Your prompt"),
            subtitle: None,
            status: NodeStatus::Neutral,
            group: Some(String::from("in")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("frame"),
            label: String::from("Video / scene"),
            subtitle: None,
            status: NodeStatus::Neutral,
            group: Some(String::from("in")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("llm"),
            label: String::from("Reasoner — predicts next word"),
            subtitle: None,
            status: NodeStatus::Neutral,
            group: Some(String::from("text")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("out"),
            label: String::from("Exact text: code · JSON · quotes"),
            subtitle: None,
            status: NodeStatus::Ok,
            group: Some(String::from("text")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("wm"),
            label: String::from("World Model — predicts latent gist"),
            subtitle: None,
            status: NodeStatus::Neutral,
            group: Some(String::from("world")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("gist"),
            label: String::from("Numbers: \"that move goes somewhere good\""),
            subtitle: None,
            status: NodeStatus::Ok,
            group: Some(String::from("world")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("trap"),
            label: String::from("Collapse cheat: same gist every time"),
            subtitle: None,
            status: NodeStatus::Err,
            group: Some(String::from("trap")),
            detail: None,
            file_ref: None,
        },
        GraphNode {
            id: String::from("dec"),
            label: String::from("Add a text decoder → rebuilt core"),
            subtitle: None,
            status: NodeStatus::Warn,
            group: Some(String::from("trap")),
            detail: None,
            file_ref: None,
        },
    ];
    let edges = vec![
        GraphEdge {
            from: String::from("text"),
            to: String::from("llm"),
            label: None,
            dashed: false,
            status: NodeStatus::Neutral,
        },
        GraphEdge {
            from: String::from("llm"),
            to: String::from("out"),
            label: Some(String::from("exact tokens")),
            dashed: false,
            status: NodeStatus::Neutral,
        },
        GraphEdge {
            from: String::from("frame"),
            to: String::from("wm"),
            label: None,
            dashed: false,
            status: NodeStatus::Neutral,
        },
        GraphEdge {
            from: String::from("wm"),
            to: String::from("gist"),
            label: Some(String::from("no words come out")),
            dashed: false,
            status: NodeStatus::Neutral,
        },
        GraphEdge {
            from: String::from("wm"),
            to: String::from("trap"),
            label: Some(String::from("lazy path")),
            dashed: false,
            status: NodeStatus::Neutral,
        },
        GraphEdge {
            from: String::from("gist"),
            to: String::from("dec"),
            label: Some(String::from("can't answer \"write me code\"")),
            dashed: false,
            status: NodeStatus::Neutral,
        },
    ];
    let groups = vec![
        GraphGroup {
            id: String::from("in"),
            label: String::from("Input"),
            parent: None,
            status: NodeStatus::Neutral,
        },
        GraphGroup {
            id: String::from("text"),
            label: String::from("Text model"),
            parent: None,
            status: NodeStatus::Neutral,
        },
        GraphGroup {
            id: String::from("world"),
            label: String::from("World model"),
            parent: None,
            status: NodeStatus::Neutral,
        },
        GraphGroup {
            id: String::from("trap"),
            label: String::from("Why it cannot drop in"),
            parent: None,
            status: NodeStatus::Neutral,
        },
    ];

    let lr = ElkEngine
        .layout(&nodes, &edges, &groups, Direction::LeftToRight)
        .expect("LR dense layout");
    let tb = ElkEngine
        .layout(&nodes, &edges, &groups, Direction::TopToBottom)
        .expect("TB dense layout");

    assert_elk_geometry_invariants(&lr, &nodes);
    assert_elk_geometry_invariants(&tb, &nodes);
    assert!(
        tb.width <= 520.0,
        "TB width exploded past 520px: {:.1} (h={:.1})",
        tb.width,
        tb.height
    );
    assert!(
        lr.width <= 1150.0,
        "LR width exploded past 1150px: {:.1} (h={:.1})",
        lr.width,
        lr.height
    );
    let lr_ratio = lr.width / lr.height.max(1.0);
    assert!(
        lr_ratio <= 4.0,
        "LR aspect ratio too stretched: {lr_ratio:.2} ({:.1}x{:.1})",
        lr.width,
        lr.height
    );
    for g in [&lr, &tb] {
        for n in &g.nodes {
            assert!(
                !n.label_lines.is_empty(),
                "node `{}` missing wrapped lines",
                n.id
            );
            for line in &n.label_lines {
                let needed = line.chars().count() as f64 * 7.6 + 20.0;
                assert!(
                    needed <= n.w + 1.0,
                    "wrapped line `{line}` ({needed:.1}px) overflows node `{}` ({:.1}px)",
                    n.id,
                    n.w
                );
            }
        }
    }

    let doc = VisualDocument {
        title: String::from("World model comparison"),
        caption: Some(String::from("Latent prediction versus token generation.")),
        metrics: vec![
            MetricChip {
                label: String::from("Claim: solved"),
                value: String::from("unevidenced"),
                status: NodeStatus::Err,
            },
            MetricChip {
                label: String::from("Literature hits"),
                value: String::from("0 verified results"),
                status: NodeStatus::Warn,
            },
            MetricChip {
                label: String::from("Latency delta"),
                value: String::from("beats baseline on 10/11 tasks"),
                status: NodeStatus::Ok,
            },
        ],
        spec: VisualSpec::Graph {
            nodes,
            edges,
            groups,
            direction: Some(Direction::LeftToRight),
        },
    };
    let html = render_visual_html(&doc).expect("dense html");
    assert_csp_clean(&html);
    for needle in [
        "<tspan",
        "data-vg-w=\"",
        "data-vg-h=\"",
        "class=\"vg-metrics\"",
        "class=\"vg-graph-outline\"",
        "data-vg-toggle-view=\"1\"",
        "class=\"vg-group-hdr-bg\"",
        "class=\"vg-node-rail",
        "class=\"vg-port-dot",
        "markerUnits=\"userSpaceOnUse\"",
        " Q ",
    ] {
        assert!(html.contains(needle), "dense HTML missing `{needle}`");
    }
}
