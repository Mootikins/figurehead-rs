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
        keep_sides(&mut best, &layered, &fixed, &mut pos);
    }
    // The first note of a side stands next to its target, the next one
    // after it, and so on: insert them from the last.
    for note in layered.notes.iter().rev() {
        let layer = &mut best[layered.rank[note.target]];
        let at = layer
            .iter()
            .position(|&u| u == note.target)
            .expect("a target in its rank");
        layer.insert(at + usize::from(note.after), note.node);
    }
    let crossings = crossings(&best, &layered.down, &mut pos);
    if tracing::enabled!(tracing::Level::TRACE) {
        for (r, layer) in best.iter().enumerate() {
            let units: Vec<String> = layer.iter().map(|&u| layered.describe(u)).collect();
            tracing::trace!(rank = r, units = %units.join(" "), "order");
        }
    }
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
    sort_block(groups, &mut items, &ends, &key, fixed, layer);
}

/// Sort the items of container `root` and of each group in it, and write
/// the units to `out`. A work list, not a recursion: the stack does not
/// grow with the depth of the groups.
fn sort_block(
    root: usize,
    items: &mut [Vec<Item>],
    ends: &[[Option<usize>; 3]],
    key: &impl Fn(usize) -> Option<Key>,
    fixed: &[usize],
    out: &mut Vec<usize>,
) {
    let open = |c: usize, items: &mut [Vec<Item>], units: Vec<usize>| Block {
        c,
        list: std::mem::take(&mut items[c]),
        next: 0,
        parts: Vec::new(),
        units,
    };
    let mut stack = vec![open(root, items, Vec::new())];
    while let Some(top) = stack.last_mut() {
        if let Some(&item) = top.list.get(top.next) {
            top.next += 1;
            match item {
                Item::Unit(u) => top.parts.push((vec![u], key(u))),
                Item::Group(g) => {
                    // The left wall and the border unit come first.
                    let units = ends[g][..2].iter().flatten().copied().collect();
                    stack.push(open(g, items, units));
                }
            }
            continue;
        }
        let block = stack.pop().expect("a block");
        let c = block.c;
        let (mut units, total) = block.close(fixed);
        match stack.last_mut() {
            Some(parent) => {
                units.extend(ends[c][2]);
                parent.parts.push((units, (total.1 > 0).then_some(total)));
            }
            None => *out = units,
        }
    }
}

/// A container in `sort_block`: its items, the next item to read, the
/// units and the key of each item read, and the units before its items
struct Block {
    c: usize,
    list: Vec<Item>,
    next: usize,
    parts: Vec<(Vec<usize>, Option<Key>)>,
    units: Vec<usize>,
}

impl Block {
    /// The units of the block with its items in order, and the sum of
    /// the keys of its items
    fn close(mut self, fixed: &[usize]) -> (Vec<usize>, Key) {
        let parts = &mut self.parts;
        let total = parts
            .iter()
            .filter_map(|p| p.1)
            .fold((0, 0), |t, k| (t.0 + k.0, t.1 + k.1));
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
        let list = &self.list;
        let group = |i: usize| match list[i] {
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
            self.units.append(&mut parts[i].0);
        }
        (self.units, total)
    }
}

/// The most sweeps of `keep_sides`
const SIDE_SWEEPS: usize = 8;

