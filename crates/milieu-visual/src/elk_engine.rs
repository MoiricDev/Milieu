//! Pure-Rust [`GraphLayoutEngine`] adapter backed by `elkrs 0.1.1` (Eclipse Layout Kernel).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use elkrs::alg_layered::provider::register as register_layered;
use elkrs::core::Elk;
use elkrs::core::engine::RecursiveGraphLayoutEngine;
use elkrs::core::options_gen::{self as copts, EdgeLabelPlacement};
use elkrs::graph::graph::{EdgeId, ElementId, ElkGraph, NodeId, ShapeId};
use elkrs::graph::properties::PropertyHolder;
use graph_ir::{Direction, GraphEdge, GraphGroup, GraphNode};

use crate::elk_config::{abs_origin, configure_root};
use crate::elk_extract::{build_groups, extract_edge};
use crate::graph_bounds::{active_group_ids, normalize_positions};
use crate::layout::{
    GraphLayoutEngine, PositionedEdge, PositionedGraph, PositionedGroup, PositionedNode,
};
use crate::text_wrap::{measure_edge_label, measure_node_layout};

/// Deterministic ELK layered compound layout engine powered by `elkrs 0.1.1`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ElkEngine;

impl GraphLayoutEngine for ElkEngine {
    fn layout(
        &self,
        nodes: &[GraphNode],
        edges: &[GraphEdge],
        groups: &[GraphGroup],
        direction: Direction,
    ) -> Result<PositionedGraph, String> {
        if nodes.is_empty() {
            return Ok(PositionedGraph {
                direction,
                width: 160.0,
                height: 96.0,
                nodes: Vec::new(),
                edges: Vec::new(),
                groups: Vec::new(),
            });
        }

        let mut g = ElkGraph::new();
        let canvas_pad = configure_root(&mut g, direction);
        let active = active_group_ids(nodes, groups);
        let (grp_entries, grp_nid_by_id) = build_groups(&mut g, groups, &active, direction);

        let mut leaf_meta: Vec<(NodeId, Vec<String>, Vec<String>)> =
            Vec::with_capacity(nodes.len());
        let mut node_nid_by_id: BTreeMap<&str, NodeId> = BTreeMap::new();
        for n in nodes {
            let (title_lines, sub_lines, w, h) =
                measure_node_layout(&n.label, n.subtitle.as_deref(), direction);
            let parent = n
                .group
                .as_deref()
                .and_then(|gid| grp_nid_by_id.get(gid).copied())
                .unwrap_or(g.root);
            let nid = g.create_node(Some(parent));
            g.node_mut(nid).shape.set_dimensions(w, h);
            node_nid_by_id.insert(n.id.as_str(), nid);
            leaf_meta.push((nid, title_lines, sub_lines));
        }

        let mut edge_meta: Vec<(EdgeId, Vec<String>, f64, f64)> = Vec::with_capacity(edges.len());
        for e in edges {
            let Some(&src) = node_nid_by_id.get(e.from.as_str()) else {
                return Err(format!("edge references unknown source `{}`", e.from));
            };
            let Some(&dst) = node_nid_by_id.get(e.to.as_str()) else {
                return Err(format!("edge references unknown target `{}`", e.to));
            };
            let eid = g.create_simple_edge(ShapeId::Node(src), ShapeId::Node(dst));
            g.update_containment(eid);
            let (lines, lw, lh) = match e.label.as_deref() {
                Some(lbl) if !lbl.trim().is_empty() => {
                    let (ls, w, h) = measure_edge_label(lbl, direction);
                    let lid = g.create_label(lbl, ElementId::Edge(eid));
                    g.label_mut(lid).shape.set_dimensions(w, h);
                    g.label_mut(lid)
                        .set_property(&copts::EDGE_LABELS_PLACEMENT, EdgeLabelPlacement::CENTER);
                    (ls, w, h)
                }
                _ => (Vec::new(), 0.0, 0.0),
            };
            edge_meta.push((eid, lines, lw, lh));
        }

        let mut elk = Elk::new();
        register_layered(&mut elk.options, &mut elk.algorithms);
        RecursiveGraphLayoutEngine::new(&elk.algorithms).layout(&mut g)?;

        let mut node_centers: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
        let mut out_nodes: Vec<PositionedNode> = nodes
            .iter()
            .zip(leaf_meta)
            .map(|(n, (nid, label_lines, subtitle_lines))| {
                let (x, y) = abs_origin(&g, nid);
                let shape = &g.node(nid).shape;
                node_centers.insert(
                    n.id.as_str(),
                    (x + shape.width / 2.0, y + shape.height / 2.0),
                );
                PositionedNode {
                    id: n.id.clone(),
                    label: n.label.clone(),
                    label_lines,
                    subtitle: n.subtitle.clone(),
                    subtitle_lines,
                    status: n.status,
                    detail: n.detail.clone(),
                    file_ref: n.file_ref.clone(),
                    x,
                    y,
                    w: shape.width,
                    h: shape.height,
                }
            })
            .collect();
        let mut out_groups: Vec<PositionedGroup> = grp_entries
            .into_iter()
            .map(|(grp, nid)| {
                let (x, y) = abs_origin(&g, nid);
                let shape = &g.node(nid).shape;
                PositionedGroup {
                    id: grp.id.clone(),
                    label: grp.label.clone(),
                    status: grp.status,
                    x,
                    y,
                    w: shape.width,
                    h: shape.height,
                }
            })
            .collect();
        let mut out_edges: Vec<PositionedEdge> = edges
            .iter()
            .zip(edge_meta)
            .map(|(e, (eid, label_lines, label_w, label_h))| {
                extract_edge(
                    &g,
                    e,
                    eid,
                    label_lines,
                    label_w,
                    label_h,
                    &node_centers,
                    direction,
                )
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
