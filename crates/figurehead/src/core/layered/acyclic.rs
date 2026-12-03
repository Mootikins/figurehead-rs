//! Stage 1: remove the cycles.

use crate::core::graph::{turned, EdgeId, End, Graph};
use crate::core::Direction;

/// An edge of the graph without cycles. `from` and `to` are node indices.
/// A reversed edge goes from the `to` end of its graph edge to the `from` end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DagEdge {
    pub from: usize,
    pub to: usize,
    pub edge: EdgeId,
    pub reversed: bool,
    /// The least number of ranks from `from` to `to`
    pub minlen: usize,
}

/// The output of stage 1: a graph with no cycle
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dag {
    /// The size of each node across the ranks: its width in a top-down
    /// layout, its height in a left-right layout
    pub width: Vec<usize>,
    /// The gap between two nodes in one rank
    pub gap: usize,
    pub edges: Vec<DagEdge>,
}

/// Reverse the edges that close a cycle in a depth-first search.
// shortcut: self loops and edges to a group take no part; phase P4 adds them.
pub(crate) fn acyclic(graph: &Graph) -> Dag {
    let across = |v: usize| {
        let size = graph.nodes[v].size;
        match graph.direction {
            Direction::TopDown | Direction::BottomUp => size.w,
            Direction::LeftRight | Direction::RightLeft => size.h,
        }
    };
    let plain: Vec<(usize, usize, EdgeId)> = graph
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match (e.from, e.to) {
            (End::Node(a), End::Node(b)) if a != b => Some((a.0, b.0, EdgeId(i))),
            _ => None,
        })
        .collect();
    let pairs: Vec<(usize, usize)> = plain.iter().map(|&(a, b, _)| (a, b)).collect();
    let turned = turned(graph.nodes.len(), &pairs);
    let edges = plain
        .into_iter()
        .zip(turned)
        .map(|((a, b, edge), reversed)| {
            let (from, to) = if reversed { (b, a) } else { (a, b) };
            DagEdge {
                from,
                to,
                edge,
                reversed,
                minlen: 1,
            }
        })
        .collect();
    Dag {
        width: (0..graph.nodes.len()).map(across).collect(),
        gap: graph.spacing.node_gap,
        edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layered::testing::graph;

    #[test]
    fn a_cycle_reverses_the_edge_that_closes_it() {
        let dag = acyclic(&graph(3, &[(0, 1), (1, 2), (2, 0)]));
        let ends: Vec<_> = dag
            .edges
            .iter()
            .map(|e| (e.from, e.to, e.reversed))
            .collect();
        assert_eq!(ends, [(0, 1, false), (1, 2, false), (0, 2, true)]);
    }

    #[test]
    fn a_self_loop_takes_no_part() {
        let dag = acyclic(&graph(2, &[(0, 0), (0, 1)]));
        assert_eq!(dag.edges.len(), 1);
        assert_eq!(dag.edges[0].edge, EdgeId(1));
    }
}