/// Keep each line off the walls of the groups that hold neither end. In
/// a gap where a group has walls on both sides (the gap is inside its
/// frame), the two ends of each segment must stand on one side of the
/// group. Each sweep goes down the ranks and up again. In each rank, a
/// group that starts there (or ends there, up the ranks) moves to the
/// side of each other group that its lines give, and so in each rank
/// after it: two groups keep one order (`seq`). Then each unit moves to
/// the side of each group that its neighbours give, the neighbours of
/// the sweep direction first. A segment that leaves a group through its
/// wall goes to the end of its container nearest its other end.
///
/// After the sweeps, a group that stands between the two blocks of a
/// segment moves (`order_blocks`), and the units that segments join take
/// one side of each group together (`settle`).
// shortcut: three groups that each pair of them joins in one gap cannot
// all stand next to each other; one line crosses a group, and
// `foreign_frames` reports it. Route such a line around the group (in a
// gap outside its ranks) if inputs need it.
fn keep_sides(layers: &mut [Vec<usize>], l: &Layered, fixed: &[usize], pos: &mut [usize]) {
    let sides = Sides::new(l);
    let mut seq: Vec<usize> = (0..fixed.len()).collect();
    seq.sort_by_key(|&g| fixed[g]);
    let top = l.nest.parent.len();
    layers.iter().for_each(|layer| place(layer, pos));
    for sweep in 0..=SIDE_SWEEPS {
        let mut moved = false;
        for down in [true, false] {
            for k in 0..layers.len() {
                let r = if down { k } else { layers.len() - 1 - k };
                let old = layers[r].clone();
                let len = old.len();
                // The last pass only puts the groups in their order.
                let mode = (sweep < SIDE_SWEEPS).then_some(down);
                sides.sort(&mut layers[r], 0..len, top, mode, &mut seq, pos);
                if layers[r] != old {
                    moved = true;
                    place(&layers[r], pos);
                }
            }
            if sweep == SIDE_SWEEPS {
                break;
            }
        }
        if !moved {
            break;
        }
    }
    if sides.order_blocks(&mut seq, pos) {
        for layer in layers.iter_mut() {
            let len = layer.len();
            sides.sort(layer, 0..len, top, None, &mut seq, pos);
            place(layer, pos);
        }
    }
    sides.settle(layers, &seq, pos);
}

/// A union-find of (group, unit) pairs: the units of one set take one
/// side of the group. Each set counts the votes for each side: of the
/// groups and walls that fix it, and of the places that its units have.
#[derive(Default)]
struct Joined {
    index: std::collections::HashMap<(usize, usize), usize>,
    parent: Vec<usize>,
    /// [fixed left, fixed right, now left, now right]
    votes: Vec<[usize; 4]>,
}

impl Joined {
    fn entry(&mut self, key: (usize, usize), right_now: bool) -> usize {
        let next = self.parent.len();
        let k = *self.index.entry(key).or_insert(next);
        if k == next {
            self.parent.push(k);
            let mut v = [0; 4];
            v[2 + usize::from(right_now)] = 1;
            self.votes.push(v);
        }
        k
    }

    fn find(&mut self, mut k: usize) -> usize {
        while self.parent[k] != k {
            self.parent[k] = self.parent[self.parent[k]];
            k = self.parent[k];
        }
        k
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[b] = a;
            let v = self.votes[b];
            (0..4).for_each(|i| self.votes[a][i] += v[i]);
        }
    }

    fn vote(&mut self, k: usize, right: bool) {
        let root = self.find(k);
        self.votes[root][usize::from(right)] += 1;
    }

    /// True if the set of `key` takes the right side
    fn right(&mut self, key: (usize, usize)) -> Option<bool> {
        let k = *self.index.get(&key)?;
        let root = self.find(k);
        let v = self.votes[root];
        Some(if v[0] != v[1] {
            v[1] > v[0]
        } else {
            v[3] > v[2]
        })
    }
}

/// The groups of a layered graph, for `keep_sides`
struct Sides<'a> {
    l: &'a Layered,
    /// The first and the last rank of each group
    span: Vec<(usize, usize)>,
    /// The index in `l.wall` of the left wall of each group in its first rank
    base: Vec<usize>,
    /// The child groups of each container
    children: Vec<Vec<usize>>,
}

