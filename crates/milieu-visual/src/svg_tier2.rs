//! CSP-safe dual-orientation (`LR`/`TB`) token-classed SVG and outline renderer for Tier-2 `Graph`.

use alloc::format;
use alloc::string::String;

use graph_ir::{Direction, GraphEdge, GraphGroup, GraphNode};

use crate::elk_config::GROUP_HEADER_HEIGHT;
use crate::graph_outline::push_graph_outline_html;
use crate::layout::{PositionedEdge, PositionedGraph, PositionedNode, push_escaped, status_slug};
use crate::svg_path::{clean_polyline, rounded_orthogonal_path_d, trim_polyline_end};

const DENSE_MOBILE_WIDTH_THRESHOLD: f64 = 400.0;
const ARROW_END_TRIM: f64 = 6.6;
const CORNER_RADIUS: f64 = 6.0;

/// Emits dual `<svg class="vg-svg vg-lr|vg-tb">` fragments plus a responsive HTML outline.
pub(crate) fn push_dual_graph_svg(
    out: &mut String,
    id_seed: &str,
    lr: &PositionedGraph,
    tb: &PositionedGraph,
    nodes: &[GraphNode],
    edges: &[GraphEdge],
    groups: &[GraphGroup],
) {
    let dense_mobile = tb.width > DENSE_MOBILE_WIDTH_THRESHOLD;
    out.push_str("<div class=\"vg-graph-wrap\"");
    if dense_mobile {
        out.push_str(" data-vg-dense-mobile=\"1\"");
    }
    out.push('>');
    if dense_mobile {
        out.push_str(
            "<div class=\"vg-dense-banner meta mono\"><span>Wide diagram — readable outline shown</span><button type=\"button\" class=\"btn-ghost meta mono\" data-vg-expand=\"1\">Pan &amp; Zoom</button></div>",
        );
    }
    push_single_svg(out, &format!("{id_seed}-lr"), lr, "vg-svg vg-lr");
    push_single_svg(out, &format!("{id_seed}-tb"), tb, "vg-svg vg-tb");
    push_graph_outline_html(out, nodes, edges, groups);
    out.push_str("</div>");
}

fn push_single_svg(out: &mut String, prefix: &str, g: &PositionedGraph, cls: &str) {
    let dir_attr = match g.direction {
        Direction::LeftToRight => "lr",
        Direction::TopToBottom => "tb",
    };
    let w = g.width.ceil();
    let h = g.height.ceil();
    let edge_hdr = format!(
        "<svg class=\"{cls}\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w:.0} {h:.0}\" data-vg-w=\"{w:.0}\" data-vg-h=\"{h:.0}\" data-vg-dir=\"{dir_attr}\" role=\"img\"><defs><pattern id=\"vg-grid-{prefix}\" width=\"16\" height=\"16\" patternUnits=\"userSpaceOnUse\"><circle class=\"vg-grid-dot\" cx=\"8\" cy=\"8\" r=\"0.75\"/></pattern>"
    );
    out.push_str(&edge_hdr);
    for st in ["neutral", "ok", "warn", "err", "planned", "active"] {
        out.push_str(&format!(
            "<marker id=\"vg-arr-{prefix}-{st}\" viewBox=\"0 0 10 10\" refX=\"2.2\" refY=\"5\" markerWidth=\"9\" markerHeight=\"9\" markerUnits=\"userSpaceOnUse\" orient=\"auto\"><path class=\"vg-arrow-head vg-head-{st}\" d=\"M 0 1.5 L 9.5 5 L 0 8.5 L 2.2 5 z\"/></marker>"
        ));
    }
    out.push_str(&format!(
        "</defs><rect class=\"vg-canvas-grid\" x=\"0\" y=\"0\" width=\"{w:.0}\" height=\"{h:.0}\" fill=\"url(#vg-grid-{prefix})\"/>"
    ));

    // Pass 1: compound group body frames behind edges.
    for grp in &g.groups {
        let st = status_slug(grp.status);
        out.push_str(&format!(
            "<g class=\"vg-group vg-st-{st}\"><rect class=\"vg-group-box\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"2\"/></g>",
            grp.x, grp.y, grp.w, grp.h,
        ));
    }
    // Pass 2: rounded orthogonal edges + source port anchor dots.
    for edge in &g.edges {
        push_edge_path(out, prefix, edge);
    }
    // Pass 3: node cards with left semantic accent rail and wrapped text.
    for node in &g.nodes {
        push_node(out, node);
    }
    // Pass 4: opaque compound group headers above edges so vertical shafts never strike text.
    for grp in &g.groups {
        let st = status_slug(grp.status);
        let inner_w = (grp.w - 1.0).max(0.0);
        let (x, y, w) = (grp.x, grp.y, grp.w);
        let hdr_y = y + GROUP_HEADER_HEIGHT;
        out.push_str(&format!(
            "<g class=\"vg-group-hdr vg-st-{st}\"><rect class=\"vg-group-hdr-bg\" x=\"{:.1}\" y=\"{:.1}\" width=\"{inner_w:.1}\" height=\"23.5\" rx=\"1.5\"/><line class=\"vg-group-sep\" x1=\"{x:.1}\" y1=\"{hdr_y:.1}\" x2=\"{:.1}\" y2=\"{hdr_y:.1}\"/><rect class=\"vg-group-tick vg-rail-{st}\" x=\"{:.1}\" y=\"{:.1}\" width=\"2\" height=\"10\" rx=\"1\"/><text class=\"vg-group-label\" x=\"{:.1}\" y=\"{:.1}\" dominant-baseline=\"central\">",
            x + 0.5, y + 0.5, x + w, x + 8.0, y + 7.0, x + 15.0, y + GROUP_HEADER_HEIGHT / 2.0,
        ));
        push_escaped(out, &grp.label);
        out.push_str("</text></g>");
    }
    // Pass 5: obstacle-free edge label badges on top.
    for edge in &g.edges {
        push_edge_label(out, edge);
    }
    out.push_str("</svg>");
}

