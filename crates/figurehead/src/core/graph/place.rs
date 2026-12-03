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
//! 2. `rank::rank_units`: each edge gives rank pairs. `rank::turned` breaks the
//!    cycles, and `rank::ranks` gives the longest path. An edge that crosses
//!    ranks gets one dummy unit, a lane cell, in each rank between its ends.
//! 3. `order::order_units`: `order::order` sorts the nodes and the dummies of
//!    each rank.
//! 4. [`measure`]: from the inner groups to the top level, each group packs
//!    and aligns its members across (see `align::pack`). A child group is one
//!    block for all its ranks, so the boxes of one group never overlap.
//! 5. [`rows`]: the y position of each rank. A gap between two ranks holds
//!    the borders of the groups that end above it and start below it.
//! 6. [`position`]: the positions, from the top level to the inner groups.
//!
//! A lane holds one column (TB, BT) in each rank, but two ranks can give
//! it different columns: the route stage then searches the gap between the
//! ranks for the step from one column to the other.
//!
//! The stage places an `Own` group as a `Shared` group: `own` lays out
//! its members before, and its box is one node here. A `Row` group places
//! its child groups side by side, as a `Shared` group does, and gets a
//! divider column between two of them.

use tracing::{debug, span, Level};

use super::align::{pack, Entry, Item};
use super::notes::{foot, Foot, NoteList};
use super::order::order_units;
use super::rank::{rank_units, Ranked};
use super::tree::Tree;
use super::{Direction, End, Graph, GroupBox, GroupFlow, GroupId, NodeId, Rect, Side, Sides, Size};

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
    pub ranks: Ranks,
}

