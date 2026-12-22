//! Responsive HTML/CSS outline companion renderer for Tier-2 `Graph` visuals.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use graph_ir::{GraphEdge, GraphGroup, GraphNode};

use crate::layout::{push_escaped, status_slug};

/// Emits a zero-overflow, crisp-typography outline view of a `Graph` grouped logically.
pub(crate) fn push_graph_outline_html(
    out: &mut String,
    nodes: &[GraphNode],
    edges: &[GraphEdge],
    groups: &[GraphGroup],
) {
    let label_of: BTreeMap<&str, &str> = nodes
        .iter()
        .map(|n| (n.id.as_str(), n.label.as_str()))
        .collect();
    let mut outgoing: BTreeMap<&str, Vec<&GraphEdge>> = BTreeMap::new();
    for e in edges {
        outgoing.entry(e.from.as_str()).or_default().push(e);
    }

    out.push_str("<div class=\"vg-graph-outline\" role=\"region\" aria-label=\"Graph outline\">");
    for grp in groups {
        let members: Vec<&GraphNode> = nodes
            .iter()
            .filter(|n| n.group.as_deref() == Some(grp.id.as_str()))
            .collect();
        if members.is_empty() {
            continue;
        }
        push_outline_group(
            out,
            &grp.label,
            status_slug(grp.status),
            &members,
            &outgoing,
            &label_of,
        );
    }

    let ungrouped: Vec<&GraphNode> = nodes
        .iter()
        .filter(|n| {
            n.group
                .as_deref()
                .is_none_or(|gid| !groups.iter().any(|g| g.id == gid))
        })
        .collect();
    if !ungrouped.is_empty() {
        let title = if groups.is_empty() {
            "Nodes"
        } else {
            "Ungrouped"
        };
        push_outline_group(out, title, "neutral", &ungrouped, &outgoing, &label_of);
    }
    out.push_str("</div>");
}

fn push_outline_group(
    out: &mut String,
    title: &str,
    st: &str,
    members: &[&GraphNode],
    outgoing: &BTreeMap<&str, Vec<&GraphEdge>>,
    label_of: &BTreeMap<&str, &str>,
) {
    out.push_str("<section class=\"vg-outline-group vg-st-");
    out.push_str(st);
    out.push_str("\"><div class=\"vg-band-hdr\"><span class=\"vg-band-title mono\">");
    push_escaped(out, title);
    out.push_str("</span></div><div class=\"vg-outline-nodes\">");
    for node in members {
        let nst = status_slug(node.status);
        out.push_str("<div class=\"vg-node vg-st-");
        out.push_str(nst);
        out.push_str("\" tabindex=\"0\" role=\"button\" data-vg-label=\"");
        push_escaped(out, &node.label);
        out.push_str("\" data-vg-status=\"");
        out.push_str(nst);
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
        out.push_str("\"><div class=\"vg-node-hdr\"><span class=\"vg-dot vg-dot-");
        out.push_str(nst);
        out.push_str("\"></span><span class=\"vg-node-title\">");
        push_escaped(out, &node.label);
        out.push_str("</span></div>");
        if let Some(sub) = &node.subtitle {
            out.push_str("<div class=\"vg-node-sub meta mono\">");
            push_escaped(out, sub);
            out.push_str("</div>");
        }
        if let Some(outs) = outgoing.get(node.id.as_str()) {
            out.push_str("<ul class=\"vg-outline-edges\">");
            for edge in outs {
                let dst = label_of
                    .get(edge.to.as_str())
                    .copied()
                    .unwrap_or(edge.to.as_str());
                out.push_str("<li class=\"mono meta\">→ ");
                push_escaped(out, dst);
                if let Some(lbl) = &edge.label {
                    out.push_str(" (");
                    push_escaped(out, lbl);
                    out.push(')');
                }
                out.push_str("</li>");
            }
            out.push_str("</ul>");
        }
        out.push_str("</div>");
    }
    out.push_str("</div></section>");
}
