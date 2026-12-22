//! Pure-Rust [`GraphLayoutEngine`] adapter backed by `graphlay 0.5.0` compound layout.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use graph_ir::{Direction, GraphEdge, GraphGroup, GraphNode};
use graphlay::{
    Direction as LayDir, Edge as LayEdge, EdgeId, GraphBuilder, LabelReservation, LayoutOptions,
    Node as LayNode, NodeId, RoutingStyle, Size, layout as lay_layout,
};

use crate::hulls::{active_group_ids, normalize_positions};
use crate::layout::{
    GraphLayoutEngine, PositionedEdge, PositionedGraph, PositionedGroup, PositionedNode,
    PositionedPoint,
};
use crate::text_wrap::{measure_edge_label, measure_group_title_width, measure_node_layout};

/// Deterministic Sugiyama-style compound layout engine powered by `graphlay 0.5.0`.
#[derive(Debug, Default, Clone, Copy)]
pub struct GraphlayEngine;

impl GraphLayoutEngine for GraphlayEngine {
    fn layout(
        &self,
        nodes: &[GraphNode],
        edges: &[GraphEdge],
        groups: &[GraphGroup],
        direction: Direction,
    ) -> Result<PositionedGraph, String> {
        let (layer_gap, node_gap, comp_pad, comp_hdr, canvas_pad) = match direction {
            Direction::LeftToRight => (76.0, 32.0, 14.0, 26.0, 20.0),
            Direction::TopToBottom => (72.0, 18.0, 10.0, 26.0, 12.0),
        };
        let active = active_group_ids(nodes, groups);
        let mut builder = GraphBuilder::new();
        let mut grp_entries: Vec<(&GraphGroup, NodeId)> = Vec::new();
        let mut grp_nid_by_id: BTreeMap<&str, NodeId> = BTreeMap::new();
        for g in groups {
            if !active.contains(g.id.as_str()) {
                continue;
            }
            let min_w = measure_group_title_width(&g.label);
            let nid = builder.add_node(LayNode {
                size: Size::new(min_w, comp_hdr + 24.0),
                ..LayNode::default()
            });
            grp_nid_by_id.insert(g.id.as_str(), nid);
            grp_entries.push((g, nid));
        }

        let mut leaf_meta: Vec<(NodeId, Vec<String>, Vec<String>)> =
            Vec::with_capacity(nodes.len());
        let mut node_nid_by_id: BTreeMap<&str, NodeId> = BTreeMap::new();
        for n in nodes {
            let (title_lines, sub_lines, w, h) =
                measure_node_layout(&n.label, n.subtitle.as_deref(), direction);
            let parent = n
                .group
                .as_deref()
                .and_then(|g| grp_nid_by_id.get(g).copied());
            let nid = builder.add_node(LayNode {
                size: Size::new(w, h),
                parent,
                ..LayNode::default()
            });
            node_nid_by_id.insert(n.id.as_str(), nid);
            leaf_meta.push((nid, title_lines, sub_lines));
        }

        let mut edge_labels: Vec<(Vec<String>, f64, f64)> = Vec::with_capacity(edges.len());
        for e in edges {
            let Some(&src) = node_nid_by_id.get(e.from.as_str()) else {
                return Err(format!("edge references unknown source `{}`", e.from));
            };
            let Some(&dst) = node_nid_by_id.get(e.to.as_str()) else {
                return Err(format!("edge references unknown target `{}`", e.to));
            };
            let (lines, lw, lh, label_size) = match e.label.as_deref() {
                Some(lbl) if !lbl.trim().is_empty() => {
                    let (ls, w, h) = measure_edge_label(lbl, direction);
                    (ls, w, h, Some(Size::new(w, h)))
                }
                _ => (Vec::new(), 0.0, 0.0, None),
            };
            builder.add_edge(LayEdge {
                label_size,
                ..LayEdge::new(src, dst)
            });
            edge_labels.push((lines, lw, lh));
        }

        let mut graph = builder.build();
        for (g, child_nid) in &grp_entries {
            if let Some(pid) = g.parent.as_deref()
                && let Some(&parent_nid) = grp_nid_by_id.get(pid)
                && parent_nid != *child_nid
            {
                graph.nodes[child_nid.index()].parent = Some(parent_nid);
            }
        }

        let mut opts = LayoutOptions::layered_default();
        opts.direction = match direction {
            Direction::LeftToRight => LayDir::LeftRight,
            Direction::TopToBottom => LayDir::TopBottom,
        };
        opts.routing.style = RoutingStyle::Orthogonal;
        opts.labels.reservation = LabelReservation::Always;
        opts.spacing.edge_label_margin = 26.0;
        opts.spacing.layer_gap = layer_gap;
        opts.spacing.node_gap = node_gap;
        opts.spacing.compound_padding = comp_pad;
        opts.spacing.compound_header = comp_hdr;

        let drawing = lay_layout(&graph, &opts).map_err(|err| err.to_string())?;
        let mut out_nodes: Vec<PositionedNode> = nodes
            .iter()
            .zip(leaf_meta)
            .map(|(n, (nid, label_lines, subtitle_lines))| {
                let p = drawing.nodes[nid.index()];
                PositionedNode {
                    id: n.id.clone(),
                    label: n.label.clone(),
                    label_lines,
                    subtitle: n.subtitle.clone(),
                    subtitle_lines,
                    status: n.status,
                    detail: n.detail.clone(),
                    file_ref: n.file_ref.clone(),
                    x: p.center.x - p.size.width / 2.0,
                    y: p.center.y - p.size.height / 2.0,
                    w: p.size.width,
                    h: p.size.height,
                }
            })
            .collect();
        let mut out_groups: Vec<PositionedGroup> = grp_entries
            .into_iter()
            .map(|(g, nid)| {
                let p = drawing.nodes[nid.index()];
                PositionedGroup {
                    id: g.id.clone(),
                    label: g.label.clone(),
                    status: g.status,
                    x: p.center.x - p.size.width / 2.0,
                    y: p.center.y - p.size.height / 2.0,
                    w: p.size.width,
                    h: p.size.height,
                }
            })
            .collect();
        let mut out_edges: Vec<PositionedEdge> = edges
            .iter()
            .enumerate()
            .zip(edge_labels)
            .zip(drawing.edges.iter())
            .map(|(((i, e), (label_lines, label_w, label_h)), r)| {
                let reversed = u32::try_from(i)
                    .map(|id| drawing.reversed.contains(&EdgeId(id)))
                    .unwrap_or(false);
                PositionedEdge {
                    from: e.from.clone(),
                    to: e.to.clone(),
                    label: e.label.clone(),
                    label_lines,
                    label_w,
                    label_h,
                    dashed: e.dashed,
                    status: e.status,
                    reversed,
                    points: r
                        .points
                        .iter()
                        .map(|p| PositionedPoint { x: p.x, y: p.y })
                        .collect(),
                    label_anchor: r.label_anchor.map(|p| PositionedPoint { x: p.x, y: p.y }),
                }
            })
            .collect();

        let (width, height) =
            normalize_positions(&mut out_nodes, &mut out_groups, &mut out_edges, canvas_pad);
        Ok(PositionedGraph {
            direction,
            width,
            height,
            nodes: out_nodes,
            edges: out_edges,
            groups: out_groups,
        })
    }
}