/// The ranks of a placement, for the retry of `layout`
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Ranks {
    /// The first and the last rank of each node. A note has the ranks of
    /// its target. `None` for a note beside an empty group.
    pub node: Vec<Option<(usize, usize)>>,
    /// The first and the last rank of each group; `None` for an empty group
    pub group: Vec<Option<(usize, usize)>>,
    /// The rank of each lane rectangle of each edge (see `Placement::lanes`)
    pub lane: Vec<Vec<usize>>,
    /// The first row and the height of each rank, in the frame where the
    /// ranks go down. Gap `r` is the room between rank `r` and rank `r + 1`.
    pub bands: Vec<(usize, usize)>,
    /// The length of the frame along the ranks
    pub length: usize,
    /// The ranks go across (LR, RL)
    pub across: bool,
    /// The ranks go up or left (BT, RL)
    pub back: bool,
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
    /// More cells between the border of each group and its members
    pad: &'a [Sides<usize>],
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

    // The title is on the top border in each direction. In TB that border
    // is before the first rank, and in BT after the last rank. A lane cell
    // in that rank crosses the title border of its group, and of each outer
    // group that starts (or ends) in the same rank. Such a group gets room
    // for its title in that rank, so that the lane is not under the title.
    // In LR and RL, the lanes run across, parallel to the top border, and do
    // not cross it.
    //
    // A lane cell is between the ranks of its two ends, so a lane in the
    // title rank always has an end outside the group: a lane between two
    // members never gets title room.
    let title_rank = |c: usize| {
        let span = ranked.spans[c]?;
        let title = graph.groups[c].title;
        let has_title = title.w > 0 && title.h > 0;
        (!frame.across && has_title).then_some(if frame.back { span.1 } else { span.0 })
    };
    let mut spacer: Vec<Option<usize>> = vec![None; top + 1];
    for (d, &h) in ranked.lane_home.iter().enumerate() {
        let r = rank[count + d];
        for c in tree.up(h).take_while(|&c| c != top) {
            let edge_rank = ranked.spans[c].map(|s| if frame.back { s.1 } else { s.0 });
            if edge_rank != Some(r) {
                break;
            }
            if title_rank(c) == Some(r) {
                spacer[c] = Some(r);
            }
        }
    }

    // So does a line from outside a group to a member in its title rank:
    // it crosses the title border right above the member (plan rule 1.2).
    // With title room, the member is not under the title, and the line
    // meets it straight.
    let end_rank = |end: End| match end {
        End::Node(v) if graph.note(v).is_none() => Some(rank[v.0]),
        End::Node(_) => None,
        End::Group(g) => {
            ranked
                .spans
                .get(g.0)
                .copied()
                .flatten()
                .map(|s| if frame.back { s.1 } else { s.0 })
        }
    };
    for e in &graph.edges {
        for (end, other) in [(e.from, e.to), (e.to, e.from)] {
            let End::Node(v) = end else { continue };
            let (Some(r), Some(o)) = (end_rank(end), end_rank(other)) else {
                continue;
            };
            // The other end is beyond the title border of the rank
            if (frame.back && o <= r) || (!frame.back && o >= r) {
                continue;
            }
            for c in tree.up(tree.home[v.0]).take_while(|&c| c != top) {
                let g = GroupId(c);
                if title_rank(c) != Some(r) || graph.inside(other, g) || other == End::Group(g) {
                    break;
                }
                spacer[c] = Some(r);
            }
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
        if let (Some(r), Some(group)) = (spacer[c], graph.groups.get(c)) {
            // The title starts 2 columns after the left border, and the
            // members start `margin` columns after it.
            let title_end = 2 + group.title.w;
            entries.push(Entry {
                item: Item::Title,
                unit: None,
                ranks: (r, r),
                width: title_end.saturating_sub(border),
                key: Some((0, 1)),
            });
        }
        let (xs, content) = pack(&mut entries, &links[c], gap);
        members[c] = entries.iter().map(|e| e.item).zip(xs).collect();

        let Some(group) = graph.groups.get(c) else {
            width = content;
            continue;
        };
        let more = parts.pad.get(c).copied().unwrap_or(Sides::splat(0));
        let margin = frame.sides(Sides {
            top: border + more.top + group.title.h.saturating_sub(1),
            right: border + more.right,
            bottom: border + more.bottom,
            left: border + more.left,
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
fn rows(parts: &Parts, widths: &Widths, grow: &[usize]) -> Rows {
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
                at += graph.spacing.rank_gap + grow.get(r).copied().unwrap_or(0) + next;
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
                Item::Title => {}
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
    place_with(graph, &[], &[], &[])
}

/// Find the rectangles and lanes of `graph`, with `grow[r]` more cells in
/// the gap after rank `r`, and `room[v]` more cells on each side of node
/// `v` across the ranks, and `pad[g]` more cells between each side of the
/// border of group `g` and its members (for the retry of `layout`).
pub(crate) fn place_with(
    graph: &Graph,
    grow: &[usize],
    room: &[usize],
    pad: &[Sides<usize>],
) -> Placement {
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
        .map(|v| {
            let mut f = foot(frame.size(graph.nodes[v].size), &node_notes[v], gap);
            let r = room.get(v).copied().unwrap_or(0);
            f.size.w += 2 * r;
            f.at.0 += r;
            f.ext.left += r;
            f.ext.right += r;
            f.notes.iter_mut().for_each(|n| n.1.x += r);
            f
        })
        .collect();
    let parts = Parts {
        graph,
        frame,
        tree: &tree,
        ranked: &ranked,
        feet,
        group_notes,
        pad,
    };

    let widths = measure(&parts, &pos);
    let rows = rows(&parts, &widths, grow);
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
        .collect::<Vec<GroupBox>>();
    let lanes: Vec<Vec<Rect>> = ranked
        .lanes
        .iter()
        .map(|units| {
            units
                .iter()
                .map(|&u| turn(rects.lanes[u - count]))
                .collect()
        })
        .collect();
    let nodes: Vec<Rect> = rects.nodes.into_iter().map(turn).collect();
    let mut groups = groups;
    // A Row group: a divider column in the middle of the gap between two
    // child groups side by side, if no box, group or lane of the group is
    // in that column. In LR and RL the children stand in one column, and a
    // column divider would cross them: no dividers there.
    // shortcut: no divider rows for LR and RL; add them when a diagram
    // needs regions in a horizontal composite.
    if !frame.across {
        for g in 0..groups.len() {
            if graph.groups[g].flow != GroupFlow::Row {
                continue;
            }
            let r = groups[g].rect;
            let mut children: Vec<Rect> = (0..groups.len())
                .filter(|&h| graph.groups[h].parent == Some(GroupId(g)))
                .map(|h| groups[h].rect)
                .collect();
            children.sort_by_key(|r| r.x);
            let inside = |b: &Rect| {
                b.x > r.x && b.y > r.y && b.right() < r.right() && b.bottom() < r.bottom()
            };
            let blocks: Vec<Rect> = nodes
                .iter()
                .chain(groups.iter().map(|b| &b.rect))
                .chain(lanes.iter().flatten())
                .copied()
                .filter(inside)
                .collect();
            groups[g].dividers = children
                .windows(2)
                .filter(|w| w[1].x > w[0].right())
                .map(|w| w[0].right() + (w[1].x - w[0].right()) / 2)
                .filter(|&d| !blocks.iter().any(|b| b.x <= d && d < b.right()))
                .collect();
        }
    }
    let size = frame.size(total);
    debug!(
        width = size.w,
        height = size.h,
        ranks = ranked.rank_count,
        lane_cells = rects.lanes.len(),
        "placed"
    );
    let ranks = Ranks {
        node: (0..count)
            .map(|v| match graph.note(NodeId(v)) {
                None => Some((ranked.rank[v], ranked.rank[v])),
                Some((End::Node(t), _)) => Some((ranked.rank[t.0], ranked.rank[t.0])),
                Some((End::Group(g), _)) => ranked.spans[g.0],
            })
            .collect(),
        group: ranked.spans.clone(),
        lane: ranked
            .lanes
            .iter()
            .map(|units| units.iter().map(|&u| ranked.rank[u]).collect())
            .collect(),
        bands: (0..ranked.rank_count)
            .map(|r| (rows.y[r], rows.thick[r]))
            .collect(),
        length: total.h,
        across: frame.across,
        back: frame.back,
    };
    Placement {
        size,
        nodes,
        groups,
        reversed: ranked.reversed,
        lanes,
        ranks,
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

    use super::super::testing::*;
    use super::super::{check, Edge, GroupId, Layout, NodeId, StyleClass};
    use super::*;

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
            fallbacks: Vec::new(),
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

    /// Plan item B15: a Row group puts its child groups side by side, with
    /// a divider column in the gap between two of them.
    #[test]
    fn a_row_group_has_a_divider_between_its_children() {
        use super::super::{Group, GroupFlow};
        let g = graph(
            Direction::TopDown,
            vec![
                node(5, 3, Some(1)),
                node(7, 3, Some(2)),
                node(5, 3, Some(3)),
            ],
            vec![
                Group {
                    flow: GroupFlow::Row,
                    ..group(None, Size::new(3, 1))
                },
                group(Some(0), Size::default()),
                group(Some(0), Size::default()),
                group(Some(0), Size::default()),
            ],
            vec![],
        );
        let placed = place(&g);
        assert_eq!(violations(&g, &placed), []);
        let row = &placed.groups[0];
        let children = [1, 2, 3].map(|k| placed.groups[k].rect);
        // Side by side, in one band
        assert!(children
            .windows(2)
            .all(|w| w[0].right() < w[1].x && w[0].y == w[1].y));
        assert_eq!(row.dividers.len(), 2, "{row:?}");
        for (d, w) in row.dividers.iter().zip(children.windows(2)) {
            assert!(w[0].right() <= *d && *d < w[1].x, "{d} {children:?}");
        }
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
        assert_eq!(b.title, Rect::new(b.rect.x + 2, b.rect.y, 9, 1));
        // The line from node 0 enters node 1 in the title rank: node 1 is
        // not under the title (plan rule 1.2).
        assert!(placed.nodes[1].x > b.title.right(), "{:?}", placed.nodes);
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
    fn long_edges_to_one_end_with_one_style_share_a_lane() {
        // A chain 0 -> 1 -> 2 -> 3 -> 4, and 0 -> 4, 1 -> 4 (solid), 0 -> 4
        // (dotted).
        let mut list = edges(&[(0, 1), (1, 2), (2, 3), (3, 4), (0, 4), (1, 4), (0, 4)]);
        list[6].style = StyleClass(1);
        let g = graph(Direction::TopDown, vec![node(5, 3, None); 5], vec![], list);
        let placed = place(&g);
        let (a, b, dotted) = (&placed.lanes[4], &placed.lanes[5], &placed.lanes[6]);
        assert_eq!((a.len(), b.len(), dotted.len()), (3, 2, 3));
        // Edges 4 and 5 share the lane cells of ranks 2 and 3.
        assert_eq!(&a[1..], &b[..]);
        assert!(dotted.iter().all(|r| !a.contains(r)));
    }

    #[test]
    fn a_title_without_cells_gets_no_room() {
        // P -> Q -> R and P -> R, with Q and R in group 0: the lane of
        // P -> R enters the group in the title rank.
        let lane_column = |title: Size| {
            let g = graph(
                Direction::TopDown,
                vec![node(3, 3, None), node(3, 3, Some(0)), node(3, 3, Some(0))],
                vec![group(None, title)],
                edges(&[(0, 1), (1, 2), (0, 2)]),
            );
            let placed = place(&g);
            placed.lanes[2][0].x - placed.groups[0].rect.x
        };
        // The title columns are 2 to 12 of the group.
        assert!(lane_column(Size::new(11, 0)) < 13);
        assert!(lane_column(Size::new(11, 1)) >= 13);
    }

    #[test]
    fn a_lane_into_a_group_avoids_its_title() {
        // P is outside group 0, which holds Q and R. In TB, P -> Q -> R and
        // P -> R: the lane of P -> R enters the group through the top border.
        // In BT, Q -> R -> P and Q -> P: the lane leaves the group through the
        // top border. The title is on the top border.
        let cases = [
            (Direction::TopDown, [(0, 1), (1, 2), (0, 2)]),
            (Direction::BottomUp, [(1, 2), (2, 0), (1, 0)]),
        ];
        for (direction, list) in cases {
            let g = graph(
                direction,
                vec![node(3, 3, None), node(3, 3, Some(0)), node(3, 3, Some(0))],
                vec![group(None, Size::new(11, 1))],
                edges(&list),
            );
            let placed = place(&g);
            let title = placed.groups[0].title;
            let lane = placed.lanes[2][0];
            assert!(!(title.x..title.right()).contains(&lane.x), "{direction:?}");
            assert_eq!(violations(&g, &placed), []);
        }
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
        // X -> Z keeps X in rank 0 (a source stands next to its nearest
        // target).
        let g = graph(
            Direction::TopDown,
            vec![
                node(3, 3, None),
                node(3, 3, None),
                node(3, 3, Some(0)),
                node(3, 3, Some(0)),
            ],
            vec![group(None, Size::default())],
            edges(&[(1, 2), (2, 3), (0, 3), (0, 2)]),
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
            // no group border. Edges to one end may share a lane cell.
            let mut cells: Vec<(usize, usize, usize, usize)> = placed
                .lanes
                .iter()
                .flatten()
                .map(|r| (r.x, r.y, r.w, r.h))
                .collect();
            cells.sort_unstable();
            cells.dedup();
            let cells: Vec<Rect> = cells.into_iter().map(|c| Rect::new(c.0, c.1, c.2, c.3)).collect();
            for (i, cell) in cells.iter().enumerate() {
                prop_assert!(cell.w == 1 || cell.h == 1);
                prop_assert!(placed.nodes.iter().all(|r| !overlaps(r, cell)));
                prop_assert!(cells[i + 1..].iter().all(|r| !overlaps(r, cell)));
                for b in &placed.groups {
                    prop_assert!(!overlaps(&b.rect, cell) || interior_holds(&b.rect, cell));
                }
            }

            // In TB and BT, a lane that crosses the top border of a group,
            // where the title is, is not under the title.
            for (e, lane) in placed.lanes.iter().enumerate() {
                let edge = &g.edges[e];
                let mut steps = vec![end_box(&placed, edge.from)];
                steps.extend_from_slice(lane);
                steps.push(end_box(&placed, edge.to));
                for (i, cell) in lane.iter().enumerate() {
                    for b in &placed.groups {
                        let inside = |r: &Rect| b.rect.contains(r);
                        let crosses_top = [steps[i], steps[i + 2]]
                            .iter()
                            .any(|r| !inside(r) && r.bottom() <= b.rect.y);
                        let vertical = matches!(g.direction, Direction::TopDown | Direction::BottomUp);
                        // A title of height 0 has no cells.
                        if vertical && inside(cell) && crosses_top && b.title.h > 0 {
                            let title = b.title;
                            prop_assert!(!(title.x..title.right()).contains(&cell.x));
                        }
                    }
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
