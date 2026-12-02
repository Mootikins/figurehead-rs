//! The placement stage: a rectangle for each node and each group.
//!
//! The stage works in a frame where the ranks go down and the order in a
//! rank goes right. In this frame, "across" is the x axis and "down" is the
//! y axis. [`Frame`] turns the result into the direction of the graph.
//!
//! The steps, in order:
//!
//! 1. Notes: a node with `beside` is a note. It takes no part in the ranks;
//!    it stands next to its target.
//! 2. Pairs: each edge gives pairs of nodes. An end at a group gives each
//!    node in the group. An edge to or from a note gives no pair.
//! 3. Ranks: `rank::turned` breaks the cycles, `rank::ranks` gives the
//!    longest path.
//! 4. Order: `order::order` sorts each rank with the barycenter method.
//! 5. Widths, from the inner groups to the top level: each group packs its
//!    members (nodes and child groups) across, rank by rank. A child group
//!    is one block for all its ranks, so the boxes of one group never
//!    overlap.
//! 6. Rows: the y position of each rank. A gap between two ranks holds the
//!    borders of the groups that end above it and start below it.
//! 7. Positions, from the top level to the inner groups.
//!
//! The stage treats `Own` and `Row` groups as `Shared` groups. Items B12
//! and B15 of the plan add their own layout.

use tracing::{debug, span, Level};

use super::{order, rank, Direction, End, Graph, GroupBox, Rect, Side, Sides, Size};

