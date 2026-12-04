//! Stage 3: a chain of dummy nodes for each long edge.
//!
//! The long edges with the same target and the same look share their
//! dummies (a trunk), where the edges are in the same rank. In the last gap
//! before the target, each edge goes to its own port again (stage 6).
//!
//! The middle label of an edge is its dummy in the middle rank between its
//! ends (decision R-D2), with the width of the label (stage 4 of the plan).
//! An edge with a label never shares its dummies.
//!
//! Each group has a left wall and a right wall in each rank from its top
//! unit to its bottom unit: the side borders of its frame. Each unit has
//! a container. A dummy stands in the innermost group of an end of its
//! edge that spans its rank, so that an edge inside a group stays inside.

use std::collections::BTreeMap;

use super::acyclic::{between, under, DagEdge, Loop, Nest, Note};
use super::rank::Ranked;
use crate::core::graph::EdgeId;

/// The output of stage 3. A unit is a rank node, a dummy or a wall: the
/// units `0..nodes` are the rank nodes (the graph nodes, then the top and
/// bottom unit of each group), the units `nodes..walls` are the dummies,
/// and the units after them are the walls. Each pair of adjacent units in
/// a chain is one rank apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layered {
    pub nodes: usize,
    /// The first wall
    pub walls: usize,
    /// The group of each wall, and true for a right wall
    pub wall: Vec<(usize, bool)>,
    /// The container of each unit: a group, or the top level
    /// (`nest.parent.len()`). A wall is in its own group.
    pub home: Vec<usize>,
    pub nest: Nest,
    /// The size of each unit across the ranks. A dummy has a size of 1.
    pub width: Vec<usize>,
    /// The port cells of each graph node (see `Dag::cells`)
    pub cells: Vec<[usize; 4]>,
    /// The gap between two nodes in one rank
    pub gap: usize,
    pub rank: Vec<usize>,
    /// The number of ranks
    pub ranks: usize,
    /// The units in the rank above and below each unit, one entry for each edge
    pub up: Vec<Vec<usize>>,
    pub down: Vec<Vec<usize>>,
    pub edges: Vec<DagEdge>,
    /// The units of each edge, from its upper end to its lower end
    pub chains: Vec<Vec<usize>>,
    /// The dummy of the middle label of each edge, if it has one
    pub labels: Vec<Option<usize>>,
    /// The edges without a route (see `Dag::unranked`)
    pub unranked: Vec<EdgeId>,
    pub notes: Vec<Note>,
    /// The target of each note unit
    pub beside: Vec<Option<usize>>,
    /// For each note after the first one on its side of its target: its
    /// place from the inside (0 for the second note). Its line goes from
    /// its lower side, below the rank, to the lower side of the target.
    pub far: Vec<Option<usize>>,
    /// The number of such notes before and after each unit
    pub reach: Vec<[usize; 2]>,
    /// The self loops (see `Dag::loops`)
    pub loops: Vec<Loop>,
    /// The number of self loops of each unit, and the widest label of them
    pub looped: Vec<usize>,
    pub loop_label: Vec<usize>,
    /// The cells of the start labels of the self loops of each unit on
    /// its lower side: each label and a free cell
    pub loop_start: Vec<usize>,
    /// True for a node with a note after it: its self loops go around its
    /// side before it, as in the current core
    pub loop_before: Vec<bool>,
}

impl Layered {
    /// A short name of unit `u` for a trace: `n3` a node, `G2^` and `G2v`
    /// the top and bottom unit of a group, `[G2` and `G2]` its walls, `d7`
    /// a dummy of dag edge 7
    pub fn describe(&self, u: usize) -> String {
        if u >= self.walls {
            let (g, right) = self.wall[u - self.walls];
            return if right {
                format!("G{g}]")
            } else {
                format!("[G{g}")
            };
        }
        if let Some((g, top)) = self.nest.border(u) {
            return format!("G{g}{}", if top { '^' } else { 'v' });
        }
        if u < self.nest.nodes {
            return format!("n{u}");
        }
        let k = self.chains.iter().position(|c| c.contains(&u));
        format!("d{}", k.unwrap_or(usize::MAX))
    }
}

