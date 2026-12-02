//! The placement stage: a rectangle for each node and each group, and a
//! lane for each long edge.
//!
//! The stage works in a frame where the ranks go down and the order in a
//! rank goes right. In this frame, "across" is the x axis and "down" is the
//! y axis. [`Frame`] turns the result into the direction of the graph.
//!
//! The steps, in order:
//!
//! 1. Notes ([`Graph::note`]) take no part in the ranks. Each note stands
//!    next to its target, in the group of its target.
//! 2. [`rank_units`]: each edge gives rank pairs. `rank::turned` breaks the
//!    cycles, and `rank::ranks` gives the longest path. An edge that crosses
//!    ranks gets one dummy unit, a lane cell, in each rank between its ends.
//! 3. [`order_units`]: `order::order` sorts the nodes and the dummies of
//!    each rank.
//! 4. [`measure`]: from the inner groups to the top level, each group packs
//!    and aligns its members across (see [`pack`]). A child group is one
//!    block for all its ranks, so the boxes of one group never overlap.
//! 5. [`rows`]: the y position of each rank. A gap between two ranks holds
//!    the borders of the groups that end above it and start below it.
//! 6. [`position`]: the positions, from the top level to the inner groups.
//!
//! The stage treats `Own` and `Row` groups as `Shared` groups. Items B12
//! and B15 of the plan add their own layout.

use tracing::{debug, span, Level};

use super::{order, rank, Direction, Edge, End, Graph, GroupBox, NodeId, Rect, Side, Sides, Size};

/// The result of the placement stage
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placement {
    pub size: Size,
    pub nodes: Vec<Rect>,
    /// The divider list of each group is empty
    pub groups: Vec<GroupBox>,
    /// True for each edge that the cycle removal turned
    pub reversed: Vec<bool>,
    /// The lane of each edge: one rectangle for each rank between its ends,
    /// in order from the `from` end to the `to` end. Each rectangle is one
    /// cell wide across the ranks, and as long as its rank. No node, group
    /// border or other lane is in it, so the route stage leads the edge
    /// straight through it.
    ///
    /// The list is empty for an edge between two adjacent ranks, a self
    /// loop, an edge to a note, and an edge between a group and a member.
    /// The route stage searches the grid for these edges. An edge between a
    /// group and a member goes from the member to the inner side of the
    /// group border (see `Graph::inside`).
    pub lanes: Vec<Vec<Rect>>,
}

/// The map from the placement frame to the direction of the graph
#[derive(Debug, Clone, Copy)]
struct Frame {
    /// The ranks go across (LR, RL)
    across: bool,
    /// The ranks go up or left (BT, RL)
    back: bool,
}

impl Frame {
    fn new(direction: Direction) -> Self {
        Self {
            across: matches!(direction, Direction::LeftRight | Direction::RightLeft),
            back: direction.is_reversed(),
        }
    }

    /// A size of the graph, in the frame
    fn size(self, s: Size) -> Size {
        if self.across {
            Size::new(s.h, s.w)
        } else {
            s
        }
    }

    /// A side of the graph, in the frame
    fn side(self, side: Side) -> Side {
        use Side::{Bottom, Left, Right, Top};
        match (self.across, self.back, side) {
            (false, false, s) => s,
            (false, true, Top) => Bottom,
            (false, true, Bottom) => Top,
            (false, true, s) => s,
            (true, false, Left) | (true, true, Right) => Top,
            (true, false, Right) | (true, true, Left) => Bottom,
            (true, _, Top) => Left,
            (true, _, Bottom) => Right,
        }
    }

    /// Values for the sides of the graph, in the frame
    fn sides(self, v: Sides<usize>) -> Sides<usize> {
        let mut out = Sides::splat(0);
        for side in Side::ALL {
            *out.get_mut(self.side(side)) = *v.get(side);
        }
        out
    }

    /// A rectangle of the frame, in the graph. `total` is the size of the
    /// frame.
    fn rect(self, r: Rect, total: Size) -> Rect {
        let y = if self.back { total.h - r.y - r.h } else { r.y };
        if self.across {
            Rect::new(y, r.x, r.h, r.w)
        } else {
            Rect::new(r.x, y, r.w, r.h)
        }
    }
}

/// The group tree. The index `groups.len()` of the graph is the top level.
/// A container is a group or the top level.
struct Tree {
    /// The child groups of each container
    groups: Vec<Vec<usize>>,
    /// The member nodes of each container, without the notes
    nodes: Vec<Vec<usize>>,
    /// The parent container of each group
    parent: Vec<usize>,
    /// The depth of each container; the top level has depth 0
    depth: Vec<usize>,
    /// The container of each node
    home: Vec<usize>,
    /// All groups, each parent before its children
    down: Vec<usize>,
}

impl Tree {
    /// A group in a cycle of parents goes to the top level, so the tree
    /// holds each group one time. The checker reports such a group.
    fn new(graph: &Graph) -> Self {
        let top = graph.groups.len();
        let mut parent: Vec<usize> = graph
            .groups
            .iter()
            .map(|g| g.parent.map_or(top, |p| p.0))
            .collect();
        let mut groups = vec![Vec::new(); top + 1];
        for (g, &p) in parent.iter().enumerate() {
            groups[p].push(g);
        }
        let mut depth = vec![0; top + 1];
        let mut reached = vec![false; top];
        let mut down = Vec::with_capacity(top);
        for &g in &groups[top] {
            reached[g] = true;
            down.push(g);
        }
        let (mut next, mut scan) = (0, 0);
        loop {
            while let Some(&g) = down.get(next) {
                next += 1;
                depth[g] = depth[parent[g]] + 1;
                for &c in &groups[g] {
                    if !reached[c] {
                        reached[c] = true;
                        down.push(c);
                    }
                }
            }
            while scan < top && reached[scan] {
                scan += 1;
            }
            if scan == top {
                break;
            }
            let g = scan;
            groups[parent[g]].retain(|&c| c != g);
            parent[g] = top;
            groups[top].push(g);
            reached[g] = true;
            down.push(g);
        }

        let mut nodes = vec![Vec::new(); top + 1];
        let mut home = vec![top; graph.nodes.len()];
        for (v, node) in graph.nodes.iter().enumerate() {
            if graph.note(NodeId(v)).is_none() {
                home[v] = node.group.map_or(top, |g| g.0);
                nodes[home[v]].push(v);
            }
        }
        Self {
            groups,
            nodes,
            parent,
            depth,
            home,
            down,
        }
    }

    fn top(&self) -> usize {
        self.parent.len()
    }

    /// Container `c` and its ancestors, up to the top level
    fn up(&self, c: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(c), |&c| (c != self.top()).then(|| self.parent[c]))
    }

    /// The innermost container that holds containers `a` and `b`
    fn common(&self, mut a: usize, mut b: usize) -> usize {
        let step = |c: usize| if c == self.top() { c } else { self.parent[c] };
        while self.depth[a] > self.depth[b] {
            a = step(a);
        }
        while self.depth[b] > self.depth[a] {
            b = step(b);
        }
        while a != b {
            a = step(a);
            b = step(b);
        }
        a
    }

    /// The nodes inside group `g` and its child groups
    fn members(&self, g: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut open = vec![g];
        while let Some(g) = open.pop() {
            out.extend_from_slice(&self.nodes[g]);
            open.extend_from_slice(&self.groups[g]);
        }
        out
    }
}

