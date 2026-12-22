//! Compound-group construction and absolute-coordinate edge extraction for `ElkEngine`.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

use elkrs::graph::graph::{EdgeId, ElkGraph, NodeId};
use graph_ir::{Direction, GraphEdge, GraphGroup};

use crate::elk_config::{abs_origin, configure_group_node};
use crate::layout::{PositionedEdge, PositionedPoint};
use crate::text_wrap::measure_group_title_width;

pub(crate) fn build_groups<'a>(
    g: &mut ElkGraph,
    groups: &'a [GraphGroup],
    active: &BTreeSet<&str>,
    direction: Direction,
) -> (Vec<(&'a GraphGroup, NodeId)>, BTreeMap<&'a str, NodeId>) {
    let mut entries: Vec<(&'a GraphGroup, NodeId)> = Vec::new();
    let mut map: BTreeMap<&'a str, NodeId> = BTreeMap::new();
    let pending: Vec<&'a GraphGroup> = groups
        .iter()
        .filter(|grp| active.contains(grp.id.as_str()))
        .collect();
    for _pass in 0..=pending.len() {
        let mut progressed = false;
        for grp in &pending {
            if map.contains_key(grp.id.as_str()) {
                continue;
            }
            let parent_nid = match grp.parent.as_deref() {
                Some(pid) if active.contains(pid) => match map.get(pid) {
                    Some(&pnid) => pnid,
                    None => continue,
                },
                _ => g.root,
            };
            let nid = create_group_node(g, parent_nid, &grp.label, direction);
            map.insert(grp.id.as_str(), nid);
            entries.push((grp, nid));
            progressed = true;
        }
        if !progressed {
            break;
        }
    }
    for grp in &pending {
        if !map.contains_key(grp.id.as_str()) {
            let nid = create_group_node(g, g.root, &grp.label, direction);
            map.insert(grp.id.as_str(), nid);
            entries.push((grp, nid));
        }
    }
    (entries, map)
}

fn create_group_node(
    g: &mut ElkGraph,
    parent_nid: NodeId,
    label: &str,
    direction: Direction,
) -> NodeId {
    let min_w = measure_group_title_width(label);
    let nid = g.create_node(Some(parent_nid));
    configure_group_node(g, nid, min_w, direction);
    nid
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn extract_edge(
    g: &ElkGraph,
    e: &GraphEdge,
    eid: EdgeId,
    label_lines: Vec<String>,
    label_w: f64,
    label_h: f64,
    centers: &BTreeMap<&str, (f64, f64)>,
    direction: Direction,
) -> PositionedEdge {
    let edge = g.edge(eid);
    let (ox, oy) = edge
        .containing_node
        .map_or((0.0, 0.0), |cn| abs_origin(g, cn));
    let mut points: Vec<PositionedPoint> = Vec::new();
    for &sid in &edge.sections {
        let sec = g.section(sid);
        points.push(PositionedPoint {
            x: sec.start_x + ox,
            y: sec.start_y + oy,
        });
        for &(bx, by) in &sec.bend_points {
            points.push(PositionedPoint {
                x: bx + ox,
                y: by + oy,
            });
        }
        points.push(PositionedPoint {
            x: sec.end_x + ox,
            y: sec.end_y + oy,
        });
    }
    let label_anchor = edge.labels.first().map(|&lid| {
        let l = g.label(lid);
        PositionedPoint {
            x: ox + l.shape.x + l.shape.width / 2.0,
            y: oy + l.shape.y + l.shape.height / 2.0,
        }
    });
    let reversed = e.from == e.to
        || match (centers.get(e.from.as_str()), centers.get(e.to.as_str())) {
            (Some(&(sx, sy)), Some(&(dx, dy))) => match direction {
                Direction::LeftToRight => dx < sx - 1.0,
                Direction::TopToBottom => dy < sy - 1.0,
            },
            _ => false,
        };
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
        points,
        label_anchor,
    }
}
