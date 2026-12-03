//! The order of the units in each rank, by the barycenter method.
//!
//! A unit is a node or a lane cell of a long edge (a dummy node). Only
//! pairs between two adjacent ranks count: the placement gives a long edge
//! one dummy in each rank that it crosses, and a chain of adjacent pairs.

use super::rank::Ranked;
use super::{Graph, NodeId};

/// The number of sweeps. Even sweeps go down, odd sweeps go up.
const SWEEPS: usize = 4;

/// Sort each layer to reduce the crossings.
///
/// `layers[r]` holds the units of rank `r`, in a start order. `pairs` go
/// from a lower rank to a higher rank. The function keeps the order with
/// the fewest crossings that it finds. The tie rule is fixed: equal
/// barycenters keep their current order, and a node without a neighbour in
/// the reference layer keeps its position.
pub(super) fn order(layers: &mut [Vec<usize>], pairs: &[(usize, usize)], rank: &[usize]) {
    if layers.len() < 2 {
        return;
    }
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); rank.len()];
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); rank.len()];
    for &(a, b) in pairs {
        if rank[b] == rank[a] + 1 {
            down[a].push(b);
            up[b].push(a);
        }
    }

    let mut pos = vec![0; rank.len()];
    let mut best = layers.to_vec();
    let mut best_count = crossings(layers, &down, &mut pos);
    for sweep in 0..SWEEPS {
        if sweep % 2 == 0 {
            for r in 1..layers.len() {
                set_positions(&layers[r - 1], &mut pos);
                sort_layer(&mut layers[r], &up, &pos);
            }
        } else {
            for r in (0..layers.len() - 1).rev() {
                set_positions(&layers[r + 1], &mut pos);
                sort_layer(&mut layers[r], &down, &pos);
            }
        }
        let count = crossings(layers, &down, &mut pos);
        if count < best_count {
            best_count = count;
            best.clone_from_slice(layers);
        }
    }
    layers.clone_from_slice(&best);
}

fn set_positions(layer: &[usize], pos: &mut [usize]) {
    for (p, &v) in layer.iter().enumerate() {
        pos[v] = p;
    }
}

/// Sort `layer` by the mean position of the neighbours of each node.
///
/// The mean is a fraction `sum / count`. The function compares two
/// fractions with integers, so the result does not depend on rounding.
pub(crate) fn sort_layer(layer: &mut [usize], neighbours: &[Vec<usize>], pos: &[usize]) {
    // (node, sum, count, current position)
    let mut movable: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut slots = Vec::new();
    for (p, &v) in layer.iter().enumerate() {
        let near = &neighbours[v];
        if !near.is_empty() {
            let sum = near.iter().map(|&u| pos[u]).sum();
            movable.push((v, sum, near.len(), p));
            slots.push(p);
        }
    }
    // u128: the products cannot overflow on a 32-bit target.
    movable.sort_by(|a, b| {
        (a.1 as u128 * b.2 as u128)
            .cmp(&(b.1 as u128 * a.2 as u128))
            .then(a.3.cmp(&b.3))
    });
    for (slot, (v, ..)) in slots.into_iter().zip(movable) {
        layer[slot] = v;
    }
}

/// The number of crossings between all adjacent layers
pub(crate) fn crossings(layers: &[Vec<usize>], down: &[Vec<usize>], pos: &mut [usize]) -> usize {
    for layer in layers {
        set_positions(layer, pos);
    }
    layers
        .windows(2)
        .map(|w| {
            let mut ends: Vec<(usize, usize)> = w[0]
                .iter()
                .flat_map(|&a| down[a].iter().map(move |&b| (a, b)))
                .map(|(a, b)| (pos[a], pos[b]))
                .collect();
            ends.sort_unstable();
            inversions(ends.iter().map(|e| e.1), w[1].len())
        })
        .sum()
}

/// The number of pairs `i < j` with `values[i] > values[j]`, with a
/// Fenwick tree. Each value is less than `limit`.
fn inversions(values: impl Iterator<Item = usize>, limit: usize) -> usize {
    let mut tree = vec![0usize; limit + 1];
    let mut count = 0;
    for (seen, v) in values.enumerate() {
        // The number of seen values less than or equal to v
        let mut at_most = 0;
        let mut i = v + 1;
        while i > 0 {
            at_most += tree[i];
            i &= i - 1;
        }
        count += seen - at_most;
        let mut i = v + 1;
        while i <= limit {
            tree[i] += 1;
            i += i.isolate_lowest_one();
        }
    }
    count
}

/// Step 3: the position of each unit in its rank
pub(super) fn order_units(graph: &Graph, ranked: &Ranked) -> Vec<usize> {
    let count = graph.nodes.len();
    let mut layers = vec![Vec::new(); ranked.rank_count];
    let nodes = (0..count).filter(|&v| graph.note(NodeId(v)).is_none());
    for u in nodes.chain(count..ranked.rank.len()) {
        layers[ranked.rank[u]].push(u);
    }
    order(&mut layers, &ranked.pairs, &ranked.rank);
    put_lanes_in_slots(&mut layers, ranked, count);
    let mut pos = vec![0; ranked.rank.len()];
    for layer in &layers {
        for (p, &u) in layer.iter().enumerate() {
            pos[u] = p;
        }
    }
    pos
}

