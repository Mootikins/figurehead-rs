//! Stage 5: the order of the units in each rank.
//!
//! The barycenter sweeps go down and up until 4 sweeps in a row give no
//! fewer crossings. Then a transpose pass swaps two neighbours in a rank
//! while the swap removes crossings. A dummy is a unit like a node, so a
//! long edge goes between the nodes of a rank, where its neighbours put it.
//!
//! With groups, each rank is a tree of blocks: the units of a group stand
//! together, between its left and its right wall, with its top or bottom
//! unit first (`arrange`). A block sorts by the mean of its units, but two
//! groups of one container keep one order in all ranks (the order of the
//! first walk), so that their frames do not cross. The transpose pass
//! swaps only two units of one container.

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
    let (mut layers, fixed) = first_order(&layered);
    // The notes stand next to their targets at the end.
    for layer in &mut layers {
        layer.retain(|&u| layered.beside[u].is_none());
    }
    let grouped = (!layered.nest.parent.is_empty()).then_some(&fixed[..]);
    let mut pos = vec![0; layered.rank.len()];
    let mut best = layers.clone();
    let mut best_count = crossings(&layers, &layered.down, &mut pos);
    let (mut sweep, mut calm) = (0, 0);
    while calm < CALM_SWEEPS && best_count > 0 {
        if sweep % 2 == 0 {
            for r in 1..layers.len() {
                place(&layers[r - 1], &mut pos);
                sort(&mut layers[r], &layered.up, &pos, &layered, grouped);
            }
        } else {
            for r in (0..layers.len().saturating_sub(1)).rev() {
                place(&layers[r + 1], &mut pos);
                sort(&mut layers[r], &layered.down, &pos, &layered, grouped);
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
    if grouped.is_some() {
        keep_sides(&mut best, &layered, &mut pos);
    }
    for note in &layered.notes {
        let layer = &mut best[layered.rank[note.target]];
        let at = layer
            .iter()
            .position(|&u| u == note.target)
            .expect("a target in its rank");
        layer.insert(at + usize::from(note.after), note.node);
    }
    let crossings = crossings(&best, &layered.down, &mut pos);
    Ordered {
        layered,
        layers: best,
        crossings,
    }
}

/// Sort a layer by the barycenters of its units: in blocks if the graph
/// has groups, with the fixed order of the groups (`grouped`)
fn sort(
    layer: &mut Vec<usize>,
    near: &[Vec<usize>],
    pos: &[usize],
    l: &Layered,
    grouped: Option<&[usize]>,
) {
    match grouped {
        Some(fixed) => {
            let key = |u: usize| {
                let n = &near[u];
                (!n.is_empty()).then(|| (n.iter().map(|&w| pos[w]).sum(), n.len()))
            };
            arrange(layer, l, key, fixed);
        }
        None => sort_layer(layer, near, pos),
    }
}

/// A barycenter as a fraction: the sum and the count of the positions
type Key = (usize, usize);

/// One part of a block: a unit, or the block of a group
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Unit(usize),
    Group(usize),
}

/// Order `layer` as a tree of blocks. In each container, the items with a
/// key sort by the key `sum / count` (a block sums the keys of its units),
/// and the items without a key keep their places. Equal keys keep their
/// order. A block is its left wall, its top or bottom unit, its items and
/// its right wall. The blocks of the groups of one container stand in the
/// order `fixed` (a place for each group), in the places that they take.
fn arrange(
    layer: &mut Vec<usize>,
    l: &Layered,
    key: impl Fn(usize) -> Option<(usize, usize)>,
    fixed: &[usize],
) {
    let groups = l.nest.parent.len();
    let mut items: Vec<Vec<Item>> = vec![Vec::new(); groups + 1];
    // The walls and the border unit of each group in this layer
    let mut ends: Vec<[Option<usize>; 3]> = vec![[None; 3]; groups];
    let mut present = vec![false; groups];
    for &u in layer.iter() {
        let (c, item) = if u >= l.walls {
            let (g, right) = l.wall[u - l.walls];
            ends[g][if right { 2 } else { 0 }] = Some(u);
            (g, None)
        } else if let Some((g, _)) = l.nest.border(u) {
            ends[g][1] = Some(u);
            (g, None)
        } else {
            (l.home[u], Some(Item::Unit(u)))
        };
        items[c].extend(item);
        // Each group around the unit is an item of its parent.
        let mut c = c;
        while c < groups && !present[c] {
            present[c] = true;
            let p = l.nest.parent[c].unwrap_or(groups);
            items[p].push(Item::Group(c));
            c = p;
        }
    }
    let mut out = Vec::with_capacity(layer.len());
    sort_block(groups, &mut items, &ends, &key, fixed, &mut out);
    *layer = out;
}

/// Sort the items of container `c`, write its units to `out`, and return
/// the sum and the count of its keys
fn sort_block(
    c: usize,
    items: &mut [Vec<Item>],
    ends: &[[Option<usize>; 3]],
    key: &impl Fn(usize) -> Option<(usize, usize)>,
    fixed: &[usize],
    out: &mut Vec<usize>,
) -> (usize, usize) {
    let list = std::mem::take(&mut items[c]);
    let list_kind = list.clone();
    // The units of each item, written to a scratch list, and their keys
    let mut parts: Vec<(Vec<usize>, Option<Key>)> = Vec::with_capacity(list.len());
    let mut total = (0, 0);
    for item in list {
        let mut units = Vec::new();
        let k = match item {
            Item::Unit(u) => {
                units.push(u);
                key(u)
            }
            Item::Group(g) => {
                units.extend(ends[g][0]);
                units.extend(ends[g][1]);
                let k = sort_block(g, items, ends, key, fixed, &mut units);
                units.extend(ends[g][2]);
                (k.1 > 0).then_some(k)
            }
        };
        if let Some((sum, n)) = k {
            total = (total.0 + sum, total.1 + n);
        }
        parts.push((units, k));
    }
    // The items with a key sort into the places of the items with a key.
    let slots: Vec<usize> = (0..parts.len()).filter(|&i| parts[i].1.is_some()).collect();
    let mut keyed: Vec<usize> = slots.clone();
    // u128: the products cannot overflow on a 32-bit target.
    keyed.sort_by(|&a, &b| {
        let ((sa, na), (sb, nb)) = (
            parts[a].1.unwrap_or_default(),
            parts[b].1.unwrap_or_default(),
        );
        (sa as u128 * nb as u128)
            .cmp(&(sb as u128 * na as u128))
            .then(a.cmp(&b))
    });
    let mut order: Vec<usize> = (0..parts.len()).collect();
    for (slot, k) in slots.into_iter().zip(keyed) {
        order[slot] = k;
    }
    // The groups take the places of the groups, in their fixed order.
    let group = |i: usize| match list_kind[i] {
        Item::Group(g) => Some(g),
        Item::Unit(_) => None,
    };
    let places: Vec<usize> = (0..order.len())
        .filter(|&p| group(order[p]).is_some())
        .collect();
    let mut blocks: Vec<usize> = places.iter().map(|&p| order[p]).collect();
    blocks.sort_by_key(|&i| group(i).map(|g| fixed[g]));
    for (p, i) in places.into_iter().zip(blocks) {
        order[p] = i;
    }
    for i in order {
        out.append(&mut parts[i].0);
    }
    total
}

/// Keep each dummy (and each unit with one unit above it) on the side of
/// a group where the unit above it is,
/// rank after rank from the top: a line between two parts outside a group
/// goes around it, never across its walls. A dummy moves next to the
/// block of the group on that side; the other items keep their order.
fn keep_sides(layers: &mut [Vec<usize>], l: &Layered, pos: &mut [usize]) {
    for r in 1..layers.len() {
        place(&layers[r - 1], pos);
        let above: Vec<bool> = {
            let mut a = vec![false; l.rank.len()];
            layers[r - 1].iter().for_each(|&u| a[u] = true);
            a
        };
        let len = layers[r].len();
        sort_sides(&mut layers[r][..], 0..len, l, pos, &above);
    }
}

/// `keep_sides` for the items of one container: `range` of `layer`
fn sort_sides(
    layer: &mut [usize],
    range: std::ops::Range<usize>,
    l: &Layered,
    pos: &[usize],
    above: &[bool],
) {
    // The items: (first, end) of each unit or block, and the group of a block
    let mut items: Vec<(usize, usize, Option<usize>)> = Vec::new();
    let mut i = range.start;
    while i < range.end {
        let u = layer[i];
        match (u >= l.walls).then(|| l.wall[u - l.walls]) {
            Some((g, false)) => {
                let end = (i + 1..range.end)
                    .find(|&j| layer[j] >= l.walls && l.wall[layer[j] - l.walls] == (g, true))
                    .expect("a block ends with its right wall")
                    + 1;
                items.push((i, end, Some(g)));
                i = end;
            }
            _ => {
                items.push((i, i + 1, None));
                i += 1;
            }
        }
    }
    // The blocks of the groups that are also in the rank above: their left
    // wall above
    let left_above = |start: usize| {
        let wall = layer[start];
        // The same wall one rank above is the unit before it in `wall`
        let k = wall - l.walls;
        (k >= 2 && l.wall[k - 2] == l.wall[k] && above[wall - 2]).then(|| pos[wall - 2])
    };
    let blocks: Vec<(usize, usize)> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.2.is_some())
        .filter_map(|(k, item)| left_above(item.0).map(|p| (k, p)))
        .collect();
    if !blocks.is_empty() {
        // The key of each item: 2 * b + 1 for the b-th block; for a dummy
        // under a unit on the left of b blocks (and on the right of the
        // others), 2 * b; for another item, its place among the blocks.
        // A unit with one unit above it (all its edges up from one unit)
        let single = |u: usize| !l.up[u].is_empty() && l.up[u].iter().all(|&w| w == l.up[u][0]);
        let mut keys = Vec::with_capacity(items.len());
        let mut before = 0;
        for (k, item) in items.iter().enumerate() {
            let u = layer[item.0];
            let key = if blocks.iter().any(|b| b.0 == k) {
                before += 1;
                2 * before - 1
            } else if u < l.walls && l.nest.border(u).is_none() && single(u) {
                let w = l.up[u][0];
                2 * blocks.iter().filter(|b| pos[w] > b.1).count()
            } else {
                2 * before
            };
            keys.push(key);
        }
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|&k| keys[k]);
        let old: Vec<usize> = layer[range.clone()].to_vec();
        let mut at = range.start;
        for k in order {
            let (a, b, _) = items[k];
            let part = &old[a - range.start..b - range.start];
            layer[at..at + part.len()].copy_from_slice(part);
            items[k].0 = at;
            items[k].1 = at + part.len();
            at += part.len();
        }
    }
    // The contents of each block
    for &(a, b, group) in &items {
        if group.is_some() {
            // The left wall, a top or bottom unit, the items, the right wall
            let first = a + 1 + usize::from(l.nest.border(layer[a + 1]).is_some());
            sort_sides(layer, first..b - 1, l, pos, above);
        }
    }
}