fn push_edge_path(out: &mut String, prefix: &str, edge: &PositionedEdge) {
    let mut pts = clean_polyline(&edge.points);
    if pts.len() < 2 {
        return;
    }
    let st = status_slug(edge.status);
    let p0 = pts[0];
    let dash_cls = if edge.dashed || edge.reversed {
        " is-dashed"
    } else {
        ""
    };
    trim_polyline_end(&mut pts, ARROW_END_TRIM);
    let d = rounded_orthogonal_path_d(&pts, CORNER_RADIUS);
    out.push_str(&format!(
        "<path class=\"vg-edge vg-edge-{st}{dash_cls}\" d=\"{d}\" marker-end=\"url(#vg-arr-{prefix}-{st})\"/><circle class=\"vg-port-dot vg-dot-{st}\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"2.2\"/>",
        p0.x, p0.y
    ));
}

fn push_edge_label(out: &mut String, edge: &PositionedEdge) {
    if edge.label_lines.is_empty() || edge.points.is_empty() {
        return;
    }
    let anchor = edge
        .label_anchor
        .unwrap_or(edge.points[edge.points.len() / 2]);
    let lw = edge.label_w;
    let lh = edge.label_h;
    out.push_str(&format!(
        "<rect class=\"vg-edge-lbl-bg\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"2\"/><text class=\"vg-edge-lbl\" text-anchor=\"middle\" dominant-baseline=\"central\">",
        anchor.x - lw / 2.0,
        anchor.y - lh / 2.0,
        lw,
        lh
    ));
    let total_h = (edge.label_lines.len().saturating_sub(1)) as f64 * 14.0;
    let start_y = anchor.y - total_h / 2.0;
    for (i, line) in edge.label_lines.iter().enumerate() {
        let ly = start_y + i as f64 * 14.0;
        out.push_str(&format!("<tspan x=\"{:.1}\" y=\"{:.1}\">", anchor.x, ly));
        push_escaped(out, line);
        out.push_str("</tspan>");
    }
    out.push_str("</text>");
}

fn push_node(out: &mut String, node: &PositionedNode) {
    let st = status_slug(node.status);
    out.push_str("<g class=\"vg-svg-node vg-st-");
    out.push_str(st);
    out.push_str("\" tabindex=\"0\" role=\"button\" data-vg-label=\"");
    push_escaped(out, &node.label);
    out.push_str("\" data-vg-status=\"");
    out.push_str(st);
    out.push_str("\" data-vg-detail=\"");
    match (&node.detail, &node.file_ref) {
        (Some(d), Some(f)) => {
            push_escaped(out, d);
            out.push_str(" · ");
            push_escaped(out, f);
        }
        (Some(d), None) => push_escaped(out, d),
        (None, Some(f)) => push_escaped(out, f),
        (None, None) => push_escaped(out, &node.label),
    }
    let title_cnt = node.label_lines.len().max(1) as f64;
    let sub_cnt = node.subtitle_lines.len() as f64;
    let content_h = title_cnt * 16.5
        + if sub_cnt > 0.0 {
            4.0 + sub_cnt * 14.0
        } else {
            0.0
        };
    let first_y = node.y + (node.h - content_h) / 2.0 + 8.25;
    let text_x = node.x + 13.0;
    let rail_h = (node.h - 1.0).max(0.0);
    out.push_str(&format!(
        "\"><rect class=\"vg-box\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"2\"/><rect class=\"vg-node-rail vg-rail-{st}\" x=\"{:.1}\" y=\"{:.1}\" width=\"3\" height=\"{rail_h:.1}\" rx=\"1\"/><text class=\"vg-svg-title\" dominant-baseline=\"central\">",
        node.x, node.y, node.w, node.h, node.x + 0.5, node.y + 0.5
    ));
    for (i, line) in node.label_lines.iter().enumerate() {
        let ly = first_y + i as f64 * 16.5;
        out.push_str(&format!("<tspan x=\"{text_x:.1}\" y=\"{ly:.1}\">"));
        push_escaped(out, line);
        out.push_str("</tspan>");
    }
    out.push_str("</text>");
    if !node.subtitle_lines.is_empty() {
        let sub_start_y = first_y + (title_cnt - 1.0) * 16.5 + 16.0;
        out.push_str("<text class=\"vg-svg-sub\" dominant-baseline=\"central\">");
        for (i, line) in node.subtitle_lines.iter().enumerate() {
            let ly = sub_start_y + i as f64 * 14.0;
            out.push_str(&format!("<tspan x=\"{text_x:.1}\" y=\"{ly:.1}\">"));
            push_escaped(out, line);
            out.push_str("</tspan>");
        }
        out.push_str("</text>");
    }
    out.push_str("</g>");
}
