//! Builders and random graphs for the tests of the graph core.

use super::{
    Direction, Edge, EdgeLabels, End, Graph, Group, GroupFlow, GroupId, Marks, Node, NodeId, Side,
    Sides, Size, Spacing, StyleClass,
};

pub(super) const SPACING: Spacing = Spacing {
    node_gap: 1,
    rank_gap: 2,
    padding: 1,
};

pub(super) fn node(w: usize, h: usize, group: Option<usize>) -> Node {
    let size = Size::new(w, h);
    Node {
        size,
        group: group.map(GroupId),
        ports: Sides::inside_corners(size),
        beside: None,
    }
}

pub(super) fn note(w: usize, h: usize, group: Option<usize>, target: End, side: Side) -> Node {
    Node {
        beside: Some((target, side)),
        ..node(w, h, group)
    }
}

pub(super) fn edge(from: End, to: End) -> Edge {
    Edge {
        from,
        to,
        labels: EdgeLabels::default(),
        style: StyleClass(0),
        marks: Marks::default(),
        visible: true,
        alone: false,
    }
}

pub(super) fn n(i: usize) -> End {
    End::Node(NodeId(i))
}

pub(super) fn group(parent: Option<usize>, title: Size) -> Group {
    Group {
        parent: parent.map(GroupId),
        title,
        flow: GroupFlow::Shared,
    }
}

pub(super) fn graph(
    direction: Direction,
    nodes: Vec<Node>,
    groups: Vec<Group>,
    edges: Vec<Edge>,
) -> Graph {
    Graph {
        direction,
        nodes,
        groups,
        edges,
        spacing: SPACING,
    }
}
