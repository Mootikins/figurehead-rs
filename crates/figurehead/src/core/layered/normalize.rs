//! Stage 3: a chain of dummy nodes for each long edge.

use super::acyclic::DagEdge;
use super::rank::Ranked;

/// The output of stage 3. A unit is a node or a dummy: the units
/// `0..nodes` are the nodes, and the units after them are the dummies.
/// Each pair of adjacent units in a chain is one rank apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layered {
    pub nodes: usize,
    /// The size of each unit across the ranks. A dummy has a size of 1.
    pub width: Vec<usize>,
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
}

pub(crate) fn normalize(ranked: Ranked) -> Layered {
    let Ranked { dag, mut rank } = ranked;
    let nodes = rank.len();
    let mut width = dag.width;
    let mut chains = Vec::with_capacity(dag.edges.len());
    for e in &dag.edges {
        let mut chain = vec![e.from];
        for r in rank[e.from] + 1..rank[e.to] {
            chain.push(rank.len());
            rank.push(r);
            width.push(1);
        }
        chain.push(e.to);
        chains.push(chain);
    }
    let mut up = vec![Vec::new(); rank.len()];
    let mut down = vec![Vec::new(); rank.len()];
    for chain in &chains {
        for w in chain.windows(2) {
            down[w[0]].push(w[1]);
            up[w[1]].push(w[0]);
        }
    }
    Layered {
        nodes,
        width,
        gap: dag.gap,
        ranks: rank.iter().max().map_or(0, |&r| r + 1),
        rank,
        up,
        down,
        edges: dag.edges,
        chains,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layered::acyclic::acyclic;
    use crate::core::layered::rank::rank;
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
}