/// True if `edge` takes part in the ranks.
///
/// A self loop does not. An edge between a group and a node or group
/// inside it does not either: its pairs would put the members of the group
/// in different ranks.
fn ranks_edge(graph: &Graph, edge: &Edge) -> bool {
    let holds = |outer: End, inner: End| matches!(outer, End::Group(g) if graph.inside(inner, g));
    edge.from != edge.to && !holds(edge.from, edge.to) && !holds(edge.to, edge.from)
}

/// The result of the rank stage. A unit is a node or a dummy: the units
/// `0..nodes` are the nodes, and the units after them are the dummies.
struct Ranked {
    /// The rank of each unit
    rank: Vec<usize>,
    /// Pairs of units from a lower rank to a higher rank. The order stage
    /// and the alignment use the pairs between adjacent ranks.
    pairs: Vec<(usize, usize)>,
    reversed: Vec<bool>,
    /// The first and the last rank of the nodes in each group
    spans: Vec<Option<(usize, usize)>>,
    /// The container of each dummy
    lane_home: Vec<usize>,
    /// The dummy units of each edge, from its `from` end to its `to` end
    lanes: Vec<Vec<usize>>,
    rank_count: usize,
}

/// Step 2: ranks and dummies
fn rank_units(graph: &Graph, tree: &Tree) -> Ranked {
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
    let turned = rank::turned(count, &pairs);
    let mut reversed = vec![false; graph.edges.len()];
    for (pair, (&t, &i)) in pairs.iter_mut().zip(turned.iter().zip(&owner)) {
        if t {
            reversed[i] = true;
            *pair = (pair.1, pair.0);
        }
    }
    let rank = rank::ranks(count, &pairs);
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
                lane_rank.push(r);
                lane_home.push(home_for(r));
                count + lane_rank.len() - 1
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

/// Step 3: the position of each unit in its rank
fn order_units(graph: &Graph, ranked: &Ranked) -> Vec<usize> {
    let count = graph.nodes.len();
    let mut layers = vec![Vec::new(); ranked.rank_count];
    let nodes = (0..count).filter(|&v| graph.note(NodeId(v)).is_none());
    for u in nodes.chain(count..ranked.rank.len()) {
        layers[ranked.rank[u]].push(u);
    }
    order::order(&mut layers, &ranked.pairs, &ranked.rank);
    let mut pos = vec![0; ranked.rank.len()];
    for layer in &layers {
        for (p, &u) in layer.iter().enumerate() {
            pos[u] = p;
        }
    }
    pos
}

/// A member of a container
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Item {
    Node(usize),
    /// A lane cell: the index of a dummy
    Lane(usize),
    Group(usize),
}

/// A member of a container, for the pack across
struct Entry {
    item: Item,
    /// The unit of a node or a lane cell
    unit: Option<usize>,
    /// The first and the last rank of the member
    ranks: (usize, usize),
    width: usize,
    /// The mean position of the units in their ranks, as `(sum, count)`.
    /// `None` for an empty group: it goes after the other members.
    key: Option<(usize, usize)>,
}

fn compare_keys(a: Option<(usize, usize)>, b: Option<(usize, usize)>) -> std::cmp::Ordering {
    match (a, b) {
        // Compare two fractions with integers; u128 cannot overflow here.
        (Some(a), Some(b)) => (a.0 as u128 * b.1 as u128).cmp(&(b.0 as u128 * a.1 as u128)),
        (a, b) => a.is_none().cmp(&b.is_none()),
    }
}

/// Give each entry an x position, and return the positions and the width.
///
/// The entries go across in the order of their keys. In each rank, two
/// entries that follow each other have `gap` cells between them. `links`
/// are pairs of units in adjacent ranks (an edge or a lane step).
///
/// The method is a short form of the Brandes-Köpf method:
///
/// 1. Alignment: each node or lane cell joins the block of a median
///    neighbour in the rank above, if it is also a median neighbour of that
///    neighbour in the rank below, and if the blocks do not cross. Thus a
///    node with three children stands over the middle child. A group that
///    spans more ranks is a block of its own, and no block crosses it.
/// 2. Compaction: each block takes the leftmost center that keeps the gaps.
///    The members of a block share one center line.
/// 3. The method runs two times: with the left median and a pack to the
///    left, and with the right median and a pack to the right. The result is
///    the mean of the two runs. Both runs obey the gaps, and each gap rule is
///    linear, so the mean obeys the gaps too.
fn pack(entries: &mut [Entry], links: &[(usize, usize)], gap: usize) -> (Vec<usize>, usize) {
    entries.sort_by(|a, b| compare_keys(a.key, b.key).then(a.item.cmp(&b.item)));
    if entries.is_empty() {
        return (Vec::new(), 0);
    }
    // One row for each rank where an entry starts or the rank after an
    // entry ends: between two such ranks, the same entries are active. A
    // deep nest of groups thus has few rows in each group.
    let mut starts: Vec<usize> = entries
        .iter()
        .flat_map(|e| [e.ranks.0, e.ranks.1 + 1])
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts.pop(); // The rank after the last entry starts no row.
    let mut lists = vec![Vec::new(); starts.len()];
    for (e, entry) in entries.iter().enumerate() {
        let first = starts.partition_point(|&r| r < entry.ranks.0);
        let end = starts.partition_point(|&r| r <= entry.ranks.1);
        for row in &mut lists[first..end] {
            row.push(e);
        }
    }
    let rows = Bands {
        rank: starts,
        entries: lists,
    };
    // The neighbours of each entry in the rank above
    let mut by_unit: Vec<(usize, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(e, entry)| entry.unit.map(|u| (u, e)))
        .collect();
    by_unit.sort_unstable();
    let find = |u: usize| {
        by_unit
            .binary_search_by_key(&u, |p| p.0)
            .ok()
            .map(|i| by_unit[i].1)
    };
    let mut near = Near {
        above: vec![Vec::new(); entries.len()],
        below: vec![Vec::new(); entries.len()],
    };
    for &(a, b) in links {
        if let (Some(a), Some(b)) = (find(a), find(b)) {
            near.above[b].push(a);
            near.below[a].push(b);
        }
    }

    let left = align_and_compact(entries, &rows, &near, gap, false);
    let right = align_and_compact(entries, &rows, &near, gap, true);
    let x: Vec<usize> = left.iter().zip(&right).map(|(a, b)| (a + b) / 2).collect();
    let width = entries
        .iter()
        .zip(&x)
        .map(|(e, x)| x + e.width)
        .max()
        .unwrap_or(0);
    (x, width)
}

/// The active entries of a container, one row for each group of ranks
/// with the same active entries
struct Bands {
    /// The first rank of each row
    rank: Vec<usize>,
    /// The entries of each row, in increasing index order
    entries: Vec<Vec<usize>>,
}

/// The linked entries of each entry, in the ranks above and below
struct Near {
    above: Vec<Vec<usize>>,
    below: Vec<Vec<usize>>,
}

/// The median positions of a list of positions. For an even count, the
/// two middle positions, the left one first.
fn medians(mut list: Vec<usize>) -> Vec<usize> {
    list.sort_unstable();
    list.dedup();
    let k = list.len();
    match k {
        0 => Vec::new(),
        _ if k % 2 == 1 => vec![list[k / 2]],
        _ => vec![list[k / 2 - 1], list[k / 2]],
    }
}

/// One run of [`pack`]. With `mirror`, the run reads each rank from the
/// right, and packs to the right.
fn align_and_compact(
    entries: &[Entry],
    rows: &Bands,
    near: &Near,
    gap: usize,
    mirror: bool,
) -> Vec<usize> {
    let n = entries.len();
    let order: Vec<Vec<usize>> = rows
        .entries
        .iter()
        .map(|row| {
            if mirror {
                row.iter().rev().copied().collect()
            } else {
                row.clone()
            }
        })
        .collect();
    // A row lists its entries in increasing index order, so a binary
    // search finds the position of an entry.
    let place_in = |r: usize, e: usize| {
        let row = &rows.entries[r];
        let i = row.binary_search(&e).unwrap_or(0);
        if mirror {
            row.len() - 1 - i
        } else {
            i
        }
    };
    let multi = |e: usize| entries[e].ranks.0 != entries[e].ranks.1;

    // Step 1: alignment. `root[e]` is the top entry of the block of `e`.
    let mut root: Vec<usize> = (0..n).collect();
    let mut taken = vec![false; n];
    for r in 1..order.len() {
        let row = &order[r];
        // An anchor is a group that spans this rank and the rank above. A
        // block must not cross it: `ceiling[i]` is the position, in the rank
        // above, of the next anchor after position `i`.
        // Row `r - 1` holds the rank above the first rank of row `r`.
        let anchor = |e: usize| multi(e) && entries[e].ranks.0 < rows.rank[r];
        let mut ceiling = vec![usize::MAX; row.len()];
        let mut next = usize::MAX;
        for i in (0..row.len()).rev() {
            ceiling[i] = next;
            if anchor(row[i]) {
                next = place_in(r - 1, row[i]);
            }
        }
        let mut floor: Option<usize> = None;
        for (i, &u) in row.iter().enumerate() {
            if anchor(u) {
                floor = Some(place_in(r - 1, u));
            }
            if multi(u) {
                continue;
            }
            let up = medians(near.above[u].iter().map(|&m| place_in(r - 1, m)).collect());
            for p in up {
                let m = order[r - 1][p];
                let down = medians(near.below[m].iter().map(|&c| place_in(r, c)).collect());
                let mutual = down.contains(&i);
                if mutual && !taken[m] && floor.is_none_or(|f| p > f) && p < ceiling[i] {
                    root[u] = root[m];
                    taken[m] = true;
                    floor = Some(p);
                    break;
                }
            }
        }
    }

    // Step 2: compaction. The center of a block is in half cells, so that
    // a block of odd and even widths has one exact center line. The edge
    // `a -> b` asks for `center[b] >= center[a] + need`.
    let mut center = vec![0usize; n];
    for (e, entry) in entries.iter().enumerate() {
        center[root[e]] = center[root[e]].max(entry.width);
    }
    let mut out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut waiting = vec![0usize; n];
    for row in &order {
        for w in row.windows(2) {
            let (a, b) = (w[0], w[1]);
            let need = entries[a].width + entries[b].width + 2 * gap;
            out[root[a]].push((root[b], need));
            waiting[root[b]] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..n)
        .filter(|&e| root[e] == e && waiting[e] == 0)
        .collect();
    let mut done = 0;
    while let Some(a) = ready.pop() {
        done += 1;
        for &(b, need) in &out[a] {
            center[b] = center[b].max(center[a] + need);
            waiting[b] -= 1;
            if waiting[b] == 0 {
                ready.push(b);
            }
        }
    }
    debug_assert_eq!(
        done,
        (0..n).filter(|&e| root[e] == e).count(),
        "the blocks cross"
    );

    let mut x: Vec<usize> = (0..n)
        .map(|e| (center[root[e]] - entries[e].width) / 2)
        .collect();
    if mirror {
        let width = x
            .iter()
            .zip(entries)
            .map(|(x, e)| x + e.width)
            .max()
            .unwrap_or(0);
        for (x, e) in x.iter_mut().zip(entries) {
            *x = width - *x - e.width;
        }
    }
    x
}

/// A box with its notes
#[derive(Debug, Clone)]
struct Foot {
    size: Size,
    /// The position of the box in the foot
    at: (usize, usize),
    /// The room that the notes take on each side
    ext: Sides<usize>,
    /// Each note and its rectangle in the foot
    notes: Vec<(usize, Rect)>,
}

/// Put the notes around a box of the size `core`.
///
/// The notes of one side stand in a line away from the box, with `gap`
/// cells between them. A note is centered along its side.
fn foot(core: Size, notes: &[(usize, Size, Side)], gap: usize) -> Foot {
    let on = |side: Side| notes.iter().filter(move |n| n.2 == side);
    let ext = Sides {
        top: on(Side::Top).map(|n| n.1.h + gap).sum(),
        right: on(Side::Right).map(|n| n.1.w + gap).sum(),
        bottom: on(Side::Bottom).map(|n| n.1.h + gap).sum(),
        left: on(Side::Left).map(|n| n.1.w + gap).sum(),
    };
    let wide = on(Side::Top).chain(on(Side::Bottom)).map(|n| n.1.w);
    let core_w = wide.fold(core.w, usize::max);
    let tall = on(Side::Left).chain(on(Side::Right)).map(|n| n.1.h);
    let core_h = tall.fold(core.h, usize::max);

    let mut used = Sides::splat(0);
    let mut placed = Vec::new();
    for &(note, s, side) in notes {
        // A note on the left or right side is part of `core_h`, and a note
        // on the top or bottom side is part of `core_w`.
        let mid_x = || ext.left + (core_w - s.w) / 2;
        let mid_y = || ext.top + (core_h - s.h) / 2;
        let (x, y) = match side {
            Side::Left => {
                used.left += s.w + gap;
                (ext.left - used.left, mid_y())
            }
            Side::Right => {
                let x = ext.left + core_w + gap + used.right;
                used.right += s.w + gap;
                (x, mid_y())
            }
            Side::Top => {
                used.top += s.h + gap;
                (mid_x(), ext.top - used.top)
            }
            Side::Bottom => {
                let y = ext.top + core_h + gap + used.bottom;
                used.bottom += s.h + gap;
                (mid_x(), y)
            }
        };
        placed.push((note, Rect::new(x, y, s.w, s.h)));
    }
    Foot {
        size: Size::new(ext.left + core_w + ext.right, ext.top + core_h + ext.bottom),
        at: (
            ext.left + (core_w - core.w) / 2,
            ext.top + (core_h - core.h) / 2,
        ),
        ext,
        notes: placed,
    }
}

/// The notes of each target, in the frame: `(note, size, side)`
type NoteList = Vec<(usize, Size, Side)>;

/// What the width step knows about a group
#[derive(Debug, Clone, Default)]
struct GroupSize {
    /// The first and the last rank of its nodes. `None` for an empty group
    ranks: Option<(usize, usize)>,
    key: Option<(usize, usize)>,
    /// The border and the padding on each side, in the frame
    margin: Sides<usize>,
    /// The smallest size that holds the title and the side notes, in the
    /// frame
    least: Size,
    /// The size of the rectangle. The height is known here only for an
    /// empty group.
    rect: Size,
    /// The position of the member area in the rectangle
    inner: (usize, usize),
    /// The notes of the group, with the rectangle height still unknown
    foot: Option<Foot>,
}

/// The input of the width, row and position steps
struct Parts<'a> {
    graph: &'a Graph,
    frame: Frame,
    tree: &'a Tree,
    ranked: &'a Ranked,
    /// Each node with its notes
    feet: Vec<Foot>,
    group_notes: Vec<NoteList>,
}

/// The result of step 4
struct Widths {
    sizes: Vec<GroupSize>,
    /// The members of each container and their x positions in it
    members: Vec<Vec<(Item, usize)>>,
    /// The width of the top level
    width: usize,
}

/// Step 4: widths, from the inner groups to the top level
fn measure(parts: &Parts, pos: &[usize]) -> Widths {
    let Parts {
        graph,
        frame,
        tree,
        ranked,
        ..
    } = parts;
    let gap = graph.spacing.node_gap;
    let border = 1 + graph.spacing.padding;
    let count = graph.nodes.len();
    let top = tree.top();
    let rank = &ranked.rank;

    // The lane cells and the alignment links of each container
    let home = |u: usize| {
        if u < count {
            tree.home[u]
        } else {
            ranked.lane_home[u - count]
        }
    };
    let mut lanes = vec![Vec::new(); top + 1];
    for (d, &c) in ranked.lane_home.iter().enumerate() {
        lanes[c].push(d);
    }
    let mut links = vec![Vec::new(); top + 1];
    for &(a, b) in &ranked.pairs {
        if rank[b] == rank[a] + 1 && home(a) == home(b) {
            links[home(a)].push((a, b));
        }
    }

    let mut sizes = vec![GroupSize::default(); top];
    let mut members = vec![Vec::new(); top + 1];
    let mut width = 0;
    for c in tree.down.iter().rev().copied().chain([top]) {
        let unit = |item: Item, u: usize, width: usize| Entry {
            item,
            unit: Some(u),
            ranks: (rank[u], rank[u]),
            width,
            key: Some((pos[u], 1)),
        };
        let nodes = tree.nodes[c]
            .iter()
            .map(|&v| unit(Item::Node(v), v, parts.feet[v].size.w));
        let cells = lanes[c].iter().map(|&d| unit(Item::Lane(d), count + d, 1));
        let mut entries: Vec<Entry> = nodes.chain(cells).collect();
        let children = tree.groups[c].iter().map(|&g| (g, &sizes[g]));
        let ranks = entries
            .iter()
            .map(|e| e.ranks)
            .chain(children.clone().filter_map(|(_, s)| s.ranks))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        // An empty child group stands in the first rank of the group.
        let base = ranks.map_or(0, |r| r.0);
        entries.extend(children.map(|(g, s)| Entry {
            item: Item::Group(g),
            unit: None,
            ranks: s.ranks.unwrap_or((base, base)),
            width: s.foot.as_ref().map_or(0, |f| f.size.w),
            key: s.key,
        }));
        let key = entries
            .iter()
            .filter_map(|e| e.key)
            .reduce(|a, b| (a.0 + b.0, a.1 + b.1));
        let (xs, content) = pack(&mut entries, &links[c], gap);
        members[c] = entries.iter().map(|e| e.item).zip(xs).collect();

        let Some(group) = graph.groups.get(c) else {
            width = content;
            continue;
        };
        let margin = frame.sides(Sides {
            top: border + group.title.h.saturating_sub(1),
            ..Sides::splat(border)
        });
        // The group is tall enough for its title and for each note on its
        // left or right side, so that a note does not reach another rank.
        let title = Size::new(group.title.w + 4, 2.max(group.title.h + 1));
        let mut least = frame.size(title);
        let side_notes = parts.group_notes[c]
            .iter()
            .filter(|n| matches!(n.2, Side::Left | Side::Right));
        least.h = side_notes.map(|n| n.1.h).fold(least.h, usize::max);
        let rect_w = (margin.left + content + margin.right).max(least.w);
        let inner_x = margin.left + (rect_w - margin.left - margin.right - content) / 2;
        // An empty group stands in one rank: its height is known now.
        let (rect_h, inner_y) = if ranks.is_none() {
            let inside = tree.groups[c]
                .iter()
                .filter_map(|&g| sizes[g].foot.as_ref())
                .map(|f| f.size.h)
                .max()
                .unwrap_or(0);
            let h = (margin.top + inside + margin.bottom).max(least.h);
            let spare = h - margin.top - margin.bottom - inside;
            (h, margin.top + spare / 2)
        } else {
            (0, 0)
        };
        let rect = Size::new(rect_w, rect_h);
        sizes[c] = GroupSize {
            ranks,
            key,
            margin,
            least,
            rect,
            inner: (inner_x, inner_y),
            foot: Some(foot(rect, &parts.group_notes[c], gap)),
        };
    }
    Widths {
        sizes,
        members,
        width,
    }
}

/// The result of step 5
struct Rows {
    /// The y position of each rank, and last the height of the frame
    y: Vec<usize>,
    /// The height of each rank
    thick: Vec<usize>,
    /// The room above the first rank and below the last rank of each group
    need_top: Vec<usize>,
    need_bottom: Vec<usize>,
}

/// Step 5: the y position of each rank
fn rows(parts: &Parts, widths: &Widths) -> Rows {
    let Parts {
        graph,
        tree,
        ranked,
        ..
    } = parts;
    let sizes = &widths.sizes;
    let top = tree.top();
    let rank_count = ranked.rank_count;

    let mut thick = vec![0; rank_count];
    for (c, list) in tree.nodes.iter().enumerate() {
        for &v in list {
            let r = ranked.rank[v];
            thick[r] = thick[r].max(parts.feet[v].size.h);
        }
        if c < top && sizes[c].ranks.is_none() {
            continue; // The members of an empty group are inside its foot.
        }
        let base = sizes.get(c).and_then(|s| s.ranks).map_or(0, |r| r.0);
        for &g in &tree.groups[c] {
            if let (None, Some(f)) = (sizes[g].ranks, &sizes[g].foot) {
                thick[base] = thick[base].max(f.size.h);
            }
        }
    }

    let mut extra = vec![0; top];
    loop {
        let (need_top, need_bottom) = needs(tree, sizes, &extra);
        let mut start = vec![0; rank_count];
        let mut end = vec![0; rank_count];
        for &g in &tree.down {
            if let (Some((lo, hi)), Some(f)) = (sizes[g].ranks, &sizes[g].foot) {
                start[lo] = start[lo].max(need_top[g] + f.ext.top);
                end[hi] = end[hi].max(need_bottom[g] + f.ext.bottom);
            }
        }
        let mut y = Vec::with_capacity(rank_count + 1);
        let mut at = start.first().copied().unwrap_or(0);
        for r in 0..rank_count {
            y.push(at);
            at += thick[r] + end[r];
            if let Some(next) = start.get(r + 1) {
                at += graph.spacing.rank_gap + next;
            }
        }
        y.push(at);

        // A group must be as tall as `least`. If it is not, grow the gap
        // below it and compute the rows again. The rows only grow, so the
        // loop ends.
        let mut grew = false;
        for &g in &tree.down {
            if let Some((lo, hi)) = sizes[g].ranks {
                let h = y[hi] + thick[hi] + need_bottom[g] - (y[lo] - need_top[g]);
                if h < sizes[g].least.h {
                    extra[g] += sizes[g].least.h - h;
                    grew = true;
                }
            }
        }
        if !grew {
            return Rows {
                y,
                thick,
                need_top,
                need_bottom,
            };
        }
    }
}

/// The rectangles of step 6, in the frame
struct Rects {
    nodes: Vec<Rect>,
    groups: Vec<Rect>,
    lanes: Vec<Rect>,
}

/// Step 6: the positions, from the top level to the inner groups
fn position(parts: &Parts, widths: &Widths, rows: &Rows) -> Rects {
    let Parts {
        graph,
        frame,
        tree,
        ranked,
        ..
    } = parts;
    let gap = graph.spacing.node_gap;
    let count = graph.nodes.len();
    let sizes = &widths.sizes;
    let empty = Rect::new(0, 0, 0, 0);
    let mut out = Rects {
        nodes: vec![empty; count],
        groups: vec![empty; tree.top()],
        lanes: vec![empty; ranked.lane_home.len()],
    };
    fn put_notes(f: &Foot, origin: (usize, usize), rects: &mut [Rect]) {
        for &(v, r) in &f.notes {
            rects[v] = Rect::new(origin.0 + r.x, origin.1 + r.y, r.w, r.h);
        }
    }

    for c in [tree.top()].into_iter().chain(tree.down.iter().copied()) {
        let (origin, in_empty) = match sizes.get(c) {
            None => ((0, 0), false),
            Some(s) => {
                let r = out.groups[c];
                ((r.x + s.inner.0, r.y + s.inner.1), s.ranks.is_none())
            }
        };
        let base = sizes.get(c).and_then(|s| s.ranks).map_or(0, |r| r.0);
        for &(item, x) in &widths.members[c] {
            let x = origin.0 + x;
            match item {
                Item::Node(v) => {
                    let f = &parts.feet[v];
                    let r = ranked.rank[v];
                    let y = rows.y[r] + (rows.thick[r] - f.size.h) / 2;
                    let s = frame.size(graph.nodes[v].size);
                    out.nodes[v] = Rect::new(x + f.at.0, y + f.at.1, s.w, s.h);
                    put_notes(f, (x, y), &mut out.nodes);
                }
                Item::Lane(d) => {
                    let r = ranked.rank[count + d];
                    out.lanes[d] = Rect::new(x, rows.y[r], 1, rows.thick[r]);
                }
                Item::Group(g) => {
                    let s = &sizes[g];
                    let Some(f) = &s.foot else { continue };
                    let rect = match s.ranks {
                        Some((lo, hi)) => {
                            let y = rows.y[lo] - rows.need_top[g];
                            let bottom = rows.y[hi] + rows.thick[hi] + rows.need_bottom[g];
                            Rect::new(x + f.at.0, y, s.rect.w, bottom - y)
                        }
                        None => {
                            let y = if in_empty {
                                origin.1
                            } else {
                                rows.y[base] + (rows.thick[base] - f.size.h) / 2
                            };
                            Rect::new(x + f.at.0, y + f.at.1, s.rect.w, s.rect.h)
                        }
                    };
                    out.groups[g] = rect;
                    let f = foot(Size::new(rect.w, rect.h), &parts.group_notes[g], gap);
                    let origin = (rect.x - f.at.0, rect.y - f.at.1);
                    put_notes(&f, origin, &mut out.nodes);
                }
            }
        }
    }
    out
}

/// Find a rectangle for each node and group of `graph`, and a lane for
/// each long edge.
pub(crate) fn place(graph: &Graph) -> Placement {
    let _span = span!(
        Level::DEBUG,
        "place",
        nodes = graph.nodes.len(),
        groups = graph.groups.len(),
        edges = graph.edges.len()
    )
    .entered();
    let frame = Frame::new(graph.direction);
    let gap = graph.spacing.node_gap;
    let count = graph.nodes.len();
    let tree = Tree::new(graph);
    let ranked = rank_units(graph, &tree);
    let pos = order_units(graph, &ranked);

    // Step 1: the notes of each node and group, in the frame
    let mut node_notes: Vec<NoteList> = vec![Vec::new(); count];
    let mut group_notes: Vec<NoteList> = vec![Vec::new(); tree.top()];
    for v in 0..count {
        if let Some((target, side)) = graph.note(NodeId(v)) {
            let entry = (v, frame.size(graph.nodes[v].size), frame.side(side));
            match target {
                End::Node(t) => node_notes[t.0].push(entry),
                End::Group(g) => group_notes[g.0].push(entry),
            }
        }
    }
    let feet = (0..count)
        .map(|v| foot(frame.size(graph.nodes[v].size), &node_notes[v], gap))
        .collect();
    let parts = Parts {
        graph,
        frame,
        tree: &tree,
        ranked: &ranked,
        feet,
        group_notes,
    };

    let widths = measure(&parts, &pos);
    let rows = rows(&parts, &widths);
    let rects = position(&parts, &widths, &rows);

    // Back to the direction of the graph
    let total = Size::new(widths.width, rows.y.last().copied().unwrap_or(0));
    let turn = |r: Rect| frame.rect(r, total);
    let groups = graph
        .groups
        .iter()
        .zip(&rects.groups)
        .map(|(group, &r)| {
            let rect = turn(r);
            GroupBox {
                rect,
                title: Rect::new(rect.x + 2, rect.y, group.title.w, group.title.h),
                dividers: Vec::new(),
            }
        })
        .collect();
    let lanes = ranked
        .lanes
        .iter()
        .map(|units| {
            units
                .iter()
                .map(|&u| turn(rects.lanes[u - count]))
                .collect()
        })
        .collect();
    let size = frame.size(total);
    debug!(
        width = size.w,
        height = size.h,
        ranks = ranked.rank_count,
        lane_cells = rects.lanes.len(),
        "placed"
    );
    Placement {
        size,
        nodes: rects.nodes.into_iter().map(turn).collect(),
        groups,
        reversed: ranked.reversed,
        lanes,
    }
}

/// The room between the first rank of each group and its top border, and
/// between its last rank and its bottom border. A child group that starts
/// in the same rank needs its own room inside, with its notes.
fn needs(tree: &Tree, sizes: &[GroupSize], extra: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let mut top = vec![0; sizes.len()];
    let mut bottom = vec![0; sizes.len()];
    for &g in tree.down.iter().rev() {
        let Some((lo, hi)) = sizes[g].ranks else {
            continue;
        };
        let (mut inner_top, mut inner_bottom) = (0, 0);
        for &c in &tree.groups[g] {
            let (Some((c_lo, c_hi)), Some(f)) = (sizes[c].ranks, &sizes[c].foot) else {
                continue;
            };
            if c_lo == lo {
                inner_top = inner_top.max(top[c] + f.ext.top);
            }
            if c_hi == hi {
                inner_bottom = inner_bottom.max(bottom[c] + f.ext.bottom);
            }
        }
        top[g] = sizes[g].margin.top + inner_top;
        bottom[g] = sizes[g].margin.bottom + extra[g] + inner_bottom;
    }
    (top, bottom)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::{
        check, Edge, EdgeLabels, Group, GroupFlow, GroupId, Layout, Marks, Node, NodeId, Spacing,
        StyleClass,
    };
    use super::*;

    const SPACING: Spacing = Spacing {
        node_gap: 1,
        rank_gap: 2,
        padding: 1,
    };

    fn node(w: usize, h: usize, group: Option<usize>) -> Node {
        let size = Size::new(w, h);
        Node {
            size,
            group: group.map(GroupId),
            ports: Sides::inside_corners(size),
            beside: None,
        }
    }

    fn note(w: usize, h: usize, group: Option<usize>, target: End, side: Side) -> Node {
        Node {
            beside: Some((target, side)),
            ..node(w, h, group)
        }
    }

    fn edge(from: End, to: End) -> Edge {
        Edge {
            from,
            to,
            labels: EdgeLabels::default(),
            style: StyleClass(0),
            marks: Marks::default(),
            visible: true,
        }
    }

    fn n(i: usize) -> End {
        End::Node(NodeId(i))
    }

    fn group(parent: Option<usize>, title: Size) -> Group {
        Group {
            parent: parent.map(GroupId),
            title,
            flow: GroupFlow::Shared,
        }
    }

    fn graph(
        direction: Direction,
        nodes: Vec<Node>,
        groups: Vec<Group>,
        edges: Vec<Edge>,
    ) -> Graph {
        Graph {
            direction,
            nodes,
            groups,
            edges,
            spacing: SPACING,
        }
    }

    /// The violations of R1 to R6 for a placement without routes
    fn violations(graph: &Graph, placed: &Placement) -> Vec<super::super::Violation> {
        let mut graph = graph.clone();
        for edge in &mut graph.edges {
            edge.visible = false;
        }
        let layout = Layout {
            size: placed.size,
            nodes: placed.nodes.clone(),
            groups: placed.groups.clone(),
            edges: vec![None; graph.edges.len()],
            violations: Vec::new(),
        };
        check(&graph, &layout)
    }

    /// True if rectangle `a` is before `b` in the direction of the flow
    fn before(direction: Direction, a: &Rect, b: &Rect) -> bool {
        match direction {
            Direction::TopDown => a.bottom() <= b.y,
            Direction::BottomUp => b.bottom() <= a.y,
            Direction::LeftRight => a.right() <= b.x,
            Direction::RightLeft => b.right() <= a.x,
        }
    }

    const DIRECTIONS: [Direction; 4] = [
        Direction::TopDown,
        Direction::BottomUp,
        Direction::LeftRight,
        Direction::RightLeft,
    ];

    #[test]
    fn an_empty_graph_has_no_size() {
        let placed = place(&graph(Direction::TopDown, vec![], vec![], vec![]));
        assert_eq!(placed.size, Size::default());
    }

    #[test]
    fn a_chain_goes_down_one_rank_for_each_node() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), node(5, 3, None)],
            vec![],
            vec![edge(n(0), n(1))],
        );
        let placed = place(&g);
        assert_eq!(placed.nodes, [Rect::new(0, 0, 5, 3), Rect::new(0, 5, 5, 3)]);
        assert_eq!(placed.size, Size::new(5, 8));
        assert_eq!(placed.reversed, [false]);
    }

    #[test]
    fn a_chain_follows_each_direction() {
        for direction in DIRECTIONS {
            let g = graph(
                direction,
                vec![node(5, 3, None), node(7, 1, None)],
                vec![],
                vec![edge(n(0), n(1))],
            );
            let placed = place(&g);
            assert!(
                before(direction, &placed.nodes[0], &placed.nodes[1]),
                "{direction:?}"
            );
            assert_eq!(placed.nodes[1].w, 7);
            assert_eq!(violations(&g, &placed), []);
        }
    }

    #[test]
    fn a_fan_puts_the_source_in_the_middle() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), node(5, 3, None), node(5, 3, None)],
            vec![],
            vec![edge(n(0), n(1)), edge(n(0), n(2))],
        );
        let placed = place(&g);
        assert_eq!(placed.nodes[1], Rect::new(0, 5, 5, 3));
        assert_eq!(placed.nodes[2], Rect::new(6, 5, 5, 3));
        assert_eq!(placed.nodes[0], Rect::new(3, 0, 5, 3));
    }

    #[test]
    fn a_cycle_turns_one_edge() {
        let g = graph(
            Direction::TopDown,
            vec![node(3, 3, None), node(3, 3, None)],
            vec![],
            vec![edge(n(0), n(1)), edge(n(1), n(0))],
        );
        let placed = place(&g);
        assert_eq!(placed.reversed, [false, true]);
        assert!(before(
            Direction::TopDown,
            &placed.nodes[0],
            &placed.nodes[1]
        ));
    }

    #[test]
    fn a_group_holds_its_members_and_its_title() {
        // Node 0 is outside, nodes 1 and 2 are in group 0.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), node(5, 3, Some(0)), node(5, 3, Some(0))],
            vec![group(None, Size::new(9, 1))],
            vec![edge(n(0), n(1)), edge(n(1), n(2))],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        let b = &placed.groups[0];
        assert_eq!(b.rect.w, 13); // the title (9) and 2 cells on each side
        assert_eq!(b.title, Rect::new(b.rect.x + 2, b.rect.y, 9, 1));
        assert!(before(Direction::TopDown, &placed.nodes[0], &b.rect));
    }

    #[test]
    fn a_wide_title_grows_a_group_in_each_direction() {
        for direction in DIRECTIONS {
            let g = graph(
                direction,
                vec![node(3, 3, Some(0))],
                vec![group(None, Size::new(20, 1))],
                vec![],
            );
            let placed = place(&g);
            assert_eq!(violations(&g, &placed), [], "{direction:?}");
            assert!(placed.groups[0].rect.w >= 24, "{direction:?}");
        }
    }

    #[test]
    fn nested_groups_have_a_border_each() {
        let g = graph(
            Direction::LeftRight,
            vec![node(3, 3, Some(1)), node(3, 3, None)],
            vec![
                group(None, Size::new(1, 1)),
                group(Some(0), Size::new(1, 1)),
            ],
            vec![edge(n(0), n(1))],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        assert!(interior_holds(
            &placed.groups[0].rect,
            &placed.groups[1].rect
        ));
    }

    fn interior_holds(outer: &Rect, inner: &Rect) -> bool {
        Rect::new(outer.x + 1, outer.y + 1, outer.w - 2, outer.h - 2).contains(inner)
    }

    #[test]
    fn an_empty_group_has_the_size_of_its_title() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None)],
            vec![group(None, Size::new(3, 1))],
            vec![],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        // The title needs 3 + 4 columns. The border and the padding need 4
        // rows.
        assert_eq!((placed.groups[0].rect.w, placed.groups[0].rect.h), (7, 4));
    }

    #[test]
    fn a_note_stands_beside_its_node() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), note(4, 1, None, n(0), Side::Right)],
            vec![],
            vec![],
        );
        let placed = place(&g);
        assert_eq!(placed.nodes[0], Rect::new(0, 0, 5, 3));
        assert_eq!(placed.nodes[1], Rect::new(6, 1, 4, 1));
    }

    #[test]
    fn a_note_side_follows_the_graph_in_each_direction() {
        for direction in DIRECTIONS {
            let g = graph(
                direction,
                vec![node(5, 3, None), note(4, 1, None, n(0), Side::Top)],
                vec![],
                vec![],
            );
            let placed = place(&g);
            assert_eq!(
                placed.nodes[1].bottom() + 1,
                placed.nodes[0].y,
                "{direction:?}"
            );
        }
    }

    #[test]
    fn a_note_stands_beside_a_group() {
        let g = graph(
            Direction::TopDown,
            vec![
                node(5, 3, Some(0)),
                note(4, 1, None, End::Group(GroupId(0)), Side::Right),
                note(4, 1, None, End::Group(GroupId(0)), Side::Bottom),
            ],
            vec![group(None, Size::new(1, 1))],
            vec![],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        let b = placed.groups[0].rect;
        assert_eq!(placed.nodes[1].x, b.right() + 1);
        assert_eq!(placed.nodes[2].y, b.bottom() + 1);
    }

    #[test]
    fn a_group_grows_for_a_tall_note_beside_it() {
        for direction in DIRECTIONS {
            let g = graph(
                direction,
                vec![
                    node(1, 1, Some(0)),
                    note(9, 9, None, End::Group(GroupId(0)), Side::Left),
                ],
                vec![group(None, Size::default())],
                vec![],
            );
            let placed = place(&g);
            assert_eq!(violations(&g, &placed), [], "{direction:?}");
            let whole = Rect::new(0, 0, placed.size.w, placed.size.h);
            assert!(whole.contains(&placed.nodes[1]), "{direction:?}");
        }
    }

    #[test]
    fn an_edge_to_a_group_ranks_all_its_members() {
        let g = graph(
            Direction::TopDown,
            vec![node(3, 3, None), node(3, 3, Some(0)), node(3, 3, Some(0))],
            vec![group(None, Size::default())],
            vec![edge(n(0), End::Group(GroupId(0)))],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        assert!(before(
            Direction::TopDown,
            &placed.nodes[0],
            &placed.groups[0].rect
        ));
    }
    fn overlaps(a: &Rect, b: &Rect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    /// The center of `r` across a TD rank, in half cells
    fn center(r: &Rect) -> usize {
        2 * r.x + r.w
    }

    fn edges(pairs: &[(usize, usize)]) -> Vec<Edge> {
        pairs.iter().map(|&(a, b)| edge(n(a), n(b))).collect()
    }

    #[test]
    fn long_and_turned_edges_get_lanes() {
        // A -> B, B -> C, A -> C, C -> A: the last two edges cross rank 1.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 3],
            vec![],
            edges(&[(0, 1), (1, 2), (0, 2), (2, 0)]),
        );
        let placed = place(&g);
        assert_eq!(placed.reversed, [false, false, false, true]);
        assert_eq!(violations(&g, &placed), []);
        assert!(placed.lanes[0].is_empty() && placed.lanes[1].is_empty());
        let b = placed.nodes[1];
        for lane in [&placed.lanes[2], &placed.lanes[3]] {
            assert_eq!(lane.len(), 1);
            let cell = lane[0];
            assert_eq!((cell.y, cell.w, cell.h), (b.y, 1, 3));
            // A free column on each side of the lane
            assert!(cell.x > b.right() || cell.right() < b.x);
        }
        assert!(placed.lanes[2][0].x.abs_diff(placed.lanes[3][0].x) > 1);
    }

    #[test]
    fn parallel_long_edges_get_separate_lanes() {
        let g = graph(
            Direction::LeftRight,
            vec![node(5, 3, None); 3],
            vec![],
            edges(&[(0, 1), (1, 2), (0, 2), (0, 2)]),
        );
        let placed = place(&g);
        let (a, b) = (placed.lanes[2][0], placed.lanes[3][0]);
        assert_eq!((a.h, b.h), (1, 1));
        assert!(a.y.abs_diff(b.y) > 1);
    }

    #[test]
    fn a_turned_edge_lists_its_lane_from_its_start() {
        let g = graph(
            Direction::TopDown,
            vec![node(3, 3, None); 4],
            vec![],
            edges(&[(0, 1), (1, 2), (2, 3), (3, 0)]),
        );
        let placed = place(&g);
        assert!(placed.reversed[3]);
        let lane = &placed.lanes[3];
        assert_eq!(lane.len(), 2);
        // Edge 3 starts at D, at the bottom: its lane goes up.
        assert_eq!(lane[0].y, placed.nodes[2].y);
        assert_eq!(lane[1].y, placed.nodes[1].y);
    }

    #[test]
    fn a_lane_to_a_member_stays_inside_the_group() {
        // W -> Z -> Y with Z and Y in group 0, and X -> Y across rank 1.
        let g = graph(
            Direction::TopDown,
            vec![
                node(3, 3, None),
                node(3, 3, None),
                node(3, 3, Some(0)),
                node(3, 3, Some(0)),
            ],
            vec![group(None, Size::default())],
            edges(&[(1, 2), (2, 3), (0, 3)]),
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        let lane = placed.lanes[2][0];
        assert!(interior_holds(&placed.groups[0].rect, &lane));
    }

    #[test]
    fn a_self_loop_on_a_group_makes_no_ranks() {
        let g = graph(
            Direction::TopDown,
            vec![node(3, 3, Some(0)), node(3, 3, Some(0))],
            vec![group(None, Size::default())],
            vec![edge(End::Group(GroupId(0)), End::Group(GroupId(0)))],
        );
        let placed = place(&g);
        assert_eq!(placed.reversed, [false]);
        assert_eq!(placed.nodes[0].y, placed.nodes[1].y);
        assert_eq!(violations(&g, &placed), []);
    }

    #[test]
    fn an_edge_between_a_group_and_a_member_makes_no_ranks() {
        for (from, to) in [
            (n(0), End::Group(GroupId(0))),
            (End::Group(GroupId(0)), n(0)),
        ] {
            let g = graph(
                Direction::TopDown,
                vec![node(3, 3, Some(0)), node(3, 3, Some(0))],
                vec![group(None, Size::default())],
                vec![edge(from, to)],
            );
            let placed = place(&g);
            assert_eq!(placed.reversed, [false]);
            assert_eq!(placed.nodes[0].y, placed.nodes[1].y);
            assert!(placed.lanes[0].is_empty());
        }
    }

    #[test]
    fn a_note_is_in_the_group_of_its_target() {
        // The note says no group; its target is in group 0.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)), note(3, 1, None, n(0), Side::Right)],
            vec![group(None, Size::default())],
            vec![],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        assert!(interior_holds(&placed.groups[0].rect, &placed.nodes[1]));
    }

    #[test]
    fn a_chain_of_different_widths_stays_on_one_center_line() {
        // A -> B -> C beside E -> F, with a wide F next to B.
        let g = graph(
            Direction::TopDown,
            vec![
                node(9, 3, None),
                node(3, 3, None),
                node(7, 3, None),
                node(3, 3, None),
                node(21, 3, None),
            ],
            vec![],
            edges(&[(0, 1), (1, 2), (3, 4)]),
        );
        let placed = place(&g);
        let c: Vec<usize> = placed.nodes.iter().map(center).collect();
        assert_eq!((c[0], c[1], c[2]), (c[1], c[1], c[1]));
        assert_eq!(c[3], c[4]);
    }

    #[test]
    fn a_fan_of_three_keeps_its_middle_edge_straight() {
        let g = graph(
            Direction::TopDown,
            vec![
                node(5, 3, None),
                node(3, 3, None),
                node(9, 3, None),
                node(5, 3, None),
            ],
            vec![],
            edges(&[(0, 1), (0, 2), (0, 3)]),
        );
        let placed = place(&g);
        assert_eq!(center(&placed.nodes[0]), center(&placed.nodes[2]));
    }

    #[test]
    fn a_node_stands_over_its_only_child() {
        // A -> B, C -> D, C -> E: B is at the left of a wide rank.
        let g = graph(
            Direction::TopDown,
            vec![
                node(5, 3, None),
                node(5, 3, None),
                node(5, 3, None),
                node(9, 3, None),
                node(9, 3, None),
            ],
            vec![],
            edges(&[(0, 1), (2, 3), (2, 4)]),
        );
        let placed = place(&g);
        assert_eq!(center(&placed.nodes[0]), center(&placed.nodes[1]));
    }

    /// A random graph: nodes, nested groups, notes, and edges between
    /// nodes, notes and groups, with self loops, parallel edges and cycles.
    /// The group of a note is random: the core uses the group of its target.
    fn graphs() -> impl Strategy<Value = Graph> {
        let sizes = (1usize..9, 1usize..5);
        let index = any::<prop::sample::Index>;
        let maybe = any::<Option<prop::sample::Index>>;
        (
            prop::collection::vec((sizes.clone(), maybe()), 1..12),
            prop::collection::vec((maybe(), (0usize..7, 0usize..3)), 0..6),
            prop::collection::vec((sizes, index(), any::<bool>(), 0usize..4, maybe()), 0..4),
            prop::collection::vec((index(), index(), 0u8..10), 0..16),
            (0usize..4, 0usize..3, 0usize..4, 0usize..3),
        )
            .prop_map(
                |(raw_nodes, raw_groups, raw_notes, raw_edges, (d, gap, rank_gap, pad))| {
                    // A parent always has a smaller index, so the tree has no cycle.
                    let groups: Vec<Group> = raw_groups
                        .iter()
                        .enumerate()
                        .map(|(i, (parent, title))| {
                            let parent = parent.filter(|_| i > 0).map(|p| p.index(i));
                            group(parent, Size::new(title.0, title.1))
                        })
                        .collect();
                    let pick = |g: Option<prop::sample::Index>| {
                        g.filter(|_| !groups.is_empty())
                            .map(|g| g.index(groups.len()))
                    };
                    let mut nodes: Vec<Node> = raw_nodes
                        .iter()
                        .map(|((w, h), g)| node(*w, *h, pick(*g)))
                        .collect();
                    let base = nodes.len();
                    for ((w, h), target, on_group, side, g) in raw_notes {
                        let target = if on_group && !groups.is_empty() {
                            End::Group(GroupId(target.index(groups.len())))
                        } else {
                            n(target.index(base))
                        };
                        nodes.push(note(w, h, pick(g), target, Side::ALL[side]));
                    }
                    let end = |i: prop::sample::Index, kind: u8| {
                        if kind == 0 && !groups.is_empty() {
                            End::Group(GroupId(i.index(groups.len())))
                        } else {
                            n(i.index(nodes.len()))
                        }
                    };
                    let edges = raw_edges
                        .into_iter()
                        .map(|(a, b, kind)| edge(end(a, kind), end(b, kind % 5)))
                        .collect();
                    Graph {
                        direction: DIRECTIONS[d],
                        nodes,
                        groups,
                        edges,
                        spacing: Spacing {
                            node_gap: gap,
                            rank_gap,
                            padding: pad,
                        },
                    }
                },
            )
    }

    /// A graph from [`graphs`] with only edges between nodes that go to a
    /// higher index, so it has no cycle, and the same graph with its edges
    /// in a random order
    fn shuffled() -> impl Strategy<Value = (Graph, Graph)> {
        graphs().prop_flat_map(|mut g| {
            let forward: Vec<bool> = g
                .edges
                .iter()
                .map(|e| match (e.from, e.to) {
                    (End::Node(a), End::Node(b)) => {
                        a < b && g.note(a).is_none() && g.note(b).is_none()
                    }
                    _ => false,
                })
                .collect();
            let mut keep = forward.into_iter();
            g.edges.retain(|_| keep.next() == Some(true));
            let edges = g.edges.clone();
            (Just(g), Just(edges).prop_shuffle()).prop_map(|(g, edges)| {
                let other = Graph { edges, ..g.clone() };
                (g, other)
            })
        })
    }

    /// The rectangle of one end of an edge
    fn end_box(placed: &Placement, end: End) -> Rect {
        match end {
            End::Node(v) => placed.nodes[v.0],
            End::Group(g) => placed.groups[g.0].rect,
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn placement_obeys_the_rules(g in graphs()) {
            let placed = place(&g);
            prop_assert_eq!(violations(&g, &placed), []);

            // No two nodes overlap, notes included.
            for (i, a) in placed.nodes.iter().enumerate() {
                for b in &placed.nodes[i + 1..] {
                    prop_assert!(!overlaps(a, b), "{:?} and {:?}", a, b);
                }
            }

            for (e, edge) in g.edges.iter().enumerate() {
                // A note and an empty group have no rank.
                let unranked = |end: End| match end {
                    End::Node(v) => g.note(v).is_some(),
                    End::Group(h) => !(0..g.nodes.len()).any(|v| {
                        g.note(NodeId(v)).is_none() && g.inside(n(v), h)
                    }),
                };
                if unranked(edge.from) || unranked(edge.to) {
                    continue;
                }
                let (from, to) = (end_box(&placed, edge.from), end_box(&placed, edge.to));
                // An edge points along the direction, or against it if the
                // cycle removal turned it.
                if before(g.direction, &from, &to) {
                    prop_assert!(!placed.reversed[e]);
                }
                if before(g.direction, &to, &from) {
                    prop_assert!(placed.reversed[e]);
                }
                if let (End::Node(a), End::Node(b)) = (edge.from, edge.to) {
                    if a != b {
                        prop_assert!(before(g.direction, &from, &to) || before(g.direction, &to, &from));
                    }
                }
                // A lane goes from rank to rank between the two ends.
                let lane = &placed.lanes[e];
                if !lane.is_empty() {
                    let mut steps = vec![from];
                    steps.extend_from_slice(lane);
                    steps.push(to);
                    for w in steps.windows(2) {
                        let (a, b) = if placed.reversed[e] { (w[1], w[0]) } else { (w[0], w[1]) };
                        prop_assert!(before(g.direction, &a, &b), "{:?} {:?}", w[0], w[1]);
                    }
                }
            }

            // A lane is one cell wide, and holds no node, no other lane and
            // no group border.
            let cells: Vec<Rect> = placed.lanes.iter().flatten().copied().collect();
            for (i, cell) in cells.iter().enumerate() {
                prop_assert!(cell.w == 1 || cell.h == 1);
                prop_assert!(placed.nodes.iter().all(|r| !overlaps(r, cell)));
                prop_assert!(cells[i + 1..].iter().all(|r| !overlaps(r, cell)));
                for b in &placed.groups {
                    prop_assert!(!overlaps(&b.rect, cell) || interior_holds(&b.rect, cell));
                }
            }

            // A note is on the requested side of its target.
            for v in 0..g.nodes.len() {
                let Some((target, side)) = g.note(NodeId(v)) else { continue };
                let (r, t) = (placed.nodes[v], end_box(&placed, target));
                let on_side = match side {
                    Side::Top => r.bottom() <= t.y,
                    Side::Bottom => r.y >= t.bottom(),
                    Side::Left => r.right() <= t.x,
                    Side::Right => r.x >= t.right(),
                };
                prop_assert!(on_side, "{:?} {:?} {:?}", side, r, t);
            }

            // R7: the same graph gives the same placement.
            prop_assert_eq!(place(&g), placed);
        }

        #[test]
        fn the_order_of_the_edges_does_not_matter((g, other) in shuffled()) {
            let (a, b) = (place(&g), place(&other));
            prop_assert_eq!(&a.nodes, &b.nodes);
            prop_assert_eq!(&a.groups, &b.groups);
            prop_assert_eq!(a.size, b.size);
            prop_assert!(a.reversed.iter().chain(&b.reversed).all(|&r| !r));
            let sorted = |p: &Placement| {
                let mut cells: Vec<(usize, usize)> =
                    p.lanes.iter().flatten().map(|r| (r.x, r.y)).collect();
                cells.sort_unstable();
                cells
            };
            prop_assert_eq!(sorted(&a), sorted(&b));
        }
    }
}
