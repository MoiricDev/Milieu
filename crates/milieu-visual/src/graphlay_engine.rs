//! Pure-Rust [`GraphLayoutEngine`] adapter backed by `graphlay 0.5.0`.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use graph_ir::{Direction, GraphEdge, GraphGroup, GraphNode};
use graphlay::{
    Direction as LayDir, Edge as LayEdge, GraphBuilder, GroupId, GroupLanes, LayoutOptions,
    Node as LayNode, RoutingStyle, Size, layout as lay_layout,
};

use crate::hulls::{compute_extents, compute_group_hulls};
use crate::layout::{
    GraphLayoutEngine, PositionedEdge, PositionedGraph, PositionedNode, PositionedPoint,
    measure_node_box,
};

const CANVAS_PAD: f64 = 24.0;

/// Deterministic Sugiyama-style layout engine powered by `graphlay 0.5.0`.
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
        let mut group_idx: BTreeMap<&str, GroupId> = BTreeMap::new();
        for (i, g) in groups.iter().enumerate() {
            let gid = u32::try_from(i).map_err(|_| String::from("too many groups"))?;
            group_idx.insert(g.id.as_str(), GroupId(gid));
        }

        let mut builder = GraphBuilder::new();
        let mut node_idx: BTreeMap<&str, graphlay::NodeId> = BTreeMap::new();
        for n in nodes {
            let (w, h) = measure_node_box(&n.label, n.subtitle.as_deref());
            let grp = n.group.as_deref().and_then(|g| group_idx.get(g).copied());
            let nid = builder.add_node(LayNode {
                size: Size::new(w, h),
                group: grp,
                ..LayNode::default()
            });
            node_idx.insert(n.id.as_str(), nid);
        }

        for e in edges {
            let Some(&src) = node_idx.get(e.from.as_str()) else {
                return Err(format!("edge references unknown source `{}`", e.from));
            };
            let Some(&dst) = node_idx.get(e.to.as_str()) else {
                return Err(format!("edge references unknown target `{}`", e.to));
            };
            let label_size = e.label.as_deref().map(|lbl| {
                let lw = (lbl.chars().count() as f64 * 6.8 + 14.0).clamp(32.0, 140.0);
                Size::new(lw, 18.0)
            });
            builder.add_edge(LayEdge {
                label_size,
                ..LayEdge::new(src, dst)
            });
        }

        let mut opts = LayoutOptions::layered_default();
        opts.direction = match direction {
            Direction::LeftToRight => LayDir::LeftRight,
            Direction::TopToBottom => LayDir::TopBottom,
        };
        opts.routing.style = RoutingStyle::Orthogonal;
        opts.spacing.layer_gap = 60.0;
        opts.spacing.node_gap = 28.0;
        if groups.len() >= 2 {
            opts.order.group_lanes = GroupLanes::Strict;
        }

        let graph = builder.build();
        let drawing = lay_layout(&graph, &opts).map_err(|err| err.to_string())?;

        let raw_nodes: Vec<PositionedNode> = nodes
            .iter()
            .zip(drawing.nodes.iter())
            .map(|(n, p)| PositionedNode {
                id: n.id.clone(),
                label: n.label.clone(),
                subtitle: n.subtitle.clone(),
                status: n.status,
                detail: n.detail.clone(),
                file_ref: n.file_ref.clone(),
                x: p.center.x - p.size.width / 2.0,
                y: p.center.y - p.size.height / 2.0,
                w: p.size.width,
                h: p.size.height,
            })
            .collect();

        let raw_groups = compute_group_hulls(nodes, &raw_nodes, groups);
        let (min_x, min_y, max_x, max_y) = compute_extents(&raw_nodes, &raw_groups, &drawing.edges);
        let dx = CANVAS_PAD - min_x;
        let dy = CANVAS_PAD - min_y;

        let out_nodes = raw_nodes
            .into_iter()
            .map(|mut n| {
                n.x += dx;
                n.y += dy;
                n
            })
            .collect();
        let out_groups = raw_groups
            .into_iter()
            .map(|mut g| {
                g.x += dx;
                g.y += dy;
                g
            })
            .collect();
        let out_edges = edges
            .iter()
            .enumerate()
            .zip(drawing.edges.iter())
            .map(|((i, e), r)| {
                let reversed = match u32::try_from(i) {
                    Ok(id) => drawing.reversed.contains(&graphlay::EdgeId(id)),
                    Err(_) => false,
                };
                PositionedEdge {
                    from: e.from.clone(),
                    to: e.to.clone(),
                    label: e.label.clone(),
                    dashed: e.dashed,
                    status: e.status,
                    reversed,
                    points: r
                        .points
                        .iter()
                        .map(|p| PositionedPoint {
                            x: p.x + dx,
                            y: p.y + dy,
                        })
                        .collect(),
                    label_anchor: r.label_anchor.map(|p| PositionedPoint {
                        x: p.x + dx,
                        y: p.y + dy,
                    }),
                }
            })
            .collect();

        Ok(PositionedGraph {
            direction,
            width: (max_x - min_x + CANVAS_PAD * 2.0).max(160.0),
            height: (max_y - min_y + CANVAS_PAD * 2.0).max(96.0),
            nodes: out_nodes,
            edges: out_edges,
            groups: out_groups,
        })
    }
}
