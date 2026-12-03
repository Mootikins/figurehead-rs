//! Ranks: cycle removal and the longest path.
//!
//! The functions read pairs of node indices. A pair is one edge of the rank
//! stage: an edge to a group gives one pair for each node in the group.
//! Both functions use a work list, not recursion, so a long chain does not
//! use the call stack.

use std::collections::BTreeMap;

use super::tree::Tree;
use super::{Edge, End, Graph, GroupFlow, GroupId, NodeId};

/// Find the pairs to turn, so that the graph has no cycle.
///
/// A depth-first search starts at each node in index order and follows the
/// pairs in their order. A pair that goes back to a node on the open path
/// closes a cycle, and the function turns it. A self loop is never turned.
pub(super) fn turned(nodes: usize, pairs: &[(usize, usize)]) -> Vec<bool> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for (k, &(a, b)) in pairs.iter().enumerate() {
        if a != b {
            out[a].push(k);
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let mut state = vec![State::New; nodes];
    let mut turned = vec![false; pairs.len()];
    // Each entry is a node on the open path and the next pair to follow.
    let mut path: Vec<(usize, usize)> = Vec::new();
    for start in 0..nodes {
        if state[start] != State::New {
            continue;
        }
        state[start] = State::Open;
        path.push((start, 0));
        while let Some((node, next)) = path.last_mut() {
            let Some(&k) = out[*node].get(*next) else {
                state[*node] = State::Done;
                path.pop();
                continue;
            };
            *next += 1;
            let to = pairs[k].1;
            match state[to] {
                State::New => {
                    state[to] = State::Open;
                    path.push((to, 0));
                }
                State::Open => turned[k] = true,
                State::Done => {}
            }
        }
    }
    turned
}

/// The rank of each node: the length of the longest path that ends at it,
/// but a source (a node with no pair into it) stands one rank before its
/// nearest target.
///
/// `pairs` must have no cycle, except self loops, which the function
/// ignores.
pub(super) fn ranks(nodes: usize, pairs: &[(usize, usize)]) -> Vec<usize> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    let mut waiting = vec![0usize; nodes];
    for &(a, b) in pairs.iter().filter(|(a, b)| a != b) {
        out[a].push(b);
        waiting[b] += 1;
    }
    let sources: Vec<usize> = (0..nodes)
        .filter(|&v| waiting[v] == 0 && !out[v].is_empty())
        .collect();
    let mut rank = vec![0; nodes];
    // Kahn's algorithm: a node is ready when all its sources have a rank.
    let mut ready: Vec<usize> = (0..nodes).filter(|&v| waiting[v] == 0).collect();
    while let Some(v) = ready.pop() {
        for &w in &out[v] {
            rank[w] = rank[w].max(rank[v] + 1);
            waiting[w] -= 1;
            if waiting[w] == 0 {
                ready.push(w);
            }
        }
    }
    debug_assert!(waiting.iter().all(|&w| w == 0), "the pairs have a cycle");
    // A source stands one rank before its nearest target, so that its
    // lines are short (a line from rank 0 to the last rank crosses the
    // lines of each rank between).
    for v in sources {
        if let Some(near) = out[v].iter().map(|&w| rank[w]).min() {
            rank[v] = near - 1;
        }
    }
    rank
}

/// True if `edge` takes part in the ranks.
///
/// A self loop does not. An edge between a group and a node or group
/// inside it does not either: its pairs would put the members of the group
/// in different ranks. An edge between two child groups of one `Row` group
/// does not either: the children stand side by side, and the line goes
/// across the gap between them.
pub(super) fn ranks_edge(graph: &Graph, edge: &Edge) -> bool {
    let holds = |outer: End, inner: End| matches!(outer, End::Group(g) if graph.inside(inner, g));
    edge.from != edge.to
        && !holds(edge.from, edge.to)
        && !holds(edge.to, edge.from)
        && !across_row(graph, edge)
}

/// True if the ends of `edge` are in two different child groups of one
/// `Row` group
fn across_row(graph: &Graph, edge: &Edge) -> bool {
    // The child group of `row` that holds `end` (or is `end`)
    let child = |row: usize, end: End| {
        (0..graph.groups.len()).find(|&c| {
            graph.groups[c].parent == Some(GroupId(row))
                && (end == End::Group(GroupId(c)) || graph.inside(end, GroupId(c)))
        })
    };
    (0..graph.groups.len())
        .filter(|&g| graph.groups[g].flow == GroupFlow::Row)
        .any(|g| match (child(g, edge.from), child(g, edge.to)) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        })
}

