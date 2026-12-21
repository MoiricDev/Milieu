//! CSP-safe dual-orientation (`LR` / `TB`) token-classed SVG renderer for Tier-2 `Graph`.

use alloc::format;
use alloc::string::String;

use graph_ir::Direction;

use crate::layout::{PositionedEdge, PositionedGraph, PositionedNode, push_escaped, status_slug};

/// Emits dual `<svg class="vg-svg vg-lr">` and `<svg class="vg-svg vg-tb">` fragments.
pub(crate) fn push_dual_graph_svg(
    out: &mut String,
    id_seed: &str,
    lr: &PositionedGraph,
    tb: &PositionedGraph,
) {
    out.push_str("<div class=\"vg-graph-wrap\">");
    push_single_svg(out, &format!("{id_seed}-lr"), lr, "vg-svg vg-lr");
    push_single_svg(out, &format!("{id_seed}-tb"), tb, "vg-svg vg-tb");
    out.push_str("</div>");
}

fn push_single_svg(out: &mut String, prefix: &str, g: &PositionedGraph, cls: &str) {
    let dir_attr = match g.direction {
        Direction::LeftToRight => "lr",
        Direction::TopToBottom => "tb",
    };
    let w = g.width.ceil();
    let h = g.height.ceil();
    out.push_str(&format!(
        "<svg class=\"{cls}\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w:.0} {h:.0}\" data-vg-dir=\"{dir_attr}\" role=\"img\"><defs>"
    ));
    for st in ["neutral", "ok", "warn", "err", "planned", "active"] {
        out.push_str(&format!(
            "<marker id=\"vg-arr-{prefix}-{st}\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\"><path class=\"vg-arrow-head vg-head-{st}\" d=\"M 0 1 L 9 5 L 0 9 z\"/></marker>"
        ));
    }
    out.push_str("</defs>");

    for grp in &g.groups {
        let st = status_slug(grp.status);
        out.push_str(&format!(
            "<g class=\"vg-group vg-st-{st}\"><rect class=\"vg-group-box\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"2\"/><text class=\"vg-group-label\" x=\"{:.1}\" y=\"{:.1}\">",
            grp.x, grp.y, grp.w, grp.h, grp.x + 10.0, grp.y + 15.0
        ));
        push_escaped(out, &grp.label);
        out.push_str("</text></g>");
    }
    for edge in &g.edges {
        push_edge(out, prefix, edge);
    }
    for node in &g.nodes {
        push_node(out, node);
    }
    out.push_str("</svg>");
}

fn push_edge(out: &mut String, prefix: &str, edge: &PositionedEdge) {
    if edge.points.len() < 2 {
        return;
    }
    let st = status_slug(edge.status);
    let dash_cls = if edge.dashed || edge.reversed {
        " is-dashed"
    } else {
        ""
    };
    let mut d = String::new();
    for (i, pt) in edge.points.iter().enumerate() {
        let cmd = if i == 0 { "M" } else { "L" };
        if !d.is_empty() {
            d.push(' ');
        }
        d.push_str(&format!("{cmd} {:.1} {:.1}", pt.x, pt.y));
    }
    out.push_str(&format!(
        "<path class=\"vg-edge vg-edge-{st}{dash_cls}\" d=\"{d}\" marker-end=\"url(#vg-arr-{prefix}-{st})\"/>"
    ));
    if let Some(lbl) = &edge.label {
        let anchor = edge
            .label_anchor
            .unwrap_or(edge.points[edge.points.len() / 2]);
        let lw = (lbl.chars().count() as f64 * 6.5 + 10.0).max(28.0);
        out.push_str(&format!(
            "<rect class=\"vg-edge-lbl-bg\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"16\" rx=\"2\"/><text class=\"vg-edge-lbl\" x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" dominant-baseline=\"central\">",
            anchor.x - lw / 2.0,
            anchor.y - 8.0,
            lw,
            anchor.x,
            anchor.y
        ));
        push_escaped(out, lbl);
        out.push_str("</text>");
    }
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
    let title_y = if node.subtitle.is_some() {
        node.y + 20.0
    } else {
        node.y + node.h / 2.0
    };
    out.push_str(&format!(
        "\"><rect class=\"vg-box\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"2\"/><circle class=\"vg-svg-dot vg-dot-{st}\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"3.5\"/><text class=\"vg-svg-title\" x=\"{:.1}\" y=\"{:.1}\" dominant-baseline=\"central\">",
        node.x, node.y, node.w, node.h, node.x + 12.0, title_y, node.x + 22.0, title_y
    ));
    push_escaped(out, &node.label);
    out.push_str("</text>");
    if let Some(sub) = &node.subtitle {
        out.push_str(&format!(
            "<text class=\"vg-svg-sub\" x=\"{:.1}\" y=\"{:.1}\" dominant-baseline=\"central\">",
            node.x + 22.0,
            node.y + 39.0
        ));
        push_escaped(out, sub);
        out.push_str("</text>");
    }
    out.push_str("</g>");
}
