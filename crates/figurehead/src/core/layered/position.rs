//! Stage 7: the column of each unit across the ranks, by the method of
//! Brandes and Köpf (2001), as dagre does it, in whole cells.
//!
//! The column of a unit is its port column: the middle column of a node
//! (`left + width / 2`), or the line column of a dummy. Four alignments
//! (up or down, left or right) put each unit in a vertical block with a
//! median neighbour, and pack the blocks as close as the gaps allow. The
//! result is the mean of the two middle values of the four columns.

use super::normalize::Layered;
use super::order::Ordered;
use super::ports::overflow;

/// The output of stage 7
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Positioned {
    pub ordered: Ordered,
    /// The port column of each unit. The left column of a unit is
    /// `x - width / 2`. The least left column is 0.
    pub x: Vec<usize>,
}

pub(crate) fn position(ordered: Ordered) -> Positioned {
    let l = &ordered.layered;
    let n = l.rank.len();
    let mut pos = vec![0; n];
    for layer in &ordered.layers {
        for (p, &u) in layer.iter().enumerate() {
            pos[u] = p;
        }
    }
    let unique = |near: &Vec<Vec<usize>>| -> Vec<Vec<usize>> {
        near.iter()
            .map(|list| {
                let mut list = list.clone();
                list.sort_unstable();
                list.dedup();
                list
            })
            .collect()
    };
    let (mut up, mut down) = (unique(&l.up), unique(&l.down));
    // A wall is one block: each wall aligns with the wall above it.
    for (k, &(g, right)) in l.wall.iter().enumerate() {
        let u = l.walls + k;
        if l.rank[u] > l.rank[l.nest.top(g)] {
            let above = u - 2;
            debug_assert_eq!(l.wall[above - l.walls], (g, right));
            up[u].push(above);
            down[above].push(u);
        }
    }
    let mut conflicts = type1_conflicts(&ordered.layers, &up, l.nodes, &pos);
    conflicts.extend(wall_conflicts(&ordered.layers, &up, l.walls, &pos));
    conflicts.sort_unstable();
    conflicts.dedup();
    // The columns beside each node for its edges on its sides across the
    // ranks (see `ports::overflow`), on each side of it
    let aside: Vec<usize> = overflow(l)
        .iter()
        .map(|o| match o[0].max(o[1]) {
            0 => 0,
            o => o + 1,
        })
        .collect();
    let sep = |a: usize, b: usize| {
        (l.width[a].div_ceil(2) + l.width[b] / 2 + gap(l, &aside, a, b)) as i64
    };

    let mut xss: Vec<Vec<i64>> = Vec::with_capacity(4);
    for downward in [false, true] {
        for right in [false, true] {
            let mut layers = ordered.layers.clone();
            if downward {
                layers.reverse();
            }
            if right {
                layers.iter_mut().for_each(|layer| layer.reverse());
            }
            let near = if downward { &down } else { &up };
            let root = align(&layers, near, &conflicts, n);
            let xs = if right {
                let xs = compact(&layers, &root, |a, b| sep(b, a));
                xs.into_iter().map(|x| -x).collect()
            } else {
                compact(&layers, &root, sep)
            };
            xss.push(xs);
        }
    }

    // Shift each alignment onto the narrowest one: the left alignments at
    // its least column, the right ones at its greatest column.
    let half = |u: usize| (l.width[u] / 2) as i64;
    let extent = |xs: &[i64]| {
        let lo = (0..n).map(|u| xs[u] - half(u)).min().unwrap_or(0);
        let hi = (0..n)
            .map(|u| xs[u] - half(u) + l.width[u] as i64)
            .max()
            .unwrap_or(0);
        hi - lo
    };
    let narrow = (0..4).min_by_key(|&k| (extent(&xss[k]), k)).unwrap_or(0);
    let bounds = |xs: &[i64]| {
        let lo = xs.iter().copied().min().unwrap_or(0);
        (lo, xs.iter().copied().max().unwrap_or(0))
    };
    let (lo, hi) = bounds(&xss[narrow]);
    for (k, xs) in xss.iter_mut().enumerate() {
        let (a, b) = bounds(xs);
        let delta = if k % 2 == 0 { lo - a } else { hi - b };
        xs.iter_mut().for_each(|x| *x += delta);
    }

    // The mean of the two middle values. Each alignment keeps each gap, so
    // the sorted values and their mean (rounded down) keep it too.
    let mut x: Vec<i64> = (0..n)
        .map(|u| {
            let mut v = [xss[0][u], xss[1][u], xss[2][u], xss[3][u]];
            v.sort_unstable();
            (v[1] + v[2]).div_euclid(2)
        })
        .collect();
    // The loops before a node take cells before it.
    let before = |u: usize| {
        let aside = aside.get(u).copied().unwrap_or(0);
        (if l.loop_before[u] { loop_room(l, u) } else { 0 } + aside) as i64
    };
    let left = (0..n)
        .map(|u| x[u] - half(u) - before(u))
        .min()
        .unwrap_or(0);
    x.iter_mut().for_each(|x| *x -= left);
    Positioned {
        x: x.into_iter().map(|x| x as usize).collect(),
        ordered,
    }
}

