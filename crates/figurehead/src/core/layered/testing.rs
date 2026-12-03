//! Graphs for the tests of the layered core.

use crate::core::graph::{Edge, End, Graph, Node, NodeId, Sides, Size, Spacing, StyleClass};
use crate::core::Direction;

/// A top-down graph of `n` boxes, 5 cells wide and 3 cells high, with a
/// gap of 2 cells between two boxes in a rank
pub(super) fn graph(n: usize, edges: &[(usize, usize)]) -> Graph {
    sized(&vec![Size::new(5, 3); n], edges)
}

/// A top-down graph of boxes with these sizes
pub(super) fn sized(sizes: &[Size], edges: &[(usize, usize)]) -> Graph {
    Graph {
        direction: Direction::TopDown,
        nodes: sizes
            .iter()
            .map(|&size| Node {
                size,
                group: None,
                ports: Sides::inside_corners(size),
                beside: None,
            })
            .collect(),
        groups: Vec::new(),
        edges: edges
            .iter()
            .map(|&(a, b)| Edge {
                from: End::Node(NodeId(a)),
                to: End::Node(NodeId(b)),
                labels: Default::default(),
                style: StyleClass(0),
                marks: Default::default(),
                visible: true,
                alone: false,
            })
            .collect(),
        spacing: Spacing {
            node_gap: 2,
            rank_gap: 4,
            padding: 1,
        },
    }
}