impl<'a> Sides<'a> {
    fn new(l: &'a Layered) -> Self {
        let nest = &l.nest;
        let groups = nest.parent.len();
        let span: Vec<(usize, usize)> = (0..groups)
            .map(|g| (l.rank[nest.top(g)], l.rank[nest.bottom(g)]))
            .collect();
        let mut base = Vec::with_capacity(groups);
        let mut at = 0;
        for &(t, b) in &span {
            base.push(at);
            at += 2 * (b - t + 1);
        }
        let mut children = vec![Vec::new(); groups + 1];
        for g in 0..groups {
            children[nest.parent[g].unwrap_or(groups)].push(g);
        }
        Self {
            l,
            span,
            base,
            children,
        }
    }

    /// The left wall of group `g` in rank `r`, if the group has walls there
    fn wall(&self, g: usize, r: usize) -> Option<usize> {
        let (t, b) = self.span[g];
        (t..=b)
            .contains(&r)
            .then(|| self.l.walls + self.base[g] + 2 * (r - t))
    }

    /// The child of container `c` that holds unit `u` (`Err(u)` if `c`
    /// holds the unit itself), or `None` if `c` does not hold it, or if
    /// `u` is a border of `c`
    fn item(&self, u: usize, c: usize) -> Option<Result<usize, usize>> {
        let nest = &self.l.nest;
        let home = self.l.home[u];
        if home == c {
            let plain = u < self.l.walls && nest.border(u).is_none();
            return plain.then_some(Err(u));
        }
        let mut chain = nest.up(home).take(nest.parent.len() + 1);
        let mut below = chain.next()?;
        for d in chain {
            if d == c {
                return Some(Ok(below));
            }
            below = d;
        }
        // The top level holds each unit.
        (c == nest.parent.len()).then_some(Ok(below))
    }

    /// The containers of unit `x` from its own, and the item of `x` in
    /// each: `Err(x)` the unit itself, `Ok(g)` the block of group `g`. A
    /// border of a group is in the block of the group.
    fn levels(&self, x: usize) -> Vec<(usize, Result<usize, usize>)> {
        let nest = &self.l.nest;
        let groups = nest.parent.len();
        let (mut c, mut item) = match nest.border(x) {
            Some((g, _)) => (nest.parent[g].unwrap_or(groups), Ok(g)),
            None => (self.l.home[x], Err(x)),
        };
        let mut out = vec![(c, item)];
        while c < groups {
            item = Ok(c);
            c = nest.parent[c].unwrap_or(groups);
            out.push((c, item));
        }
        out
    }