/// The free cells between unit `a` and the next unit `b` of its layer.
/// The self loops of `a` go around its side after it: one column for
/// each loop, and one more, and the label of a loop after them.
fn gap(l: &Layered, aside: &[usize], a: usize, b: usize) -> usize {
    let base = base_gap(l, a, b);
    let after = if l.loop_before[a] { 0 } else { loop_room(l, a) };
    let before = if l.loop_before[b] { loop_room(l, b) } else { 0 };
    let room = |u: usize| aside.get(u).copied().unwrap_or(0);
    match after + before + room(a) + room(b) {
        0 => base,
        room => base.max(1) + room,
    }
}

/// The cells of the self loops of unit `u` beside it: one column for
/// each loop, and one more, and the label of a loop after them
fn loop_room(l: &Layered, u: usize) -> usize {
    match (l.looped[u], l.loop_label[u]) {
        (0, _) => 0,
        (loops, 0) => loops + 1,
        (loops, label) => loops + 1 + label + 1,
    }
}

fn base_gap(l: &Layered, a: usize, b: usize) -> usize {
    let nest = &l.nest;
    let wall = |u: usize| (u >= l.walls).then(|| l.wall[u - l.walls]);
    // The padding inside a wall; a title on the left wall needs its rows.
    let inside = |g: usize| {
        let title = if nest.title_on_wall {
            nest.title[g].h
        } else {
            0
        };
        nest.padding.max(title)
    };
    match (wall(a), wall(b)) {
        (Some((g, false)), _) if nest.within(l.home[b], g) => {
            // The title on the border of the top or the bottom unit
            if !nest.title_on_wall && b == nest.title_unit(g) {
                inside(g).max(nest.title[g].w)
            } else {
                inside(g)
            }
        }
        (_, Some((g, true))) if nest.within(l.home[a], g) => inside(g),
        // A note and its target keep room for the line between them
        // (3 cells: a jog needs a middle column)
        _ if l.beside[a] == Some(b) || l.beside[b] == Some(a) => l.gap.max(3),
        _ if a < nest.nodes && b < nest.nodes => l.gap,
        _ => 1,
    }
}

/// The segments that cross a wall: they do not align, so that each wall
/// stays one straight block. Each pair is `(upper, lower)`.
fn wall_conflicts(
    layers: &[Vec<usize>],
    up: &[Vec<usize>],
    walls: usize,
    pos: &[usize],
) -> Vec<(usize, usize)> {
    let mut conflicts = Vec::new();
    for w in layers.windows(2) {
        let segments = w[1]
            .iter()
            .flat_map(|&s| up[s].iter().map(move |&u| (u, s)));
        let walled: Vec<(usize, usize)> = segments
            .clone()
            .filter(|&(u, s)| u >= walls && s >= walls)
            .map(|(u, s)| (pos[u], pos[s]))
            .collect();
        if walled.is_empty() {
            continue;
        }
        for (u, s) in segments.filter(|&(u, s)| u < walls || s < walls) {
            if walled.iter().any(|&(a, b)| (pos[u] < a) != (pos[s] < b)) {
                conflicts.push((u, s));
            }
        }
    }
    conflicts
}

/// The type 1 conflicts: an edge between two dummies (an inner segment)
/// crosses another edge. The other edge then does not align, so that the
/// long edge stays straight. Each conflict is a pair `(upper, lower)`.
fn type1_conflicts(
    layers: &[Vec<usize>],
    up: &[Vec<usize>],
    nodes: usize,
    pos: &[usize],
) -> Vec<(usize, usize)> {
    let dummy = |u: usize| u >= nodes;
    let mut conflicts = Vec::new();
    for w in layers.windows(2) {
        let (above, layer) = (&w[0], &w[1]);
        let (mut k0, mut scan) = (0, 0);
        for (i, &v) in layer.iter().enumerate() {
            let inner = dummy(v)
                .then(|| up[v].iter().find(|&&u| dummy(u)))
                .flatten();
            let k1 = inner.map_or(above.len(), |&u| pos[u]);
            if inner.is_none() && i + 1 < layer.len() {
                continue;
            }
            for &s in &layer[scan..=i] {
                for &u in &up[s] {
                    if (pos[u] < k0 || k1 < pos[u]) && !(dummy(u) && dummy(s)) {
                        conflicts.push((u, s));
                    }
                }
            }
            (scan, k0) = (i + 1, k1);
        }
    }
    conflicts
}