pub(crate) fn normalize(ranked: Ranked) -> Layered {
    let Ranked { dag, mut rank } = ranked;
    let nodes = rank.len();
    let nest = dag.nest;
    let groups = nest.parent.len();
    let mut home = nest.home.clone();
    // The ranks of the frame of each group
    let span = |g: usize, rank: &[usize]| (rank[nest.top(g)], rank[nest.bottom(g)]);
    let mut width = dag.width;
    let mut chains = Vec::with_capacity(dag.edges.len());
    let mut labels = vec![None; dag.edges.len()];
    // The trunk dummy of each target, look and rank
    let mut trunks = BTreeMap::new();
    for (k, e) in dag.edges.iter().enumerate() {
        let middle = (rank[e.from] + rank[e.to]) / 2;
        // The container of each end: outside the group of a top or bottom
        // unit, but inside it for an edge from its top or to its bottom
        // from inside (`DagEdge::inner`)
        let end_home = |u: usize| match nest.border(u) {
            Some((g, top)) if e.inner && top == (u == e.from) => g,
            Some((g, _)) => nest.parent[g].unwrap_or(groups),
            None => home[u],
        };
        let (a, b) = (end_home(e.from), end_home(e.to));
        let common = nest
            .up(a)
            .find(|&c| nest.up(b).any(|d| d == c))
            .unwrap_or(groups);
        let mut chain = vec![e.from];
        for r in rank[e.from] + 1..rank[e.to] {
            let inside = |c: usize| {
                nest.up(c)
                    .take_while(|&g| g != common && g != groups)
                    .find(|&g| {
                        let (t, b) = span(g, &rank);
                        (t..=b).contains(&r)
                    })
            };
            let container = inside(a).or_else(|| inside(b)).unwrap_or(common);
            let new = rank.len();
            let unit = match e.share {
                Some(look) => *trunks
                    .entry((e.target(), look, r, container))
                    .or_insert(new),
                None => new,
            };
            if unit == new {
                rank.push(r);
                width.push(1);
                home.push(container);
            }
            if let Some((across, _)) = e.labels.middle.filter(|_| r == middle) {
                width[unit] = across.max(1);
                labels[k] = Some(unit);
            }
            chain.push(unit);
        }
        chain.push(e.to);
        chains.push(chain);
    }
    // The walls of each group, in each rank of its frame
    let walls = rank.len();
    let mut wall = Vec::new();
    for g in 0..groups {
        let (t, b) = span(g, &rank);
        for r in t..=b {
            for right in [false, true] {
                rank.push(r);
                width.push(1);
                home.push(g);
                wall.push((g, right));
            }
        }
    }
    let mut up = vec![Vec::new(); rank.len()];
    let mut down = vec![Vec::new(); rank.len()];
    for chain in &chains {
        for w in chain.windows(2) {
            // The edges of a trunk give one pair from each trunk dummy.
            if w[0] >= nodes && down[w[0]].contains(&w[1]) {
                continue;
            }
            down[w[0]].push(w[1]);
            up[w[1]].push(w[0]);
        }
    }
    let mut looped = vec![0; rank.len()];
    let mut loop_label = vec![0; rank.len()];
    let mut loop_start = vec![0; rank.len()];
    let under = under(&dag.loops, nest.nodes, &dag.notes);
    for ((v, _, labels), under) in dag.loops.iter().zip(under) {
        let across = |l: Option<(usize, usize)>| l.map_or(0, |l| l.0);
        looped[*v] += 1;
        loop_start[*v] += labels.start.map_or(0, |l| l.0 + 1);
        match under {
            // A free cell, the labels between the ports, the second port
            true => {
                let middle = labels.middle.map(|l| l.0);
                loop_start[*v] += between(across(labels.end), middle) + 2;
            }
            false => {
                loop_label[*v] = loop_label[*v]
                    .max(across(labels.middle))
                    .max(across(labels.end));
            }
        }
    }
    let mut loop_before = vec![false; rank.len()];
    // The loops of a group with a note after it go around its side before
    // it.
    for n in dag.notes.iter().filter(|n| n.after) {
        if let Some(g) = n.group {
            loop_before[nest.bottom(g)] = true;
        }
    }
    // The right wall of a group with a loop keeps the columns of the loop
    // after it in each rank, or the left wall before it.
    for (k, &(g, right)) in wall.iter().enumerate() {
        let b = nest.bottom(g);
        if right != loop_before[b] {
            looped[walls + k] = looped[b];
            loop_label[walls + k] = loop_label[b];
            loop_before[walls + k] = loop_before[b];
        }
    }
    let mut beside = vec![None; rank.len()];
    let mut reach = vec![[0, 0]; rank.len()];
    let mut seen = vec![[false, false]; rank.len()];
    let mut far = Vec::with_capacity(dag.notes.len());
    // A note beside a group stands next to the wall of the group in its
    // rank.
    let mut notes = dag.notes;
    for n in notes.iter_mut() {
        let Some(g) = n.group else { continue };
        let found = (walls..rank.len())
            .find(|&u| wall[u - walls] == (g, n.after) && rank[u] == rank[n.node]);
        n.target = found.unwrap_or(n.target);
    }
    for n in &notes {
        beside[n.node] = Some(n.target);
        loop_before[n.target] |= n.after && n.group.is_none();
        let side = usize::from(n.after);
        if seen[n.target][side] {
            far.push(Some(reach[n.target][side]));
            reach[n.target][side] += 1;
        } else {
            seen[n.target][side] = true;
            far.push(None);
        }
    }
    Layered {
        nodes,
        walls,
        wall,
        home,
        nest,
        width,
        cells: dag.cells,
        gap: dag.gap,
        ranks: rank.iter().max().map_or(0, |&r| r + 1),
        rank,
        up,
        down,
        edges: dag.edges,
        unranked: dag.unranked,
        beside,
        far,
        reach,
        notes,
        loops: dag.loops,
        looped,
        loop_label,
        loop_start,
        loop_before,
        chains,
        labels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layered::acyclic::acyclic;
    use crate::core::layered::rank::{rank, Ranked};
    use crate::core::layered::testing::graph;

    #[test]
    fn a_long_edge_gets_one_dummy_in_each_rank_between_its_ends() {
        let l = normalize(rank(acyclic(&graph(4, &[(0, 1), (1, 2), (2, 3), (0, 3)]))));
        assert_eq!(l.chains[3], [0, 4, 5, 3]);
        assert_eq!(&l.rank[4..], [1, 2]);
        assert_eq!(&l.width[4..], [1, 1]);
        assert_eq!(l.down[0], [1, 4]);
        assert_eq!(l.up[3], [2, 5]);
        assert_eq!(l.ranks, 4);
    }

    #[test]
    fn parallel_edges_keep_one_entry_each() {
        let l = normalize(rank(acyclic(&graph(2, &[(0, 1), (0, 1)]))));
        assert_eq!(l.down[0], [1, 1]);
    }

    /// 0 -> 2 and 1 -> 2 share the dummy in rank 2. 0 -> 2 has its own
    /// dummy in rank 1, where 1 stands.
    #[test]
    fn long_edges_to_one_target_share_a_trunk() {
        let dag = acyclic(&graph(3, &[(0, 2), (1, 2)]));
        let l = normalize(Ranked {
            dag,
            rank: vec![0, 1, 3],
        });
        assert_eq!(l.chains[0], [0, 3, 4, 2]);
        assert_eq!(l.chains[1], [1, 4, 2]);
        assert_eq!(l.up[4], [3, 1]);
        assert_eq!(l.down[4], [2]);
    }
}