    /// The segments between two blocks of one container (`Ok(b)`), or
    /// from a block to a wall of its container that the line leaves
    /// through (`Err(true)` for the right wall), in a gap where the
    /// groups `kept` have walls on both sides: (container, block, other
    /// end, rank of the gap)
    fn block_ends(&self, pos: &[usize]) -> Vec<(usize, usize, Result<usize, bool>, usize)> {
        let l = self.l;
        let mut out = Vec::new();
        for s in 0..l.walls {
            for &u in &l.up[s] {
                let r = l.rank[u];
                let (lu, ls) = (self.levels(u), self.levels(s));
                let Some(&(c0, iu)) = lu.iter().find(|a| ls.iter().any(|b| b.0 == a.0)) else {
                    continue;
                };
                let is = ls
                    .iter()
                    .find(|b| b.0 == c0)
                    .map(|b| b.1)
                    .expect("a common container");
                if let (Ok(a), Ok(b)) = (iu, is) {
                    if a != b {
                        out.push((c0, a, Ok(b), r));
                    }
                }
                for (levels, other) in [(&lu, s), (&ls, u)] {
                    for &(c, item) in levels.iter().take_while(|a| a.0 != c0) {
                        let Ok(b) = item else { continue };
                        if self.kept(c, r) {
                            if let Some(right) =
                                self.wall(c, l.rank[other]).map(|w| pos[other] > pos[w])
                            {
                                out.push((c, b, Err(right), r));
                            }
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// True if group `g` has walls in rank `r` and in rank `r + 1`
    fn kept(&self, g: usize, r: usize) -> bool {
        self.span[g].0 <= r && self.span[g].1 > r
    }

    /// Move the groups in `seq` so that fewer groups stand between the
    /// two ends of a segment (see `block_ends`). True if `seq` changed.
    fn order_blocks(&self, seq: &mut Vec<usize>, pos: &[usize]) -> bool {
        let ends = self.block_ends(pos);
        if ends.is_empty() {
            return false;
        }
        // The kept groups between the two ends of each segment: (segment, group)
        let between = |seq: &[usize]| -> Vec<(usize, usize)> {
            let mut at = vec![0; seq.len()];
            seq.iter().enumerate().for_each(|(i, &g)| at[g] = i);
            let mut out = Vec::new();
            for (k, &(c, a, b, r)) in ends.iter().enumerate() {
                for &g in self.children[c]
                    .iter()
                    .filter(|&&g| g != a && self.kept(g, r))
                {
                    let inside = match b {
                        Ok(b) => b != g && (at[a] < at[g]) == (at[g] < at[b]),
                        Err(right) => (at[a] < at[g]) == right,
                    };
                    if inside {
                        out.push((k, g));
                    }
                }
            }
            out
        };
        let mut bad = between(seq);
        let mut changed = false;
        // Each move lowers the count, so the loop stops.
        while let Some(&(k, g)) = bad.first() {
            let (_, a, b, _) = ends[k];
            let mut best: Option<(usize, Vec<usize>)> = None;
            // Move `g` before or after each end of the segment
            let others: Vec<usize> = match b {
                Ok(b) => vec![a, b],
                Err(_) => vec![a],
            };
            for &x in &others {
                for after in [false, true] {
                    let mut next: Vec<usize> = seq.iter().copied().filter(|&h| h != g).collect();
                    let i =
                        next.iter().position(|&h| h == x).expect("a group") + usize::from(after);
                    next.insert(i, g);
                    let count = between(&next).len();
                    if count < best.as_ref().map_or(bad.len(), |b| b.0) {
                        best = Some((count, next));
                    }
                }
            }
            let Some((_, next)) = best else { break };
            *seq = next;
            bad = between(seq);
            changed = true;
        }
        changed
    }

    /// After the sweeps: the units that segments join, in a gap inside
    /// the frame of a group, take one side of the group together. A group
    /// of the same container, or a wall that the line leaves through,
    /// gives a vote for a side; else the places of the units vote.
    fn settle(&self, layers: &mut [Vec<usize>], seq: &[usize], pos: &mut [usize]) {
        let l = self.l;
        let mut at = vec![0; seq.len()];
        seq.iter().enumerate().for_each(|(i, &g)| at[g] = i);
        let right_of = |x: usize, g: usize| self.wall(g, l.rank[x]).map(|w| pos[x] > pos[w]);
        let kept = |g: usize, r: usize| self.kept(g, r);
        let mut joined = Joined::default();
        for s in 0..l.walls {
            for &u in &l.up[s] {
                let r = l.rank[u];
                let (lu, ls) = (self.levels(u), self.levels(s));
                let Some(&(c0, iu)) = lu.iter().find(|a| ls.iter().any(|b| b.0 == a.0)) else {
                    continue;
                };
                let is = ls
                    .iter()
                    .find(|b| b.0 == c0)
                    .map(|b| b.1)
                    .expect("a common container");
                for &g in self.children[c0].iter().filter(|&&g| kept(g, r)) {
                    if iu == Ok(g) || is == Ok(g) {
                        continue;
                    }
                    let key = |x: usize, joined: &mut Joined| {
                        let now = right_of(x, g).unwrap_or(false);
                        joined.entry((g, x), now)
                    };
                    match (iu, is) {
                        (Err(a), Err(b)) => {
                            let (a, b) = (key(a, &mut joined), key(b, &mut joined));
                            joined.union(a, b);
                        }
                        (Err(x), Ok(h)) | (Ok(h), Err(x)) => {
                            let k = key(x, &mut joined);
                            joined.vote(k, at[h] > at[g]);
                        }
                        _ => {}
                    }
                }
                // Below the common container, the line leaves each kept
                // group through the wall toward its other end.
                for (levels, other) in [(&lu, s), (&ls, u)] {
                    for &(c, item) in levels.iter().take_while(|a| a.0 != c0) {
                        let Err(x) = item else { continue };
                        if !kept(c, r) {
                            continue;
                        }
                        let Some(toward) = right_of(other, c) else {
                            continue;
                        };
                        for &g in self.children[c].iter().filter(|&&g| kept(g, r)) {
                            let now = right_of(x, g).unwrap_or(false);
                            let k = joined.entry((g, x), now);
                            joined.vote(k, toward);
                        }
                    }
                }
            }
        }
        if joined.parent.is_empty() {
            return;
        }
        for layer in layers.iter_mut() {
            let len = layer.len();
            self.place_units(layer, 0..len, &mut joined);
            place(layer, pos);
        }
    }

    /// Put each unit of the container in `range` of `layer` on the side of
    /// each group that `joined` gives, then the units inside each group
    /// A work list, not a recursion: the stack does not grow with the
    /// depth of the groups.
    fn place_units(&self, layer: &mut [usize], range: std::ops::Range<usize>, joined: &mut Joined) {
        let mut ranges = vec![range];
        while let Some(range) = ranges.pop() {
            self.place_in(layer, range, joined, &mut ranges);
        }
    }

    /// Put the units of the container in `range` on their sides, and add
    /// the range of each group in it to `ranges`, the first group last
    fn place_in(
        &self,
        layer: &mut [usize],
        range: std::ops::Range<usize>,
        joined: &mut Joined,
        ranges: &mut Vec<std::ops::Range<usize>>,
    ) {
        let l = self.l;
        let mut items = self.items(layer, range.clone());
        let blocks: Vec<usize> = items.iter().filter_map(|i| i.2).collect();
        if !blocks.is_empty() {
            let mut before = 0;
            let mut keys = Vec::with_capacity(items.len());
            for &(a, _, group) in &items {
                if group.is_some() {
                    before += 1;
                    keys.push(2 * before - 1);
                    continue;
                }
                let (mut lo, mut hi) = (0, blocks.len());
                for (i, &g) in blocks.iter().enumerate() {
                    match joined.right((g, layer[a])) {
                        Some(true) => lo = lo.max(i + 1),
                        Some(false) => hi = hi.min(i),
                        None => {}
                    }
                }
                let slot = if lo <= hi {
                    before.clamp(lo, hi)
                } else {
                    before
                };
                keys.push(2 * slot);
            }
            Self::reorder(layer, range.clone(), &items, &keys);
            items = self.items(layer, range);
        }
        for &(a, b, group) in items.iter().rev() {
            if group.is_some() {
                let first = a + 1 + usize::from(l.nest.border(layer[a + 1]).is_some());
                ranges.push(first..b - 1);
            }
        }
    }

    /// The slots that unit `u` of container `c` in rank `r` may take for
    /// its neighbour `w` in rank `near`: (least, greatest), where slot `s`
    /// is after `s` blocks of the container in the rank of the unit.
    /// `blocks` are the groups of the container in that rank, in order.
    fn slots(
        &self,
        c: usize,
        near: usize,
        w: usize,
        blocks: &[usize],
        pos: &[usize],
    ) -> Option<(usize, usize)> {
        let groups = self.l.nest.parent.len();
        let at = |g: usize, r: usize| self.wall(g, r).map(|wall| pos[wall]);
        let Some(item) = self.item(w, c) else {
            // A border of the container gives no side. Else the line
            // leaves the container through its wall: the end of the
            // container nearest the neighbour.
            if c == groups || self.l.home[w] == c {
                return None;
            }
            let left = at(c, near)?;
            return Some(if pos[w] < left {
                (0, 0)
            } else {
                (blocks.len(), blocks.len())
            });
        };
        // The groups of the container with walls in both ranks
        let kept: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter(|&(_, &g)| self.wall(g, near).is_some())
            .map(|(i, _)| i)
            .collect();
        let place = match item {
            Err(w) => pos[w],
            Ok(g) => at(g, near).unwrap_or(pos[w]),
        };
        // The kept groups before the neighbour, and true if the neighbour
        // is in a kept group (then either side of it is good)
        let before = kept
            .iter()
            .filter(|&&i| at(blocks[i], near).is_some_and(|p| p < place))
            .count();
        let inside = matches!(item, Ok(g) if kept.iter().any(|&i| blocks[i] == g));
        let lo = before.checked_sub(1).map_or(0, |q| kept[q] + 1);
        let last = before + usize::from(inside);
        let hi = kept.get(last).copied().unwrap_or(blocks.len());
        Some((lo, hi))
    }

    /// The items of container `c` in `range` of `layer`: (first, end) of
    /// each unit or block, and the group of a block
    fn items(&self, layer: &[usize], range: std::ops::Range<usize>) -> Vec<Part> {
        let l = self.l;
        let mut items = Vec::new();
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
        items
    }

    /// Put the items of `range` in the order of their keys (a stable sort)
    fn reorder(layer: &mut [usize], range: std::ops::Range<usize>, items: &[Part], keys: &[usize]) {
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|&k| keys[k]);
        let old: Vec<usize> = layer[range.clone()].to_vec();
        let mut at = range.start;
        for k in order {
            let (a, b, _) = items[k];
            let part = &old[a - range.start..b - range.start];
            layer[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
    }

    /// The slot that the most neighbours of `units` in the first rank of
    /// `near` allow, then the most in the other; of equal slots, the one
    /// nearest `now`
    fn best(
        &self,
        c: usize,
        units: &[usize],
        near: &[(bool, usize)],
        blocks: &[usize],
        now: usize,
        pos: &[usize],
    ) -> usize {
        let l = self.l;
        let mut votes = vec![0usize; blocks.len() + 1];
        for (k, &(up, rank)) in near.iter().enumerate() {
            // The first rank outweighs each count of the other.
            let weight = if k == 0 { l.rank.len() + 1 } else { 1 };
            for &u in units.iter().filter(|&&u| u < l.walls) {
                let list = if up { &l.up[u] } else { &l.down[u] };
                for &w in list {
                    if let Some((a, b)) = self.slots(c, rank, w, blocks, pos) {
                        votes[a..=b].iter_mut().for_each(|v| *v += weight);
                    }
                }
            }
        }
        (0..votes.len())
            .max_by_key(|&s| (votes[s], std::cmp::Reverse(s.abs_diff(now))))
            .unwrap_or(now)
    }

    /// Move the items of container `c` in `range` of `layer` to their
    /// sides, then sort the inside of each group of the container.
    /// `down`: the sweep goes down (the neighbours above come first), or
    /// up; `None`: only put the groups in the order `seq`.
    /// A work list, not a recursion: the stack does not grow with the
    /// depth of the groups.
    fn sort(
        &self,
        layer: &mut [usize],
        range: std::ops::Range<usize>,
        c: usize,
        down: Option<bool>,
        seq: &mut Vec<usize>,
        pos: &[usize],
    ) {
        let mut work = vec![(range, c)];
        while let Some((range, c)) = work.pop() {
            self.sort_in(layer, range, c, down, seq, pos, &mut work);
        }
    }

    /// Sort the container `c` in `range`, and add the range of each group
    /// in it to `work`, the first group last
    #[allow(clippy::too_many_arguments)]
    fn sort_in(
        &self,
        layer: &mut [usize],
        range: std::ops::Range<usize>,
        c: usize,
        down: Option<bool>,
        seq: &mut Vec<usize>,
        pos: &[usize],
        work: &mut Vec<(std::ops::Range<usize>, usize)>,
    ) {
        let l = self.l;
        let mut items = self.items(layer, range.clone());
        let blocks = |items: &[Part]| -> Vec<usize> { items.iter().filter_map(|i| i.2).collect() };
        if items.iter().any(|i| i.2.is_some()) {
            let r = l.rank[layer[range.start]];
            // The groups in the order `seq`, in the places of the groups
            let at = |seq: &[usize], g: usize| seq.iter().position(|&h| h == g);
            let mut sorted = blocks(&items);
            sorted.sort_by_key(|&g| at(seq, g));
            let slot_keys = |items: &[Part], sorted: &[usize]| {
                let mut before = 0;
                items
                    .iter()
                    .map(|i| match i.2 {
                        Some(g) => {
                            before += 1;
                            2 * sorted.iter().position(|&h| h == g).unwrap_or(0) + 1
                        }
                        None => 2 * before,
                    })
                    .collect::<Vec<usize>>()
            };
            Self::reorder(layer, range.clone(), &items, &slot_keys(&items, &sorted));
            items = self.items(layer, range.clone());
            let near = |down: bool| {
                let (above, below) = ((true, r.wrapping_sub(1)), (false, r + 1));
                if down {
                    [above, below]
                } else {
                    [below, above]
                }
            };
            if let Some(down) = down {
                // A group that starts in this rank (ends, up the ranks)
                // goes to the side that its lines from the rank before give.
                let new: Vec<usize> = blocks(&items)
                    .into_iter()
                    .filter(|&g| {
                        if down {
                            self.span[g].0 == r
                        } else {
                            self.span[g].1 == r
                        }
                    })
                    .collect();
                for g in new {
                    let k = items.iter().position(|i| i.2 == Some(g)).expect("a block");
                    let (a, b, _) = items[k];
                    let others: Vec<usize> =
                        blocks(&items).into_iter().filter(|&h| h != g).collect();
                    let units = layer[a..b].to_vec();
                    let now = items[..k].iter().filter(|i| i.2.is_some()).count();
                    let to = self.best(c, &units, &near(down)[..1], &others, now, pos);
                    if to == now {
                        continue;
                    }
                    // The new place: next to the group it passes last
                    let place = if to > now {
                        others.get(to).map_or(items.len(), |&h| {
                            items.iter().position(|i| i.2 == Some(h)).expect("a block")
                        })
                    } else {
                        to.checked_sub(1).map_or(0, |t| {
                            1 + items
                                .iter()
                                .position(|i| i.2 == Some(others[t]))
                                .expect("a block")
                        })
                    };
                    let mut keys: Vec<usize> = (0..items.len()).map(|i| 2 * i + 1).collect();
                    keys[k] = 2 * place;
                    Self::reorder(layer, range.clone(), &items, &keys);
                    items = self.items(layer, range.clone());
                    // The order of the groups in each rank
                    seq.retain(|&h| h != g);
                    let at_seq = match others.get(to) {
                        Some(&next) => at(seq, next).unwrap_or(seq.len()),
                        None => at(seq, others[to - 1]).map_or(seq.len(), |p| p + 1),
                    };
                    seq.insert(at_seq, g);
                }
                // Each unit goes to the side that its neighbours give.
                let all = blocks(&items);
                let mut before = 0;
                let keys: Vec<usize> = items
                    .iter()
                    .map(|&(a, _, group)| {
                        if group.is_some() {
                            before += 1;
                            return 2 * before - 1;
                        }
                        2 * self.best(c, &[layer[a]], &near(down), &all, before, pos)
                    })
                    .collect();
                Self::reorder(layer, range.clone(), &items, &keys);
                items = self.items(layer, range);
            }
        }
        // The inside of each block: the left wall, a top or bottom unit,
        // the items, the right wall
        for &(a, b, group) in items.iter().rev() {
            if let Some(g) = group {
                let first = a + 1 + usize::from(l.nest.border(layer[a + 1]).is_some());
                work.push((first..b - 1, g));
            }
        }
    }
}

/// One item of a container in a layer: (first, end, the group of a block)
type Part = (usize, usize, Option<usize>);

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