/// Move the lane cells of each rank to the sides of the nodes, in slots.
///
/// A lane keeps the slot of its cell in the rank above, so it keeps one
/// column. A new lane takes the lowest free slot on its side: the side with
/// fewer nodes before it in the barycenter order. A lane that ends frees
/// its slot for a later lane. Without slots, the lanes of overlapping long
/// edges keep one order in each rank, a new lane enters next to the nodes,
/// and the layout grows as a staircase. With slots, the width grows only
/// with the number of lanes in one rank.
///
/// Each rank then holds the left lanes (the outer slot first), the nodes in
/// their order, and the right lanes.
///
/// Known limit: a lane always stands outside all the nodes of its rank,
/// also where the barycenter order put it between two nodes. On 2000
/// random graphs this added 3 to 4 % crossings and 1 % route length; some
/// graphs get worse (one graph went from 3 to 13 crossings, and one from
/// a width of 58 to 76).
// shortcut: lanes stand only at the sides of a rank; give slots between
// the nodes too if a diagram needs fewer crossings.
fn put_lanes_in_slots(layers: &mut [Vec<usize>], ranked: &Ranked, count: usize) {
    let lane = |u: usize| u >= count;
    // The lane cells in the rank above each lane cell
    let mut above: Vec<Vec<usize>> = vec![Vec::new(); ranked.rank.len()];
    for &(a, b) in &ranked.pairs {
        if lane(a) && lane(b) && ranked.rank[b] == ranked.rank[a] + 1 {
            above[b].push(a);
        }
    }
    // (right side, slot) of each lane cell
    let mut slot: Vec<Option<(bool, usize)>> = vec![None; ranked.rank.len()];
    for layer in layers.iter_mut() {
        let mut used: Vec<(bool, usize)> = Vec::new();
        // Lanes that go on from the rank above keep their slot.
        for &u in layer.iter().filter(|&&u| lane(u)) {
            let kept = above[u].iter().filter_map(|&a| slot[a]).min();
            if let Some(s) = kept.filter(|s| !used.contains(s)) {
                slot[u] = Some(s);
                used.push(s);
            }
        }
        // New lanes take the lowest free slot of their side.
        let total = layer.iter().filter(|&&u| !lane(u)).count();
        let mut before = 0;
        for &u in layer.iter() {
            if !lane(u) {
                before += 1;
                continue;
            }
            if slot[u].is_none() {
                let right = before * 2 >= total;
                let free = (0..).find(|&k| !used.contains(&(right, k))).unwrap_or(0);
                slot[u] = Some((right, free));
                used.push((right, free));
            }
        }
        let mut left: Vec<usize> = layer
            .iter()
            .copied()
            .filter(|&u| slot[u].is_some_and(|s| !s.0))
            .collect();
        let mut right: Vec<usize> = layer
            .iter()
            .copied()
            .filter(|&u| slot[u].is_some_and(|s| s.0))
            .collect();
        left.sort_by_key(|&u| std::cmp::Reverse(slot[u]));
        right.sort_by_key(|&u| slot[u]);
        let nodes = layer.iter().copied().filter(|&u| !lane(u));
        *layer = left.into_iter().chain(nodes).chain(right).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inversions_count_the_crossed_pairs() {
        assert_eq!(inversions([0, 1, 2].into_iter(), 3), 0);
        assert_eq!(inversions([2, 1, 0].into_iter(), 3), 3);
        assert_eq!(inversions([1, 1, 0].into_iter(), 2), 2);
    }

    #[test]
    fn one_sweep_removes_a_crossing() {
        // 0 -> 3 and 1 -> 2 cross in the start order.
        let mut layers = vec![vec![0, 1], vec![2, 3]];
        order(&mut layers, &[(0, 3), (1, 2)], &[0, 0, 1, 1]);
        let mut pos = vec![0; 4];
        let down = vec![vec![3], vec![2], vec![], vec![]];
        assert_eq!(crossings(&layers, &down, &mut pos), 0);
    }

    #[test]
    fn a_node_without_neighbours_keeps_its_slot() {
        let mut layer = vec![5, 6, 7];
        let neighbours = vec![
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![1],
            vec![],
            vec![0],
        ];
        let pos = vec![0, 1, 0, 0, 0, 0, 0, 0];
        sort_layer(&mut layer, &neighbours, &pos);
        assert_eq!(layer, [7, 6, 5]);
    }

    #[test]
    fn equal_barycenters_keep_their_order() {
        let mut layer = vec![3, 2];
        let neighbours = vec![vec![], vec![], vec![0], vec![0]];
        let pos = vec![0; 4];
        sort_layer(&mut layer, &neighbours, &pos);
        assert_eq!(layer, [3, 2]);
    }

    #[test]
    fn crossings_count_pairs_between_adjacent_layers() {
        let layers = vec![vec![0, 1], vec![2, 3]];
        let down = vec![vec![3], vec![2], vec![], vec![]];
        let mut pos = vec![0; 4];
        assert_eq!(crossings(&layers, &down, &mut pos), 1);
    }
}