/// The result of the placement stage
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placement {
    pub size: Size,
    pub nodes: Vec<Rect>,
    /// The divider list of each group is empty
    pub groups: Vec<GroupBox>,
    /// True for each edge that the cycle removal turned
    pub reversed: Vec<bool>,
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
struct Tree {
    /// The child groups of each group and of the top level
    groups: Vec<Vec<usize>>,
    /// The member nodes, without the notes, of each group and of the top
    /// level
    nodes: Vec<Vec<usize>>,
    /// The groups that the top level reaches, each parent before its
    /// children. A group in a cycle of parents is not in the list, and gets
    /// an empty rectangle.
    down: Vec<usize>,
}

impl Tree {
    fn new(graph: &Graph, note: &[Option<(End, Side)>]) -> Self {
        let top = graph.groups.len();
        let mut groups = vec![Vec::new(); top + 1];
        for (g, group) in graph.groups.iter().enumerate() {
            groups[group.parent.map_or(top, |p| p.0)].push(g);
        }
        let mut nodes = vec![Vec::new(); top + 1];
        for (v, node) in graph.nodes.iter().enumerate() {
            if note[v].is_none() {
                nodes[node.group.map_or(top, |g| g.0)].push(v);
            }
        }
        let mut down = groups[top].clone();
        let mut next = 0;
        while let Some(&g) = down.get(next) {
            down.extend_from_slice(&groups[g]);
            next += 1;
        }
        Self {
            groups,
            nodes,
            down,
        }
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

/// A node or a group, as a member of a group
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Item {
    Node(usize),
    Group(usize),
}

/// A member of a group, for the pack across
struct Entry {
    item: Item,
    /// The first and the last rank of the member
    ranks: (usize, usize),
    width: usize,
    /// The mean position of the nodes in their ranks, as `(sum, count)`.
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
/// entries that follow each other have `gap` cells between them. The
/// function packs the entries to the left and to the right, and takes the
/// middle of the two positions. The middle of two packs obeys the gaps too,
/// because each gap rule is linear.
fn pack(entries: &mut [Entry], gap: usize) -> (Vec<usize>, usize) {
    entries.sort_by(|a, b| compare_keys(a.key, b.key).then(a.item.cmp(&b.item)));
    let Some(base) = entries.iter().map(|e| e.ranks.0).min() else {
        return (Vec::new(), 0);
    };
    let last = entries.iter().map(|e| e.ranks.1).max().unwrap_or(base);
    let rows = |e: &Entry| e.ranks.0 - base..=e.ranks.1 - base;

    let pass = |order: &mut dyn Iterator<Item = (usize, &Entry)>| {
        let mut edge = vec![0; last - base + 1];
        let mut at = vec![0; entries.len()];
        for (i, e) in order {
            at[i] = rows(e).map(|r| edge[r]).max().unwrap_or(0);
            for r in rows(e) {
                edge[r] = at[i] + e.width + gap;
            }
        }
        at
    };
    let left = pass(&mut entries.iter().enumerate());
    let right = pass(&mut entries.iter().enumerate().rev());
    let width = entries
        .iter()
        .zip(&left)
        .map(|(e, &x)| x + e.width)
        .max()
        .unwrap_or(0);
    let x = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (left[i] + (width - right[i] - e.width)) / 2)
        .collect();
    (x, width)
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

/// The notes of the graph: the target and the side (in the frame) of each
/// note. A node with `beside` is a note only if its target is valid and is
/// not a note. Otherwise it is an ordinary node.
fn notes(graph: &Graph, frame: Frame) -> Vec<Option<(End, Side)>> {
    graph
        .nodes
        .iter()
        .enumerate()
        .map(|(v, node)| {
            let (target, side) = node.beside?;
            let valid = match target {
                End::Node(t) => t.0 != v && graph.nodes.get(t.0)?.beside.is_none(),
                End::Group(g) => g.0 < graph.groups.len(),
            };
            valid.then_some((target, frame.side(side)))
        })
        .collect()
}

/// What the width pass knows about a group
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

/// Find a rectangle for each node and group of `graph`.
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
    let top = graph.groups.len();

    let note = notes(graph, frame);
    let tree = Tree::new(graph, &note);

    // Steps 2 and 3: pairs and ranks
    let mut pairs = Vec::new();
    let mut owner = Vec::new();
    let nodes_of = |end: End| match end {
        End::Node(v) if note[v.0].is_none() => vec![v.0],
        End::Node(_) => Vec::new(),
        End::Group(g) => tree.members(g.0),
    };
    for (i, edge) in graph.edges.iter().enumerate() {
        let tos = nodes_of(edge.to);
        for a in nodes_of(edge.from) {
            for &b in &tos {
                // An edge from a node to its own group makes no rank pair.
                if a != b || edge.from == edge.to {
                    pairs.push((a, b));
                    owner.push(i);
                }
            }
        }
    }
    let turned = rank::turned(count, &pairs);
    let mut reversed = vec![false; graph.edges.len()];
    for (k, _) in turned.iter().enumerate().filter(|(_, &t)| t) {
        reversed[owner[k]] = true;
    }
    for (pair, &t) in pairs.iter_mut().zip(&turned) {
        if t {
            *pair = (pair.1, pair.0);
        }
    }
    let rank = rank::ranks(count, &pairs);

    // Step 4: order
    let ranked = || (0..count).filter(|&v| note[v].is_none());
    let rank_count = match ranked().map(|v| rank[v] + 1).max() {
        Some(n) => n,
        None if top > 0 => 1,
        None => 0,
    };
    let mut layers = vec![Vec::new(); rank_count];
    for v in ranked() {
        layers[rank[v]].push(v);
    }
    order::order(&mut layers, &pairs, &rank);
    let mut pos = vec![0; count];
    for layer in &layers {
        for (p, &v) in layer.iter().enumerate() {
            pos[v] = p;
        }
    }

    // The notes of each node and group, in the frame
    let mut node_notes: Vec<Vec<(usize, Size, Side)>> = vec![Vec::new(); count];
    let mut group_notes: Vec<Vec<(usize, Size, Side)>> = vec![Vec::new(); top];
    for (v, n) in note.iter().enumerate() {
        if let Some((target, side)) = *n {
            let entry = (v, frame.size(graph.nodes[v].size), side);
            match target {
                End::Node(t) => node_notes[t.0].push(entry),
                End::Group(g) => group_notes[g.0].push(entry),
            }
        }
    }
    let feet: Vec<Foot> = (0..count)
        .map(|v| foot(frame.size(graph.nodes[v].size), &node_notes[v], gap))
        .collect();

    // Step 5: widths, from the inner groups to the top level
    let border = 1 + graph.spacing.padding;
    let mut sizes = vec![GroupSize::default(); top];
    let mut members: Vec<Vec<(Item, usize)>> = vec![Vec::new(); top + 1];
    let mut root_width = 0;
    for c in tree.down.iter().rev().copied().chain([top]) {
        let mut entries: Vec<Entry> = tree.nodes[c]
            .iter()
            .map(|&v| Entry {
                item: Item::Node(v),
                ranks: (rank[v], rank[v]),
                width: feet[v].size.w,
                key: Some((pos[v], 1)),
            })
            .collect();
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
            ranks: s.ranks.unwrap_or((base, base)),
            width: s.foot.as_ref().map_or(0, |f| f.size.w),
            key: s.key,
        }));
        let key = entries
            .iter()
            .filter_map(|e| e.key)
            .reduce(|a, b| (a.0 + b.0, a.1 + b.1));
        let (xs, width) = pack(&mut entries, gap);
        members[c] = entries.iter().map(|e| e.item).zip(xs).collect();

        let Some(group) = graph.groups.get(c) else {
            root_width = width;
            continue;
        };
        let margin = frame.sides(Sides {
            top: border + group.title.h.saturating_sub(1),
            ..Sides::splat(border)
        });
        // The group is tall enough for its title and for each note on its
        // left or right side, so that a note does not reach another rank.
        let mut least = frame.size(Size::new(group.title.w + 4, 2.max(group.title.h + 1)));
        let side_notes = group_notes[c]
            .iter()
            .filter(|n| matches!(n.2, Side::Left | Side::Right));
        least.h = side_notes.map(|n| n.1.h).fold(least.h, usize::max);
        let rect_w = (margin.left + width + margin.right).max(least.w);
        let inner_x = margin.left + (rect_w - margin.left - margin.right - width) / 2;
        // An empty group stands in one rank: its height is known now.
        let (rect_h, inner_y) = if ranks.is_none() {
            let content = tree.groups[c]
                .iter()
                .filter_map(|&g| sizes[g].foot.as_ref())
                .map(|f| f.size.h)
                .max()
                .unwrap_or(0);
            let h = (margin.top + content + margin.bottom).max(least.h);
            (
                h,
                margin.top + (h - margin.top - margin.bottom - content) / 2,
            )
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
            foot: Some(foot(rect, &group_notes[c], gap)),
        };
    }

    // Step 6: rows
    let mut thick = vec![0; rank_count];
    for v in ranked() {
        thick[rank[v]] = thick[rank[v]].max(feet[v].size.h);
    }
    for c in tree.down.iter().copied().chain([top]) {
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
    let (rows, need_top, need_bottom) = loop {
        let (need_top, need_bottom) = needs(&tree, &sizes, &extra);
        let mut start = vec![0; rank_count];
        let mut end = vec![0; rank_count];
        for &g in &tree.down {
            if let (Some((lo, hi)), Some(f)) = (sizes[g].ranks, &sizes[g].foot) {
                start[lo] = start[lo].max(need_top[g] + f.ext.top);
                end[hi] = end[hi].max(need_bottom[g] + f.ext.bottom);
            }
        }
        let mut rows = Vec::with_capacity(rank_count + 1);
        let mut y = start.first().copied().unwrap_or(0);
        for r in 0..rank_count {
            rows.push(y);
            y += thick[r] + end[r];
            if let Some(next) = start.get(r + 1) {
                y += graph.spacing.rank_gap + next;
            }
        }
        rows.push(y); // The height of the frame
                      // A group must be as tall as `least`. If it is not, grow the
                      // gap below it and compute the rows again. The rows only grow, so
                      // the loop ends.
        let mut grew = false;
        for &g in &tree.down {
            if let Some((lo, hi)) = sizes[g].ranks {
                let h = rows[hi] + thick[hi] + need_bottom[g] - (rows[lo] - need_top[g]);
                if h < sizes[g].least.h {
                    extra[g] += sizes[g].least.h - h;
                    grew = true;
                }
            }
        }
        if !grew {
            break (rows, need_top, need_bottom);
        }
    };

    // Step 7: positions, from the top level to the inner groups
    let mut node_rects = vec![Rect::new(0, 0, 0, 0); count];
    let mut group_rects = vec![Rect::new(0, 0, 0, 0); top];
    fn put_notes(f: &Foot, origin: (usize, usize), rects: &mut [Rect]) {
        for &(v, r) in &f.notes {
            rects[v] = Rect::new(origin.0 + r.x, origin.1 + r.y, r.w, r.h);
        }
    }
    for c in [top].into_iter().chain(tree.down.iter().copied()) {
        let (origin, in_empty) = match sizes.get(c) {
            None => ((0, 0), false),
            Some(s) => {
                let r = group_rects[c];
                ((r.x + s.inner.0, r.y + s.inner.1), s.ranks.is_none())
            }
        };
        let base = sizes.get(c).and_then(|s| s.ranks).map_or(0, |r| r.0);
        for &(item, x) in &members[c] {
            let x = origin.0 + x;
            match item {
                Item::Node(v) => {
                    let f = &feet[v];
                    let r = rank[v];
                    let y = rows[r] + (thick[r] - f.size.h) / 2;
                    let s = frame.size(graph.nodes[v].size);
                    node_rects[v] = Rect::new(x + f.at.0, y + f.at.1, s.w, s.h);
                    put_notes(f, (x, y), &mut node_rects);
                }
                Item::Group(g) => {
                    let s = &sizes[g];
                    let Some(f) = &s.foot else { continue };
                    let rect = match s.ranks {
                        Some((lo, hi)) => {
                            let y = rows[lo] - need_top[g];
                            let bottom = rows[hi] + thick[hi] + need_bottom[g];
                            Rect::new(x + f.at.0, y, s.rect.w, bottom - y)
                        }
                        None => {
                            let y = if in_empty {
                                origin.1
                            } else {
                                rows[base] + (thick[base] - f.size.h) / 2
                            };
                            Rect::new(x + f.at.0, y + f.at.1, s.rect.w, s.rect.h)
                        }
                    };
                    group_rects[g] = rect;
                    let f = foot(Size::new(rect.w, rect.h), &group_notes[g], gap);
                    let origin = (rect.x - f.at.0, rect.y - f.at.1);
                    put_notes(&f, origin, &mut node_rects);
                }
            }
        }
    }

    // Back to the direction of the graph
    let total = Size::new(root_width, rows.last().copied().unwrap_or(0));
    let nodes = node_rects
        .into_iter()
        .map(|r| frame.rect(r, total))
        .collect();
    let groups = graph
        .groups
        .iter()
        .zip(group_rects)
        .map(|(group, r)| {
            let rect = frame.rect(r, total);
            GroupBox {
                rect,
                title: Rect::new(rect.x + 2, rect.y, group.title.w, group.title.h),
                dividers: Vec::new(),
            }
        })
        .collect();
    let size = frame.size(total);
    debug!(
        width = size.w,
        height = size.h,
        ranks = rank_count,
        "placed"
    );
    Placement {
        size,
        nodes,
        groups,
        reversed,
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

    /// A random graph: nodes, nested groups, notes, and edges between
    /// nodes, notes and groups, with self loops, parallel edges and cycles.
    fn graphs() -> impl Strategy<Value = Graph> {
        let sizes = (1usize..9, 1usize..5);
        (
            prop::collection::vec((sizes.clone(), any::<Option<prop::sample::Index>>()), 1..12),
            prop::collection::vec(
                (any::<Option<prop::sample::Index>>(), (0usize..7, 0usize..3)),
                0..6,
            ),
            prop::collection::vec(
                (
                    sizes,
                    any::<prop::sample::Index>(),
                    any::<bool>(),
                    0usize..4,
                ),
                0..4,
            ),
            prop::collection::vec(
                (
                    any::<prop::sample::Index>(),
                    any::<prop::sample::Index>(),
                    0u8..10,
                ),
                0..16,
            ),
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
                    let mut nodes: Vec<Node> = raw_nodes
                        .iter()
                        .map(|((w, h), g)| {
                            let g = g
                                .filter(|_| !groups.is_empty())
                                .map(|g| g.index(groups.len()));
                            node(*w, *h, g)
                        })
                        .collect();
                    let base = nodes.len();
                    for ((w, h), target, on_group, side) in raw_notes {
                        let (target, container) = if on_group && !groups.is_empty() {
                            let g = target.index(groups.len());
                            (End::Group(GroupId(g)), groups[g].parent.map(|p| p.0))
                        } else {
                            let t = target.index(base);
                            (n(t), nodes[t].group.map(|g| g.0))
                        };
                        nodes.push(note(w, h, container, target, Side::ALL[side]));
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

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn placement_obeys_the_rules(g in graphs()) {
            let placed = place(&g);
            prop_assert_eq!(violations(&g, &placed), []);

            // No two nodes overlap, notes included.
            for (i, a) in placed.nodes.iter().enumerate() {
                for b in &placed.nodes[i + 1..] {
                    let apart = a.right() <= b.x || b.right() <= a.x
                        || a.bottom() <= b.y || b.bottom() <= a.y;
                    prop_assert!(apart, "{:?} and {:?}", a, b);
                }
            }

            // Each edge between two ranked nodes points along the direction,
            // or against it if the cycle removal turned it.
            for (e, edge) in g.edges.iter().enumerate() {
                let (End::Node(a), End::Node(b)) = (edge.from, edge.to) else { continue };
                let ranked = |v: NodeId| g.nodes[v.0].beside.is_none();
                if a == b || !ranked(a) || !ranked(b) {
                    continue;
                }
                let (from, to) = (&placed.nodes[a.0], &placed.nodes[b.0]);
                if placed.reversed[e] {
                    prop_assert!(before(g.direction, to, from));
                } else {
                    prop_assert!(before(g.direction, from, to));
                }
            }

            // R7: the same graph gives the same placement.
            prop_assert_eq!(place(&g), placed);
        }
    }
}
