//! ELK layered option configuration and compound-group sizing helpers.

use alloc::string::String;

use elkrs::alg_layered::options_gen::{
    self as lopts, EdgeLabelSideSelection, FixedAlignment, GraphCompactionStrategy,
    LayeringStrategy, NodePlacementStrategy, OrderingStrategy,
};
use elkrs::core::options_gen::{
    self as copts, Direction as ElkDir, EdgeRouting, HierarchyHandling, SizeConstraint,
};
use elkrs::graph::graph::{ElkGraph, NodeId};
use elkrs::graph::math::{KVector, Spacing};
use elkrs::graph::properties::{EnumSet, PropertyHolder};
use graph_ir::Direction;

pub(crate) const GROUP_HEADER_HEIGHT: f64 = 24.0;
pub(crate) const GROUP_TOP_PAD: f64 = 40.0;

pub(crate) fn configure_root(g: &mut ElkGraph, direction: Direction) -> f64 {
    let (elk_dir, aspect, pad, nn, nn_l, en, en_l, ee, ee_l, comp, canvas_pad) = match direction {
        Direction::LeftToRight => (
            ElkDir::RIGHT,
            1.65,
            12.0,
            18.0,
            24.0,
            12.0,
            12.0,
            10.0,
            10.0,
            20.0,
            12.0,
        ),
        Direction::TopToBottom => (
            ElkDir::DOWN,
            0.68,
            10.0,
            18.0,
            34.0,
            12.0,
            14.0,
            10.0,
            10.0,
            20.0,
            12.0,
        ),
    };
    let root = g.node_mut(g.root);
    root.set_property(&copts::ALGORITHM, String::from("org.eclipse.elk.layered"));
    root.set_property(&copts::DIRECTION, elk_dir);
    root.set_property(
        &copts::HIERARCHY_HANDLING,
        HierarchyHandling::INCLUDE_CHILDREN,
    );
    root.set_property(&copts::EDGE_ROUTING, EdgeRouting::ORTHOGONAL);
    root.set_property(&lopts::LAYERING_STRATEGY, LayeringStrategy::NETWORK_SIMPLEX);
    root.set_property(
        &lopts::NODE_PLACEMENT_STRATEGY,
        NodePlacementStrategy::BRANDES_KOEPF,
    );
    root.set_property(
        &lopts::NODE_PLACEMENT_BK_FIXED_ALIGNMENT,
        FixedAlignment::BALANCED,
    );
    root.set_property(&lopts::NODE_PLACEMENT_FAVOR_STRAIGHT_EDGES, true);
    root.set_property(
        &lopts::COMPACTION_POST_COMPACTION_STRATEGY,
        GraphCompactionStrategy::LEFT,
    );
    root.set_property(
        &lopts::CONSIDER_MODEL_ORDER_STRATEGY,
        OrderingStrategy::NODES_AND_EDGES,
    );
    root.set_property(
        &lopts::EDGE_LABELS_SIDE_SELECTION,
        EdgeLabelSideSelection::SMART_UP,
    );
    root.set_property(&copts::EDGE_LABELS_INLINE, true);
    root.set_property(&lopts::THOROUGHNESS, 12_i32);
    root.set_property(&copts::SEPARATE_CONNECTED_COMPONENTS, true);
    root.set_property(&copts::ASPECT_RATIO, aspect);
    root.set_property(&copts::PADDING, Spacing::uniform(pad));
    root.set_property(&copts::SPACING_NODE_NODE, nn);
    root.set_property(&lopts::SPACING_NODE_NODE_BETWEEN_LAYERS, nn_l);
    root.set_property(&copts::SPACING_EDGE_NODE, en);
    root.set_property(&lopts::SPACING_EDGE_NODE_BETWEEN_LAYERS, en_l);
    root.set_property(&copts::SPACING_EDGE_EDGE, ee);
    root.set_property(&lopts::SPACING_EDGE_EDGE_BETWEEN_LAYERS, ee_l);
    root.set_property(&copts::SPACING_COMPONENT_COMPONENT, comp);
    root.set_property(&copts::SPACING_EDGE_LABEL, 4.0);
    root.set_property(&copts::SPACING_LABEL_NODE, 5.0);
    root.set_property(&copts::SPACING_LABEL_LABEL, 4.0);
    canvas_pad
}

pub(crate) fn configure_group_node(
    g: &mut ElkGraph,
    grp_nid: NodeId,
    min_w: f64,
    direction: Direction,
) {
    let node = g.node_mut(grp_nid);
    node.set_property(
        &copts::HIERARCHY_HANDLING,
        HierarchyHandling::INCLUDE_CHILDREN,
    );
    node.set_property(
        &copts::PADDING,
        Spacing::new(GROUP_TOP_PAD, 14.0, 14.0, 14.0),
    );
    node.set_property(
        &copts::NODE_SIZE_CONSTRAINTS,
        EnumSet::of(&[SizeConstraint::MINIMUM_SIZE]),
    );
    let min_size = match direction {
        Direction::LeftToRight => KVector::new(min_w, 64.0),
        Direction::TopToBottom => KVector::new(64.0, min_w),
    };
    node.set_property(&copts::NODE_SIZE_MINIMUM, min_size);
}

pub(crate) fn abs_origin(g: &ElkGraph, mut nid: NodeId) -> (f64, f64) {
    let mut ox = 0.0;
    let mut oy = 0.0;
    while nid != g.root {
        let node = g.node(nid);
        ox += node.shape.x;
        oy += node.shape.y;
        match node.parent {
            Some(p) => nid = p,
            None => break,
        }
    }
    (ox, oy)
}