/// The root of the block of each unit. Each unit, in layer order, joins
/// the block of a median neighbour in the layer before, if that keeps the
/// blocks in order and the edge has no conflict.
fn align(
    layers: &[Vec<usize>],
    near: &[Vec<usize>],
    conflicts: &[(usize, usize)],
    n: usize,
) -> Vec<usize> {
    let mut pos = vec![0; n];
    for layer in layers {
        for (p, &u) in layer.iter().enumerate() {
            pos[u] = p;
        }
    }
    let conflict = |a: usize, b: usize| {
        conflicts.binary_search(&(a, b)).is_ok() || conflicts.binary_search(&(b, a)).is_ok()
    };
    let mut root: Vec<usize> = (0..n).collect();
    let mut aligned = vec![false; n];
    let mut ws = Vec::new();
    for layer in layers {
        // The position of the last neighbour that a unit of this layer took
        let mut last: Option<usize> = None;
        for &v in layer {
            ws.clear();
            ws.extend_from_slice(&near[v]);
            if ws.is_empty() {
                continue;
            }
            ws.sort_unstable_by_key(|&w| pos[w]);
            let mid = ws.len() - 1;
            for &w in &ws[mid / 2..=mid.div_ceil(2)] {
                if !aligned[v] && last.is_none_or(|p| p < pos[w]) && !conflict(v, w) {
                    // `w` may lead a block already: a later neighbour cannot take it.
                    aligned[v] = true;
                    root[v] = root[w];
                    last = Some(pos[w]);
                }
            }
        }
    }
    root
}

/// The least columns for the blocks, then each block as far right as its
/// right neighbours allow. `sep(a, b)` is the least distance from `a` to
/// the next unit `b` of its layer.
fn compact(layers: &[Vec<usize>], root: &[usize], sep: impl Fn(usize, usize) -> i64) -> Vec<i64> {
    let n = root.len();
    let mut next: Vec<Vec<(usize, i64)>> = vec![Vec::new(); n];
    let mut prev: Vec<Vec<(usize, i64)>> = vec![Vec::new(); n];
    let mut waiting = vec![0usize; n];
    for layer in layers {
        for w in layer.windows(2) {
            let (a, b) = (root[w[0]], root[w[1]]);
            let s = sep(w[0], w[1]);
            next[a].push((b, s));
            prev[b].push((a, s));
            waiting[b] += 1;
        }
    }
    // The blocks in an order where each block comes after its left neighbours
    let mut topo: Vec<usize> = (0..n)
        .filter(|&u| root[u] == u && waiting[u] == 0)
        .collect();
    let mut i = 0;
    while let Some(&a) = topo.get(i) {
        i += 1;
        for &(b, _) in &next[a] {
            waiting[b] -= 1;
            if waiting[b] == 0 {
                topo.push(b);
            }
        }
    }
    debug_assert_eq!(
        topo.len(),
        (0..n).filter(|&u| root[u] == u).count(),
        "the blocks have a cycle"
    );
    let mut xs = vec![0i64; n];
    for &b in &topo {
        xs[b] = prev[b].iter().map(|&(a, s)| xs[a] + s).max().unwrap_or(0);
    }
    for &a in topo.iter().rev() {
        if let Some(most) = next[a].iter().map(|&(b, s)| xs[b] - s).min() {
            xs[a] = xs[a].max(most);
        }
    }
    (0..n).map(|u| xs[root[u]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layered::acyclic::acyclic;
    use crate::core::layered::normalize::normalize;
    use crate::core::layered::order::order;
    use crate::core::layered::rank::{rank, Ranked};
    use crate::core::layered::testing::graph;

    fn positioned(n: usize, edges: &[(usize, usize)]) -> Positioned {
        position(order(normalize(rank(acyclic(&graph(n, edges))))))
    }

    /// The test graphs have boxes 5 cells wide and a gap of 2.
    #[test]
    fn a_chain_stands_in_one_column() {
        let p = positioned(3, &[(0, 1), (1, 2)]);
        assert_eq!(p.x, [2, 2, 2]);
    }

    #[test]
    fn two_children_center_their_parent() {
        let p = positioned(3, &[(0, 1), (0, 2)]);
        assert_eq!(p.x[2] - p.x[1], 7);
        // The midpoint is 3.5 columns from each child: either cell is the middle.
        assert!((2 * p.x[0]).abs_diff(p.x[1] + p.x[2]) <= 1, "{:?}", p.x);
    }

    #[test]
    fn dummies_stand_two_columns_apart() {
        let mut dag = acyclic(&graph(4, &[(0, 2), (0, 3), (1, 2), (1, 3)]));
        dag.edges.iter_mut().for_each(|e| e.share = None);
        let p = position(order(normalize(Ranked {
            dag,
            rank: vec![0, 0, 2, 2],
        })));
        let layer = &p.ordered.layers[1];
        assert_eq!(layer.len(), 4);
        for w in layer.windows(2) {
            assert!(p.x[w[1]] >= p.x[w[0]] + 2, "{layer:?} {:?}", p.x);
        }
    }

    #[test]
    fn a_long_edge_is_straight() {
        let p = positioned(4, &[(0, 1), (1, 2), (2, 3), (0, 3)]);
        let chain = &p.ordered.layered.chains[3];
        assert_eq!(p.x[chain[1]], p.x[chain[2]]);
    }
}