/// The result of the rank stage. A unit is a node or a dummy: the units
/// `0..nodes` are the nodes, and the units after them are the dummies.
pub(super) struct Ranked {
    /// The rank of each unit
    pub(super) rank: Vec<usize>,
    /// Pairs of units from a lower rank to a higher rank. The order stage
    /// and the alignment use the pairs between adjacent ranks.
    pub(super) pairs: Vec<(usize, usize)>,
    pub(super) reversed: Vec<bool>,
    /// The first and the last rank of the nodes in each group
    pub(super) spans: Vec<Option<(usize, usize)>>,
    /// The container of each dummy
    pub(super) lane_home: Vec<usize>,
    /// The dummy units of each edge, from its `from` end to its `to` end
    pub(super) lanes: Vec<Vec<usize>>,
    pub(super) rank_count: usize,
}

/// The key of a shared lane cell: the target end, the style, the rank and
/// the container
type LaneKey = (End, u8, usize, usize);

/// Step 2: ranks and dummies
pub(super) fn rank_units(graph: &Graph, tree: &Tree) -> Ranked {
    let count = graph.nodes.len();
    let top = tree.top();
    let units_of = |end: End| match end {
        End::Node(v) if graph.note(v).is_none() => vec![v.0],
        End::Node(_) => Vec::new(),
        End::Group(g) => tree.members(g.0),
    };

    let mut pairs = Vec::new();
    let mut owner = Vec::new();
    for (i, edge) in graph.edges.iter().enumerate() {
        if !ranks_edge(graph, edge) {
            continue;
        }
        let tos = units_of(edge.to);
        for a in units_of(edge.from) {
            for &b in tos.iter().filter(|&&b| b != a) {
                pairs.push((a, b));
                owner.push(i);
            }
        }
    }
    let turned = turned(count, &pairs);
    let mut reversed = vec![false; graph.edges.len()];
    for (pair, (&t, &i)) in pairs.iter_mut().zip(turned.iter().zip(&owner)) {
        if t {
            reversed[i] = true;
            *pair = (pair.1, pair.0);
        }
    }
    let rank = ranks(count, &pairs);
    let ranked = (0..count).filter(|&v| graph.note(NodeId(v)).is_none());
    let rank_count = match ranked.map(|v| rank[v] + 1).max() {
        Some(n) => n,
        None if top > 0 => 1,
        None => 0,
    };

    let mut spans: Vec<Option<(usize, usize)>> = vec![None; top];
    for &g in tree.down.iter().rev() {
        let own = tree.nodes[g].iter().map(|&v| (rank[v], rank[v]));
        let inner = tree.groups[g].iter().filter_map(|&c| spans[c]);
        spans[g] = own.chain(inner).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    }

    // The dummies. The edges go in the order of their ends, so that the
    // start order of the dummies does not depend on the order of the edges.
    let interval = |end: End| match end {
        End::Node(v) => graph.note(v).is_none().then(|| (rank[v.0], rank[v.0])),
        End::Group(g) => spans[g.0],
    };
    let home_of = |end: End| match end {
        End::Node(v) => tree.home[v.0],
        End::Group(g) => tree.parent[g.0],
    };
    let mut edges: Vec<usize> = (0..graph.edges.len())
        .filter(|&i| ranks_edge(graph, &graph.edges[i]))
        .collect();
    edges.sort_by_key(|&i| (graph.edges[i].from, graph.edges[i].to, i));
    let mut lanes = vec![Vec::new(); graph.edges.len()];
    let mut lane_home = Vec::new();
    let mut lane_rank = Vec::new();
    // Edges with the same end and the same style may share a trunk (R6), so
    // they share their lane cells. The key holds the target end only: a
    // cell that joins edges by their targets and by their sources could
    // join two edges with no common end. Two parallel edges (the same
    // source too) do not share a cell, so that the reader sees both: each
    // cell keeps the sources of its edges.
    let mut shared: BTreeMap<LaneKey, Vec<(usize, Vec<End>)>> = BTreeMap::new();
    for i in edges {
        let edge = &graph.edges[i];
        let (Some(a), Some(b)) = (interval(edge.from), interval(edge.to)) else {
            continue;
        };
        let (upper, lower, ranks, down) = if a.1 < b.0 {
            (edge.from, edge.to, a.1 + 1..b.0, true)
        } else if b.1 < a.0 {
            (edge.to, edge.from, b.1 + 1..a.0, false)
        } else {
            continue;
        };
        if ranks.is_empty() {
            continue;
        }
        let (from_home, to_home) = (home_of(upper), home_of(lower));
        let common = tree.common(from_home, to_home);
        // A lane cell stays in the innermost group of an end that spans its
        // rank: the source group first, then the target group.
        let home_for = |r: usize| {
            let inside = |start: usize| {
                tree.up(start)
                    .take_while(|&c| c != common)
                    .find(|&c| spans[c].is_some_and(|s| (s.0..=s.1).contains(&r)))
            };
            inside(from_home)
                .or_else(|| inside(to_home))
                .unwrap_or(common)
        };
        let chain: Vec<usize> = ranks
            .clone()
            .map(|r| {
                let home = home_for(r);
                let cells = shared.entry((edge.to, edge.style.0, r, home)).or_default();
                // The edges go in the order of their sources, so an edge
                // from the same source is the last one of a cell.
                // An edge that does not share (see `Edge::shares`) has its own lane cell.
                let open = edge
                    .shares()
                    .then(|| cells.iter_mut().find(|c| c.1.last() != Some(&edge.from)))
                    .flatten();
                match open {
                    Some((unit, sources)) => {
                        sources.push(edge.from);
                        *unit
                    }
                    None => {
                        lane_rank.push(r);
                        lane_home.push(home);
                        let unit = count + lane_rank.len() - 1;
                        if edge.shares() {
                            cells.push((unit, vec![edge.from]));
                        }
                        unit
                    }
                }
            })
            .collect();
        let node_rank = &rank;
        let at = |end: End, r: usize| {
            units_of(end)
                .into_iter()
                .filter(move |&u| node_rank[u] == r)
        };
        let (first, last) = (chain[0], chain[chain.len() - 1]);
        pairs.extend(at(upper, ranks.start - 1).map(|u| (u, first)));
        pairs.extend(chain.windows(2).map(|w| (w[0], w[1])));
        pairs.extend(at(lower, ranks.end).map(|u| (last, u)));
        lanes[i] = if down {
            chain
        } else {
            chain.into_iter().rev().collect()
        };
    }

    // Edges that share a lane give the same pairs between their cells.
    pairs.sort_unstable();
    pairs.dedup();
    let mut rank = rank;
    rank.extend(lane_rank);
    Ranked {
        rank,
        pairs,
        reversed,
        spans,
        lane_home,
        lanes,
        rank_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oriented(pairs: &[(usize, usize)], turned: &[bool]) -> Vec<(usize, usize)> {
        pairs
            .iter()
            .zip(turned)
            .map(|(&(a, b), &t)| if t { (b, a) } else { (a, b) })
            .collect()
    }

    #[test]
    fn a_chain_has_one_rank_for_each_node() {
        let pairs = [(0, 1), (1, 2)];
        assert_eq!(turned(3, &pairs), [false, false]);
        assert_eq!(ranks(3, &pairs), [0, 1, 2]);
    }

    #[test]
    fn the_longest_path_sets_the_rank() {
        let pairs = [(0, 2), (0, 1), (1, 2)];
        assert_eq!(ranks(3, &pairs), [0, 1, 2]);
    }

    /// Plan item B16 (flowchart demo#6): a source stands one rank before
    /// its nearest target, not in rank 0, so that its line is short.
    #[test]
    fn a_source_stands_next_to_its_nearest_target() {
        // 0 -> 1 -> 2 -> 3, and 4 -> 3
        let pairs = [(0, 1), (1, 2), (2, 3), (4, 3)];
        assert_eq!(ranks(5, &pairs), [0, 1, 2, 3, 2]);
    }

    #[test]
    fn a_cycle_turns_the_pair_that_closes_it() {
        let pairs = [(0, 1), (1, 2), (2, 0)];
        let turned = turned(3, &pairs);
        assert_eq!(turned, [false, false, true]);
        assert_eq!(ranks(3, &oriented(&pairs, &turned)), [0, 1, 2]);
    }

    #[test]
    fn a_self_loop_is_not_turned_and_has_no_effect() {
        let pairs = [(0, 0), (0, 1)];
        assert_eq!(turned(2, &pairs), [false, false]);
        assert_eq!(ranks(2, &pairs), [0, 1]);
    }

    #[test]
    fn two_opposite_pairs_turn_the_second() {
        let pairs = [(0, 1), (1, 0)];
        assert_eq!(turned(2, &pairs), [false, true]);
    }

    #[test]
    fn a_long_chain_uses_no_call_stack() {
        let n = 200_000;
        let pairs: Vec<_> = (1..n).map(|i| (i - 1, i)).chain([(n - 1, 0)]).collect();
        let turned = turned(n, &pairs);
        assert_eq!(turned.iter().filter(|&&t| t).count(), 1);
        assert_eq!(ranks(n, &oriented(&pairs, &turned))[n - 1], n - 1);
    }
}