fn place(layer: &[usize], pos: &mut [usize]) {
    for (p, &v) in layer.iter().enumerate() {
        pos[v] = p;
    }
}

/// The start order: a depth-first walk down the edges from each unit in
/// rank order. A unit goes to the end of its rank when the walk reaches it.
/// Also the fixed order of the groups: the order in which the walk meets
/// them, rank after rank.
fn first_order(layered: &Layered) -> (Vec<Vec<usize>>, Vec<usize>) {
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
    let groups = layered.nest.parent.len();
    let mut fixed = vec![usize::MAX; groups];
    let mut next = 0;
    for &u in layers.iter().flatten() {
        for g in layered.nest.up(layered.home[u]).filter(|&g| g < groups) {
            if fixed[g] == usize::MAX {
                fixed[g] = next;
                next += 1;
            }
        }
    }
    if groups > 0 {
        // Each unit keeps the place of the walk in its block.
        let mut at = vec![0; layered.rank.len()];
        layers.iter().for_each(|layer| place(layer, &mut at));
        for layer in &mut layers {
            arrange(layer, layered, |u| Some((at[u], 1)), &fixed);
        }
    }
    (layers, fixed)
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
                // Only two plain units of one container swap.
                let fixed = |u: usize| u >= layered.walls || layered.nest.border(u).is_some();
                if fixed(u) || fixed(v) || layered.home[u] != layered.home[v] {
                    continue;
                }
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

    /// The transpose pass alone, with no sweep, swaps two neighbours
    /// whose edges cross.
    #[test]
    fn transpose_swaps_neighbours_that_cross() {
        let l = normalize(rank(acyclic(&graph(4, &[(0, 2), (1, 3)]))));
        let mut layers = vec![vec![0, 1], vec![3, 2]];
        let mut pos = vec![0; 4];
        transpose(&mut layers, &l, &mut pos);
        assert_eq!(crossings(&layers, &l.down, &mut pos), 0);
    }
}
