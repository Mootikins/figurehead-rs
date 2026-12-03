//! Stage 1: remove the cycles.

use crate::core::graph::{turned, EdgeId, End, Graph, MarkKind};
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
    /// False: the edge takes part in the ranks and the order, but it has no line
    pub visible: bool,
    /// The look of the line, if it may share cells with another line of
    /// the same look and the same end (see `Edge::shares`). A second edge
    /// with the same two ends never shares: the reader must see both.
    pub share: Option<Look>,
}

/// The style, the start mark and the end mark of a line
pub(crate) type Look = (u8, Option<MarkKind>, Option<MarkKind>);

impl DagEdge {
    /// The node at the `to` end of the graph edge
    pub fn target(&self) -> usize {
        if self.reversed {
            self.from
        } else {
            self.to
        }
    }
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
    let mut first = pairs.clone();
    first.sort_unstable();
    let mut seen = vec![false; first.len()];
    let edges = plain
        .into_iter()
        .zip(turned)
        .map(|((a, b, edge), reversed)| {
            let (from, to) = if reversed { (b, a) } else { (a, b) };
            let e = &graph.edges[edge.0];
            let k = first.partition_point(|&p| p < (a, b));
            let parallel = std::mem::replace(&mut seen[k], true);
            let share = (e.visible && e.shares() && !parallel).then_some((
                e.style.0,
                e.marks.start,
                e.marks.end,
            ));
            DagEdge {
                from,
                to,
                edge,
                reversed,
                minlen: 1,
                visible: e.visible,
                share,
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

    #[test]
    fn a_second_parallel_edge_does_not_share() {
        let dag = acyclic(&graph(2, &[(0, 1), (0, 1)]));
        assert!(dag.edges[0].share.is_some());
        assert!(dag.edges[1].share.is_none());
    }
}
