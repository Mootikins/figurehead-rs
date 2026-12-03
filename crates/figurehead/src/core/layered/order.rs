//! Stage 5: the order of the units in each rank.
//!
//! The barycenter sweeps go down and up until 4 sweeps in a row give no
//! fewer crossings. Then a transpose pass swaps two neighbours in a rank
//! while the swap removes crossings. A dummy is a unit like a node, so a
//! long edge goes between the nodes of a rank, where its neighbours put it.

use super::normalize::Layered;
use crate::core::graph::{crossings, sort_layer};

/// The output of stage 5
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ordered {
    pub layered: Layered,
    /// The units of each rank, from left to right
    pub layers: Vec<Vec<usize>>,
    /// The number of edge crossings between adjacent ranks
    pub crossings: usize,
}

/// The number of sweeps in a row without a gain that stops the sweeps
const CALM_SWEEPS: usize = 4;

pub(crate) fn order(layered: Layered) -> Ordered {
    let mut layers = first_order(&layered);
    let mut pos = vec![0; layered.rank.len()];
    let mut best = layers.clone();
    let mut best_count = crossings(&layers, &layered.down, &mut pos);
    let (mut sweep, mut calm) = (0, 0);
    while calm < CALM_SWEEPS && best_count > 0 {
        if sweep % 2 == 0 {
            for r in 1..layers.len() {
                place(&layers[r - 1], &mut pos);
                sort_layer(&mut layers[r], &layered.up, &pos);
            }
        } else {
            for r in (0..layers.len().saturating_sub(1)).rev() {
                place(&layers[r + 1], &mut pos);
                sort_layer(&mut layers[r], &layered.down, &pos);
            }
        }
        let count = crossings(&layers, &layered.down, &mut pos);
        if count < best_count {
            best_count = count;
            best.clone_from(&layers);
            calm = 0;
        } else {
            calm += 1;
        }
        sweep += 1;
    }
    transpose(&mut best, &layered, &mut pos);
    let crossings = crossings(&best, &layered.down, &mut pos);
    Ordered {
        layered,
        layers: best,
        crossings,
    }
}

fn place(layer: &[usize], pos: &mut [usize]) {
    for (p, &v) in layer.iter().enumerate() {
        pos[v] = p;
    }
}

/// The start order: a depth-first walk down the edges from each unit in
/// rank order. A unit goes to the end of its rank when the walk reaches it.
fn first_order(layered: &Layered) -> Vec<Vec<usize>> {
    let mut starts: Vec<usize> = (0..layered.rank.len()).collect();
    starts.sort_by_key(|&u| layered.rank[u]);
    let mut layers = vec![Vec::new(); layered.ranks];
    let mut seen = vec![false; layered.rank.len()];
    let mut stack = Vec::new();
    for s in starts {
        stack.push(s);
        while let Some(u) = stack.pop() {
            if seen[u] {
                continue;
            }
            seen[u] = true;
            layers[layered.rank[u]].push(u);
            stack.extend(layered.down[u].iter().rev().filter(|&&w| !seen[w]));
        }
    }
    layers
}

/// Swap two neighbours in a rank while the swap removes crossings. Each
/// swap lowers the total, so the passes stop.
fn transpose(layers: &mut [Vec<usize>], layered: &Layered, pos: &mut [usize]) {
    for layer in layers.iter() {
        place(layer, pos);
    }
    let mut scratch = (Vec::new(), Vec::new());
    let mut better = true;
    while better {
        better = false;
        for layer in layers.iter_mut() {
            for i in 1..layer.len() {
                let (u, v) = (layer[i - 1], layer[i]);
                let mut now = 0;
                let mut swapped = 0;
                for near in [&layered.up, &layered.down] {
                    now += pair_crossings(&near[u], &near[v], pos, &mut scratch);
                    swapped += pair_crossings(&near[v], &near[u], pos, &mut scratch);
                }
                if swapped < now {
                    layer.swap(i - 1, i);
                    (pos[u], pos[v]) = (pos[v], pos[u]);
                    better = true;
                }
            }
        }
    }
}

/// The crossings between the edges to `left` and the edges to `right`,
/// with the unit of `left` before the unit of `right`: the pairs of
/// neighbours `a` of left and `b` of right with `a` after `b`
fn pair_crossings(
    left: &[usize],
    right: &[usize],
    pos: &[usize],
    (a, b): &mut (Vec<usize>, Vec<usize>),
) -> usize {
    a.clear();
    a.extend(left.iter().map(|&u| pos[u]));
    a.sort_unstable();
    b.clear();
    b.extend(right.iter().map(|&u| pos[u]));
    b.sort_unstable();
    // For each b, the number of a after it
    let mut after = a.len();
    let mut i = 0;
    let mut count = 0;
    for &y in b.iter() {
        while i < a.len() && a[i] <= y {
            i += 1;
            after -= 1;
        }
        count += after;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layered::acyclic::acyclic;
    use crate::core::layered::normalize::normalize;
    use crate::core::layered::rank::{rank, Ranked};
    use crate::core::layered::testing::graph;

    fn ordered(n: usize, edges: &[(usize, usize)]) -> Ordered {
        order(normalize(rank(acyclic(&graph(n, edges)))))
    }

    #[test]
    fn the_sweeps_remove_a_crossing() {
        // The first walk puts 0, 1 in rank 0 and 3, 2 in rank 1: the edges cross.
        let o = ordered(4, &[(1, 2), (0, 3)]);
        assert_eq!(o.crossings, 0);
    }

    /// The long edge 1 -> 5 goes between nodes 3 and 4, not at a side.
    #[test]
    fn a_dummy_stands_between_the_nodes() {
        let dag = acyclic(&graph(6, &[(0, 3), (1, 5), (2, 4), (3, 5), (4, 5)]));
        let rank = vec![0, 0, 0, 1, 1, 2];
        let o = order(normalize(Ranked { dag, rank }));
        let dummy = o.layered.chains[1][1];
        assert_eq!(o.layers[1], [3, dummy, 4]);
        assert_eq!(o.crossings, 0);
    }

    #[test]
    fn pair_crossings_count_the_pairs_out_of_order() {
        let pos = [0, 1, 2, 3];
        let mut s = (Vec::new(), Vec::new());
        assert_eq!(pair_crossings(&[2, 3], &[0, 1], &pos, &mut s), 4);
        assert_eq!(pair_crossings(&[0, 1], &[2, 3], &pos, &mut s), 0);
        assert_eq!(pair_crossings(&[1], &[1], &pos, &mut s), 0);
    }

    /// Two units with the same barycenter: only the transpose pass sees
    /// that the swap removes the crossing of their other edges.
    #[test]
    fn transpose_swaps_neighbours_that_cross() {
        let l = normalize(rank(acyclic(&graph(4, &[(0, 2), (1, 3)]))));
        let mut layers = vec![vec![0, 1], vec![3, 2]];
        let mut pos = vec![0; 4];
        transpose(&mut layers, &l, &mut pos);
        assert_eq!(crossings(&layers, &l.down, &mut pos), 0);
    }
}
