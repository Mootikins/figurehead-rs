//! The graph core: the shared layout of boxes and the edges between them.
//!
//! A plugin describes its diagram as a [`Graph`]: node sizes in cells,
//! groups, edges and label sizes. The core returns a [`Layout`]: a rectangle
//! for each node and group, and a route of cells for each edge. The core
//! does not know text or glyphs.
//!
//! All ids are positions in the lists of the graph. The lists of a layout
//! have the same order and the same lengths as the lists of its graph.
//!
//! [`check`] states the rules R1 to R6 that each layout must obey.

mod align;
mod check;
mod draw;
mod labels;
mod notes;
mod order;
mod own;
mod place;
mod rank;
mod retry;
mod route;
mod router;
#[cfg(test)]
mod testing;
mod texts;
mod tree;
mod widen;

pub(crate) use check::{check, foreign_frames, Rule};
pub(crate) use draw::{draw_routes, EdgeGlyphs, Lines, Mark};
pub(crate) use labels::{place_labels, Place, Unplaced};
pub(crate) use order::{crossings, sort_layer};
pub(crate) use own::{flows, layout as own_layout};
pub(crate) use place::{place, place_with, Placement, Ranks};
pub(crate) use rank::turned;
pub(crate) use route::{route, route_with, Boxes, Occupied, Routed, Stuck};
pub(crate) use texts::{
    label_texts, padded_size, problems, with_footnotes, LabelProblem, LabelTexts,
};
pub(crate) use widen::layout_widened;

use std::collections::BTreeMap;

use super::{Direction, Rect};

/// A width and a height in cells
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Size {
    pub w: usize,
    pub h: usize,
}

impl Size {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h }
    }
}

/// The position of a node in [`Graph::nodes`].
///
/// The three id types are separate types, so that the compiler stops a
/// node index that is used as a group index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct NodeId(pub usize);

/// The position of a group in [`Graph::groups`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct GroupId(pub usize);

/// The position of an edge in [`Graph::edges`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EdgeId(pub usize);

/// One side of a rectangle
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    pub fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Right => Side::Left,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
        }
    }
}

/// One value for each side of a rectangle
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Sides<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Copy> Sides<T> {
    /// The same value on each side
    pub fn splat(v: T) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

impl<T> Sides<T> {
    pub fn get_mut(&mut self, side: Side) -> &mut T {
        match side {
            Side::Top => &mut self.top,
            Side::Right => &mut self.right,
            Side::Bottom => &mut self.bottom,
            Side::Left => &mut self.left,
        }
    }

    pub fn get(&self, side: Side) -> &T {
        match side {
            Side::Top => &self.top,
            Side::Right => &self.right,
            Side::Bottom => &self.bottom,
            Side::Left => &self.left,
        }
    }
}

/// A range of cells along one side of a node: `start..end`.
///
/// The offsets count from the left column (top and bottom sides) or from
/// the top row (left and right sides) of the node rectangle. A route can
/// attach only next to a cell in the span. An empty span closes the side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn contains(self, offset: usize) -> bool {
        (self.start..self.end).contains(&offset)
    }
}

impl Sides<Span> {
    /// The usual ports of a box with a border: each side without its two
    /// corner cells
    pub fn inside_corners(size: Size) -> Self {
        let across = Span {
            start: 1,
            end: size.w.saturating_sub(1),
        };
        let down = Span {
            start: 1,
            end: size.h.saturating_sub(1),
        };
        Self {
            top: across,
            right: down,
            bottom: across,
            left: down,
        }
    }

    /// As `off_corners`, but only on the two sides that face the next and
    /// the previous rank: a line from a side across the ranks makes a long
    /// run beside the box
    pub fn rank_sides(size: Size, direction: Direction) -> Self {
        let mut ports = Self::off_corners(size);
        let none = Span { start: 0, end: 0 };
        match direction {
            Direction::TopDown | Direction::BottomUp => (ports.left, ports.right) = (none, none),
            Direction::LeftRight | Direction::RightLeft => (ports.top, ports.bottom) = (none, none),
        }
        ports
    }

    /// As `rank_sides` (or `off_corners` if `all`), but the left and the
    /// right side only have ports in the largest section between the
    /// divider rows, so that a line does not meet the border on a divider
    /// (`┼`). `dividers` are the rows of the dividers, in order. The rows
    /// that a box grows go to its last section.
    pub fn off_dividers(size: Size, direction: Direction, all: bool, dividers: &[usize]) -> Self {
        let mut ports = if all {
            Self::off_corners(size)
        } else {
            Self::rank_sides(size, direction)
        };
        if ports.left.end > ports.left.start {
            let side = section(size.h, dividers);
            (ports.left, ports.right) = (side, side);
        }
        ports
    }

    /// As `inside_corners`, but a side of 6 cells or more keeps its ports
    /// one cell away from the corners, so that a junction does not touch
    /// a corner (`++` in ASCII)
    pub fn off_corners(size: Size) -> Self {
        let mut ports = Self::inside_corners(size);
        let inner = |len: usize| Span {
            start: 2,
            end: len - 2,
        };
        if size.w >= 6 {
            (ports.top, ports.bottom) = (inner(size.w), inner(size.w));
        }
        if size.h >= 6 {
            (ports.left, ports.right) = (inner(size.h), inner(size.h));
        }
        ports
    }
}

/// The largest section of a side of `h` rows between the borders and the
/// divider rows: one cell away from a corner if it can be
pub(crate) fn section(h: usize, dividers: &[usize]) -> Span {
    let bounds: Vec<usize> = std::iter::once(0)
        .chain(dividers.iter().copied())
        .chain(std::iter::once(h.saturating_sub(1)))
        .collect();
    let (start, end) = bounds
        .windows(2)
        .map(|w| (w[0] + 1, w[1]))
        .max_by_key(|&(a, b)| (b.saturating_sub(a), a))
        .unwrap_or((1, h.saturating_sub(1)));
    let (inner_start, inner_end) = (start.max(2), end.min(h.saturating_sub(2)));
    if inner_end > inner_start {
        Span {
            start: inner_start,
            end: inner_end,
        }
    } else {
        Span { start, end }
    }
}

/// The gaps of a layout, in cells
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spacing {
    /// The gap between two nodes in one rank
    pub node_gap: usize,
    /// The gap between two ranks
    pub rank_gap: usize,
    /// The gap between a group border and its members
    pub padding: usize,
}

/// A box of a known size
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub size: Size,
    /// The innermost group that holds the node. The core ignores this
    /// field for a note: see [`Graph::group_of`]
    pub group: Option<GroupId>,
    pub ports: Sides<Span>,
    /// A note: the core puts it on this side of its target. The target is
    /// an [`End`], so that a note can stand beside a group, such as a
    /// composite state
    pub beside: Option<(End, Side)>,
}

/// How a group arranges its members
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupFlow {
    /// The members take part in the layout of the parent
    Shared,
    /// The core lays out the members alone, then puts one box in the parent
    Own(Direction),
    /// The child groups stand side by side, with a divider column between
    /// two of them (concurrent state regions)
    Row,
}

/// A box around nodes and other groups
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    pub parent: Option<GroupId>,
    /// The size of the title text. A zero size means no title
    pub title: Size,
    pub flow: GroupFlow,
}

/// One end of an edge
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum End {
    Node(NodeId),
    /// The edge stops at the border of the group
    Group(GroupId),
}

/// The three labels of an edge: at the start, in the middle, at the end.
///
/// The type parameter is a [`Size`] in a graph and a [`Rect`] in a layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EdgeLabels<T> {
    pub start: Option<T>,
    pub middle: Option<T>,
    pub end: Option<T>,
}

// A derive would ask for `T: Default`, and `Rect` has no default.
impl<T> Default for EdgeLabels<T> {
    fn default() -> Self {
        Self {
            start: None,
            middle: None,
            end: None,
        }
    }
}

impl<T> EdgeLabels<T> {
    /// The label at one place
    pub(crate) fn at_mut(&mut self, place: labels::Place) -> &mut Option<T> {
        match place {
            labels::Place::Start => &mut self.start,
            labels::Place::Middle => &mut self.middle,
            labels::Place::End => &mut self.end,
        }
    }

    /// The three places in order. A `None` is a place without a label
    pub fn places(&self) -> [Option<&T>; 3] {
        [self.start.as_ref(), self.middle.as_ref(), self.end.as_ref()]
    }
}

/// The line style of an edge, as a key that the plugin chooses.
///
/// The core does not know solid, dotted or thick lines. It only compares
/// two keys, to apply the shared-cells rule (R6). A plugin gives one number
/// to each of its line styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StyleClass(pub u8);

/// The kind of a mark, as a key that the plugin chooses (an arrow, a
/// diamond, a circle). The core only compares two kinds: two edges share a
/// mark cell only with the same kind (R6), so the drawing shows each mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct MarkKind(pub u8);

/// The mark at each end of an edge, such as an arrow head; `None` for no
/// mark.
///
/// A struct with names is clearer than the `(bool, bool)` of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Marks {
    pub start: Option<MarkKind>,
    pub end: Option<MarkKind>,
}

/// A mark in a cell: the end that it points to, and its kind
pub(crate) type CellMark = (End, MarkKind);

/// A line from one end to another
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edge {
    pub from: End,
    pub to: End,
    pub labels: EdgeLabels<Size>,
    pub style: StyleClass,
    pub marks: Marks,
    /// False: the edge affects the placement, but it gets no route
    pub visible: bool,
    /// True: the route shares no cell with another route, except where
    /// two routes cross straight. A plugin sets it when each line carries
    /// its own labels, so that a shared trunk would make them ambiguous.
    pub alone: bool,
}

impl Edge {
    /// True if the route may share cells with another route (R6): the
    /// edge is not `alone` and has no label. A label on a shared trunk
    /// would read as the label of each line of the trunk.
    pub fn shares(&self) -> bool {
        !self.alone && self.labels.places().iter().all(Option::is_none)
    }
}

/// The input of the core
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Graph {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub groups: Vec<Group>,
    pub edges: Vec<Edge>,
    pub spacing: Spacing,
}

impl Graph {
    /// The target and the side of node `v`, if `v` is a note.
    ///
    /// A node with `beside` is a note only if its target exists and is not
    /// a note. Otherwise the core treats it as an ordinary node.
    pub fn note(&self, v: NodeId) -> Option<(End, Side)> {
        let (target, side) = self.nodes[v.0].beside?;
        let valid = match target {
            End::Node(t) => t != v && self.nodes.get(t.0)?.beside.is_none(),
            End::Group(g) => g.0 < self.groups.len(),
        };
        valid.then_some((target, side))
    }

    /// The innermost group that holds node `v`.
    ///
    /// A note is always in the group of its target: beside a node, in the
    /// group of the node; beside a group, in the parent of the group. This
    /// rule replaces `Node::group` for a note.
    pub fn group_of(&self, v: NodeId) -> Option<GroupId> {
        match self.note(v) {
            Some((End::Node(t), _)) => self.nodes[t.0].group,
            Some((End::Group(g), _)) => self.groups[g.0].parent,
            None => self.nodes[v.0].group,
        }
    }

    /// True if `end` is inside group `g`, at any depth. A group is not
    /// inside itself.
    pub fn inside(&self, end: End, g: GroupId) -> bool {
        inside(
            end,
            g,
            |v| self.group_of(v),
            |h| self.groups[h.0].parent,
            self.groups.len(),
        )
    }
}

/// True if `end` is inside group `g`, at any depth, with the group of each
/// node and the parent of each group. A group is not inside itself.
/// `groups` is the number of groups: a cycle of parents is not valid, and
/// the walk stops after that many steps.
pub(crate) fn inside(
    end: End,
    g: GroupId,
    group_of: impl Fn(NodeId) -> Option<GroupId>,
    parent: impl Fn(GroupId) -> Option<GroupId>,
    groups: usize,
) -> bool {
    let mut at = match end {
        End::Node(v) => group_of(v),
        End::Group(h) => parent(h),
    };
    for _ in 0..=groups {
        match at {
            Some(h) if h == g => return true,
            Some(h) => at = parent(h),
            None => return false,
        }
    }
    false
}

/// Place, route and label `graph`.
///
/// The stages: the placement, a margin of `route::MARGIN` cells for the
/// routes that go around the outside, the routes, the labels, and a trim
/// of the margin that no route uses.
///
/// The retry (plan section 1.2): each edge without a route and each label
/// without room grows its rank gap, the margin, or the room beside its end
/// nodes (see `retry::growth`). The next round places the graph again,
/// keeps each route that has no cell in a changed gap (moved with its
/// ranks), and routes the other edges again, the failed edges first. More
/// room beside a node moves the boxes across the ranks, so then all edges
/// route again.
///
/// The retry stops when nothing fails, when a round grows nothing, when
/// the number of failures does not fall in two rounds, or after
/// `edges + labels` rounds. The width plus the height of the layout (with
/// its margin) may grow to at most 4 times their first value: a round
/// that would pass that limit takes half of its growth, or less. The retry keeps the round with the fewest
/// failures. Each failure that stays gets a `Violation`. A label without
/// room can cover routes (see `place_labels`), but never a box or another
/// label. If it has no such place either, it gets no rectangle.
pub(crate) fn layout(graph: &Graph) -> Layout {
    reported(layout_with(graph, true).0)
}

/// `out`, after a debug event with its number of crossings. A crossing
/// shows only the vertical line in the drawing, so tools (cmp.py) read
/// the number from the event.
pub(crate) fn reported(out: Layout) -> Layout {
    tracing::debug!(crossings = counts(&out)[2], "graph layout");
    out
}

/// The layout, with the trim of unused growth if `trim` (see
/// `trim_pads`), and true if a trim could change it (the retry grew the
/// room beside a node or the pad of a group). `layout_widened` measures
/// the boxes on a layout without the trim: the trim moves the routes, and
/// the measure then gives other sizes.
pub(crate) fn layout_with(graph: &Graph, trim: bool) -> (Layout, bool) {
    let grown = std::cell::Cell::new(false);
    let flat = |g: &Graph, notes: usize, _: &[Option<usize>]| {
        let (out, more) = layout_flat(g, notes, trim);
        grown.set(grown.get() | more);
        out
    };
    let out = own::layout(graph, &flat).unwrap_or_else(|| flat(graph, 0, &[]));
    (out, grown.get())
}

/// The layout of `graph` with each group as a `Shared` group. Its
/// footnotes count on from `notes_before`.
fn layout_flat(graph: &Graph, notes_before: usize, trim: bool) -> (Layout, bool) {
    let edges = &graph.edges;
    let label_count: usize = edges
        .iter()
        .map(|e| e.labels.places().iter().flatten().count())
        .sum();
    // The edges at each end, to find the neighbours of a failed edge
    let mut at_end: BTreeMap<End, Vec<usize>> = BTreeMap::new();
    for (e, edge) in edges.iter().enumerate() {
        at_end.entry(edge.from).or_default().push(e);
        if edge.to != edge.from {
            at_end.entry(edge.to).or_default().push(e);
        }
    }
    let mut grow: Vec<usize> = Vec::new();
    let mut room = vec![0; graph.nodes.len()];
    let mut pad = vec![Sides::splat(0); graph.groups.len()];
    // The group that holds both ends of each edge (R8)
    let walls: Vec<Option<GroupId>> = edges.iter().map(|e| check::holder(graph, e)).collect();
    let placed = place_with(graph, &grow, &room, &pad);
    let mut ranks = placed.ranks.clone();
    let mut margin = route::MARGIN;
    let mut boxes = Boxes::new(graph, placed).grown(margin);
    let _budget = router::Budget::new(work_budget(boxes.size, edges.len()));
    let mut routed = route(&boxes, edges);
    let (mut labels, mut unplaced) = place_labels(
        edges,
        &routed.routes,
        &routed.occupied,
        &boxes,
        notes_before,
    );
    // The layout may grow to at most 4 times its first width plus height.
    let cap = 4 * (boxes.size.w + boxes.size.h);
    let mut best = Best::of(&boxes, &routed, &labels, &unplaced);
    best.round = Some(Round {
        grow: grow.clone(),
        room: room.clone(),
        pad: pad.clone(),
        margin,
        ranks: ranks.clone(),
    });
    let mut calm = 0;
    let mut before: (Vec<Stuck>, Vec<Unplaced>) = (Vec::new(), Vec::new());
    let mut older: (Vec<Stuck>, Vec<Unplaced>) = (Vec::new(), Vec::new());
    for _ in 0..edges.len() + label_count {
        // The work budget is spent: the failed edges keep their fallbacks.
        if (routed.stuck.is_empty() && unplaced.is_empty()) || router::spent() {
            break;
        }
        let add = retry::growth(
            &ranks,
            edges,
            &routed.stuck,
            [(&before.0, &before.1), (&older.0, &older.1)],
            &unplaced,
            &|e: usize, place: Option<Place>| {
                let g = walls[e]?;
                let r = boxes.groups[g.0].rect;
                // The failure is where its route is: the label's end or the
                // middle of the route, or the start of a stuck route
                let cells = &routed.routes[e].as_ref()?.cells.to_vec();
                let (x, y) = match place {
                    Some(Place::End) => cells[cells.len() - 1],
                    Some(Place::Middle) => cells[cells.len() / 2],
                    _ => cells[0],
                };
                let near = [
                    (y.saturating_sub(r.y), Side::Top),
                    (r.right().saturating_sub(x + 1), Side::Right),
                    (r.bottom().saturating_sub(y + 1), Side::Bottom),
                    (x.saturating_sub(r.x), Side::Left),
                ];
                near.into_iter().min_by_key(|n| n.0).map(|n| (g, n.1))
            },
        );
        // Place with the growth. A layout that would pass the limit takes
        // half of the growth, and so on, until it fits or nothing is left.
        let mut add = add;
        let (placed, next_grow, next_room, next_pad) = loop {
            if add.is_empty() {
                break (None, Vec::new(), Vec::new(), Vec::new());
            }
            let mut g = grow.clone();
            g.resize(add.gaps.len().max(g.len()), 0);
            g.iter_mut().zip(&add.gaps).for_each(|(g, a)| *g += a);
            let mut r = room.clone();
            for &(v, by) in &add.room {
                r[v] += by;
            }
            r.iter_mut().for_each(|r| *r += add.everywhere);
            let mut p = pad.clone();
            for &(g, side, by) in &add.pads {
                *p[g].get_mut(side) += by;
            }
            let placed = place_with(graph, &g, &r, &p);
            let m = 2 * (margin + add.margin);
            if placed.size.w + placed.size.h + 2 * m <= cap {
                break (Some(placed), g, r, p);
            }
            add = add.halved();
        };
        let Some(placed) = placed else { break };
        older = std::mem::replace(&mut before, (routed.stuck.clone(), unplaced.clone()));
        grow = next_grow;
        room = next_room;
        pad = next_pad;
        let old_margin = margin;
        margin += add.margin;
        // The failed edges, the edges that share an end with them (their
        // routes can take the ports), and the edges with a failed label
        // route again.
        let mut again = vec![false; edges.len()];
        for s in &routed.stuck {
            let stuck = &edges[s.edge.0];
            again[s.edge.0] = true;
            for end in [stuck.from, stuck.to] {
                for &e in at_end.get(&end).into_iter().flatten() {
                    again[e] = true;
                }
            }
        }
        for u in &unplaced {
            again[u.edge] = true;
        }
        let kept = keep(
            edges,
            &routed.routes,
            &again,
            (&boxes, &ranks, old_margin),
            (&placed, margin),
        );
        let first: Vec<usize> = routed.stuck.iter().map(|s| s.edge.0).collect();
        ranks = placed.ranks.clone();
        boxes = Boxes::new(graph, placed).grown(margin);
        routed = route_with(&boxes, edges, kept, &first);
        (labels, unplaced) = place_labels(
            edges,
            &routed.routes,
            &routed.occupied,
            &boxes,
            notes_before,
        );
        // Stop when the failures do not fall in two rounds.
        if failures(&routed, &unplaced) < best.failures {
            best = Best::of(&boxes, &routed, &labels, &unplaced);
            best.round = Some(Round {
                grow: grow.clone(),
                room: room.clone(),
                pad: pad.clone(),
                margin,
                ranks: ranks.clone(),
            });
            calm = 0;
        } else {
            calm += 1;
            if calm >= 2 {
                break;
            }
        }
    }
    let grown = best.round.as_ref().is_some_and(|r| {
        r.room.iter().any(|&v| v > 0) || r.pad.iter().any(|p| *p != Sides::splat(0))
    });
    let best = if trim {
        trim_pads(graph, best, notes_before)
    } else {
        best
    };
    (best.layout(edges, notes_before), grown)
}

/// The most attempts of `trim_pads` for one layout
const TRIM_TRIES: usize = 12;

/// The growth of one round of the retry
#[derive(Clone)]
struct Round {
    grow: Vec<usize>,
    room: Vec<usize>,
    pad: Vec<Sides<usize>>,
    margin: usize,
    ranks: Ranks,
}

/// The routes of the round before that stay in the next placement: each
/// route that is not `again`, that crosses no gap that changed, and whose
/// two ends move by the same amount across the ranks, moved with its ranks
/// (`retry::moved`). The route stage tests that a kept route is still
/// legal (`fits`, `agrees`).
fn keep(
    edges: &[Edge],
    routes: &[Option<Route>],
    again: &[bool],
    (boxes, ranks, old_margin): (&Boxes, &Ranks, usize),
    (placed, margin): (&Placement, usize),
) -> Vec<Option<Route>> {
    let changed = retry::changed_gaps(ranks, &placed.ranks);
    let across = |r: &Rect| if ranks.across { r.y } else { r.x } as i64;
    let shift_of = |end: End| -> i64 {
        let (old, new) = match end {
            End::Node(v) => (boxes.nodes[v.0], placed.nodes[v.0]),
            End::Group(g) => (boxes.groups[g.0].rect, placed.groups[g.0].rect),
        };
        across(&new) - (across(&old) - old_margin as i64)
    };
    routes
        .iter()
        .enumerate()
        .map(|(e, r)| {
            let stays = !again[e] && !retry::crosses_change(ranks, &edges[e], &changed);
            let r = r.as_ref().filter(|r| stays && !r.fallback)?;
            let shift = shift_of(edges[e].from);
            if shift != shift_of(edges[e].to) {
                return None;
            }
            retry::moved(r, ranks, &placed.ranks, (old_margin, margin), shift)
        })
        .collect()
}

/// Remove the growth that the best round of the retry does not use (plan
/// review b4): the room beside the nodes, the rank gaps, and the pad
/// cells of the groups that no route, label, box or group uses. A pad, a
/// room and a gap grow in the retry, and a later round can make them too
/// large.
///
/// Each attempt places the graph again with less growth; the routes move
/// with their ends (`keep`), and the route stage tests each kept route.
/// An attempt is taken only if the final layout has no more problems, no
/// more footnotes and no more crossings than the layout before the trim
/// (`counts`). All attempts together are at most `TRIM_TRIES`:
/// - the room of all nodes at once: none, else half;
/// - the growth of all rank gaps at once: none, else half;
/// - the unused pad cells of all sides of all groups at once (the lines
///   next to the border, after the normal padding, with no box, group or
///   label, and with only routes that go straight across them), else
///   half of them, and so on; again while a pass takes something.
fn trim_pads(graph: &Graph, mut best: Best, notes_before: usize) -> Best {
    let Some(mut round) = best.round.clone() else {
        return best;
    };
    let edges = &graph.edges;
    let padding = graph.spacing.padding;
    let limit = final_counts(&best, edges, notes_before);
    let tries = std::cell::Cell::new(0);
    let attempt = |best: &mut Best, round: &mut Round, next: Round| -> bool {
        if tries.get() == TRIM_TRIES {
            return false;
        }
        tries.set(tries.get() + 1);
        let placed = place_with(graph, &next.grow, &next.room, &next.pad);
        let kept = keep(
            edges,
            &best.routes,
            &vec![false; edges.len()],
            (&best.boxes, &round.ranks, round.margin),
            (&placed, next.margin),
        );
        let ranks = placed.ranks.clone();
        let boxes = Boxes::new(graph, placed).grown(next.margin);
        let routed = route_with(&boxes, edges, kept, &[]);
        let (labels, unplaced) = place_labels(
            edges,
            &routed.routes,
            &routed.occupied,
            &boxes,
            notes_before,
        );
        let candidate = Best::of(&boxes, &routed, &labels, &unplaced);
        let counts = final_counts(&candidate, edges, notes_before);
        if counts.iter().zip(&limit).any(|(n, most)| n > most) {
            return false;
        }
        *best = candidate;
        *round = Round { ranks, ..next };
        best.round = Some(round.clone());
        true
    };
    // The room first: then the pads can lose the cells that the room left
    // empty.
    if round.room.iter().any(|&v| v > 0) {
        for part in [1, 2] {
            let mut next = round.clone();
            next.room.iter_mut().for_each(|v| *v -= *v / part);
            if attempt(&mut best, &mut round, next) {
                break;
            }
        }
    }
    // The growth of the rank gaps next: none, else half. Not with a label
    // without room: no rule keeps its fallback place apart from the other
    // labels, and a smaller gap can move it next to one.
    if limit[0] == 0 && round.grow.iter().any(|&v| v > 0) {
        for part in [1, 2] {
            let mut next = round.clone();
            next.grow.iter_mut().for_each(|v| *v -= *v / part);
            if attempt(&mut best, &mut round, next) {
                break;
            }
        }
    }
    // A trim moves the content, so a pass can find more unused cells.
    loop {
        let mut unused: Vec<(usize, Side, usize)> = Vec::new();
        for g in 0..round.pad.len() {
            for side in Side::ALL {
                let have = *round.pad[g].get(side);
                if have == 0 {
                    continue;
                }
                let title = graph.groups[g].title.h.saturating_sub(1);
                let normal = padding + if side == Side::Top { title } else { 0 };
                let free = empty_band(&best, g, side).saturating_sub(normal).min(have);
                if free > 0 {
                    unused.push((g, side, free));
                }
            }
        }
        let mut taken = false;
        while !unused.is_empty() && !taken {
            let mut next = round.clone();
            for &(g, side, free) in &unused {
                *next.pad[g].get_mut(side) -= free;
            }
            taken = attempt(&mut best, &mut round, next);
            if tries.get() == TRIM_TRIES {
                break;
            }
            unused = unused
                .into_iter()
                .map(|(g, side, free)| (g, side, free / 2))
                .filter(|u| u.2 > 0)
                .collect();
        }
        if !taken {
            break;
        }
    }
    best
}

/// The problems, the footnotes and the crossings of the final layout of
/// `best`
fn final_counts(best: &Best, edges: &[Edge], notes_before: usize) -> [usize; 3] {
    counts(&best.clone().finish(edges, notes_before))
}

/// The problems, the footnotes and the crossings of a final layout. A
/// footnote counts again: a label in a footnote is farther from its line
/// than a label that covers other lines.
fn counts(out: &Layout) -> [usize; 3] {
    // Two bits for each cell: a route goes straight across it, a route
    // goes straight down through it
    let points = || out.edges.iter().flatten().flat_map(|r| r.cells.points());
    let width = points().fold(out.size.w, |w, c| w.max(c.0 + 1));
    let height = points().fold(out.size.h, |h, c| h.max(c.1 + 1));
    let mut seen = vec![0u8; (width * height).div_ceil(4)];
    let mut crossings = 0;
    for route in out.edges.iter().flatten() {
        let cells = route.cells.to_vec();
        for (k, &(x, y)) in cells.iter().enumerate() {
            let bit = match straight_at(&cells, k) {
                Some(Axis::Across) => 1,
                Some(Axis::Down) => 2,
                None => continue,
            };
            let at = y * width + x;
            let (byte, shift) = (at / 4, 2 * (at % 4));
            let before = seen[byte] >> shift & 3;
            seen[byte] |= bit << shift;
            if before != 3 && before | bit == 3 {
                crossings += 1;
            }
        }
    }
    let notes = out.fallbacks.iter().filter(|f| f.note.is_some()).count();
    [texts::problem_count(out), notes, crossings]
}

/// The number of lines (rows or columns) next to the border of group `g`
/// on `side`, from the border inward, that the layout can do without: no
/// box, group or label is in the line, and each route cell in it goes
/// straight across it (the route gets shorter by one cell)
fn empty_band(best: &Best, g: usize, side: Side) -> usize {
    let r = best.boxes.groups[g].rect;
    let inner = Rect::new(
        r.x + 1,
        r.y + 1,
        r.w.saturating_sub(2),
        r.h.saturating_sub(2),
    );
    let inside_g =
        |c: &Rect| c.x > r.x && c.y > r.y && c.right() < r.right() && c.bottom() < r.bottom();
    let solid: Vec<Rect> = best
        .boxes
        .nodes
        .iter()
        .copied()
        .chain(
            best.boxes
                .groups
                .iter()
                .enumerate()
                .filter(|&(h, b)| h != g && inside_g(&b.rect))
                .map(|(_, b)| b.rect),
        )
        .chain(
            best.labels
                .iter()
                .flat_map(|l| l.places().into_iter().flatten().copied()),
        )
        .collect();
    // The route cells with the axis of a straight step through them
    let cells: Vec<((usize, usize), Option<Axis>)> = best
        .routes
        .iter()
        .flatten()
        .flat_map(|route| {
            let cells = route.cells.to_vec();
            (0..cells.len())
                .map(|k| (cells[k], straight_at(&cells, k)))
                .collect::<Vec<_>>()
        })
        .collect();
    let (rows, along) = match side {
        Side::Top | Side::Bottom => (true, Axis::Down),
        Side::Left | Side::Right => (false, Axis::Across),
    };
    let free = |(x, y): (usize, usize)| {
        !solid.iter().any(|b| b.contains_point(x, y))
            && cells.iter().all(|&(c, a)| c != (x, y) || a == Some(along))
    };
    let count = if rows { inner.h } else { inner.w };
    (0..count)
        .take_while(|&d| {
            let line: Vec<(usize, usize)> = match side {
                Side::Top => (inner.x..inner.right()).map(|x| (x, inner.y + d)).collect(),
                Side::Bottom => (inner.x..inner.right())
                    .map(|x| (x, inner.bottom() - 1 - d))
                    .collect(),
                Side::Left => (inner.y..inner.bottom())
                    .map(|y| (inner.x + d, y))
                    .collect(),
                Side::Right => (inner.y..inner.bottom())
                    .map(|y| (inner.right() - 1 - d, y))
                    .collect(),
            };
            line.into_iter().all(free)
        })
        .count()
}

/// The search states that the route searches of one layout may visit
/// together: `CELL_WORK` for each cell of the first layout and
/// `EDGE_WORK` for each edge, at least `MIN_WORK`. It is a guard against
/// an input that would take minutes; a normal input does not spend it. A
/// failed edge after that gets its fallback route and a Violation.
fn work_budget(size: Size, edges: usize) -> u64 {
    (CELL_WORK * size.w as u64 * size.h as u64 + EDGE_WORK * edges as u64).max(MIN_WORK)
}

/// The search states for each cell of the first layout
const CELL_WORK: u64 = 16;
/// The least work budget: a small layout never meets the budget
const MIN_WORK: u64 = 2_000_000;
/// The search states for each edge
const EDGE_WORK: u64 = 1000;

/// The failures of one round. A label without a fallback row of its own
/// counts two times, so a round that gives it a row is better.
fn failures(routed: &Routed, unplaced: &[Unplaced]) -> usize {
    routed.stuck.len() + unplaced.len() + unplaced.iter().filter(|u| !u.row).count()
}

/// Route the edges between boxes that the plugin placed itself (for
/// example, the row flow of C4): no ranks and no retry. `nodes` and `groups`
/// hold the rectangles of the nodes and the groups of `graph`, inside a
/// layout of `size`. The routes can use a margin around the layout, as
/// wide as the longest label plus 2. A label
/// without room gets a fallback or a footnote, as in `layout`.
///
/// The result is trimmed; the second value is the shift `(dx, dy)` of the
/// plugin coordinates: a cell `(x, y)` of the plugin is at
/// `(x + dx, y + dy)` in the layout. Each shift is 0 or more.
pub(crate) fn layout_placed(
    graph: &Graph,
    nodes: Vec<Rect>,
    groups: Vec<GroupBox>,
    size: Size,
) -> (Layout, (usize, usize)) {
    let edges = &graph.edges;
    // The margin holds the longest label beside a line that goes around
    // the boxes; the trim removes the margin that no line uses.
    let margin = edges
        .iter()
        .flat_map(|e| {
            e.labels
                .places()
                .into_iter()
                .flatten()
                .map(|l| l.w.max(l.h))
        })
        .max()
        .map_or(route::MARGIN, |w| (w + 2).max(route::MARGIN));
    let boxes = Boxes::new(
        graph,
        Placement {
            size,
            nodes,
            groups,
            reversed: vec![false; edges.len()],
            lanes: vec![Vec::new(); edges.len()],
            ranks: Ranks::default(),
        },
    )
    .grown(margin);
    // One round, with the same end as the last round of `layout`
    // (`Best::finish`), so that the two paths cannot differ there.
    let _budget = router::Budget::new(work_budget(boxes.size, edges.len()));
    let routed = route(&boxes, edges);
    let (labels, unplaced) = place_labels(edges, &routed.routes, &routed.occupied, &boxes, 0);
    let best = Best::of(&boxes, &routed, &labels, &unplaced);
    let (out, (x0, y0)) = best.finish(edges, 0).trimmed_by();
    (reported(out), (margin - x0, margin - y0))
}

/// The round of the retry with the fewest failures
#[derive(Clone)]
struct Best {
    failures: usize,
    /// The growth of this round (see `trim_pads`); `None` for a layout
    /// without a retry
    round: Option<Round>,
    boxes: Boxes,
    routes: Vec<Option<Route>>,
    violations: Vec<Violation>,
    labels: Vec<EdgeLabels<Rect>>,
    unplaced: Vec<Unplaced>,
}

impl Best {
    fn of(
        boxes: &Boxes,
        routed: &Routed,
        labels: &[EdgeLabels<Rect>],
        unplaced: &[Unplaced],
    ) -> Self {
        Self {
            failures: failures(routed, unplaced),
            round: None,
            boxes: boxes.clone(),
            routes: routed.routes.clone(),
            violations: routed.violations.clone(),
            labels: labels.to_vec(),
            unplaced: unplaced.to_vec(),
        }
    }

    fn layout(self, edges: &[Edge], notes_before: usize) -> Layout {
        self.finish(edges, notes_before).trimmed()
    }

    /// The layout of this round, not yet trimmed
    fn finish(self, edges: &[Edge], notes_before: usize) -> Layout {
        // The fallback routes of the best round get a route that enters no
        // box. Then the labels find their places again.
        let mut routes = self.routes;
        // The fallback stage has a budget of its own: a fallback route that
        // enters no box needs a search, also after a spent budget.
        let (labels, unplaced) = if routes.iter().flatten().any(|r| r.fallback) {
            router::set_budget(work_budget(self.boxes.size, edges.len()));
            let occupied = route::route_fallbacks(&self.boxes, edges, &mut routes);
            place_labels(edges, &routes, &occupied, &self.boxes, notes_before)
        } else {
            (self.labels, self.unplaced)
        };
        let mut violations = self.violations;
        // A fallback route that leaves the group of its edge (R8): the
        // plugin then says that the line leaves its group.
        for (e, route) in routes.iter().enumerate() {
            let Some(route) = route.as_ref().filter(|r| r.fallback) else {
                continue;
            };
            let Some(g) = self.boxes.holder(&edges[e]) else {
                continue;
            };
            let r = self.boxes.groups[g.0].rect;
            let out = |&(x, y): &(usize, usize)| {
                x <= r.x || y <= r.y || x + 1 >= r.right() || y + 1 >= r.bottom()
            };
            if route.cells.iter().any(|c| out(&c)) {
                violations.push(Violation {
                    rule: Rule::LeavesGroup,
                    item: Item::Edge(EdgeId(e)),
                    other: Some(Item::Group(g)),
                });
            }
        }
        violations.extend(unplaced.iter().map(|u| Violation {
            rule: Rule::Label,
            item: Item::Edge(EdgeId(u.edge)),
            other: None,
        }));
        for (route, labels) in routes.iter_mut().zip(labels) {
            if let Some(route) = route {
                route.labels = labels;
            }
        }
        Layout {
            size: self.boxes.size,
            nodes: self.boxes.nodes,
            groups: self.boxes.groups,
            edges: routes,
            violations,
            fallbacks: unplaced
                .iter()
                .map(|u| Fallback {
                    edge: EdgeId(u.edge),
                    place: u.place,
                    note: u.note,
                })
                .collect(),
        }
    }
}

/// The place of a group in a layout
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GroupBox {
    /// The rectangle, with its border
    pub rect: Rect,
    /// The cells of the title text, on the border or inside the rectangle.
    /// A group without a title has a rectangle of zero size here
    pub title: Rect,
    /// The divider columns of a `Row` group. Empty for the other flows
    pub dividers: Vec<usize>,
}

/// The cells of a route, kept as its first cell, its corners and its last
/// cell. The route has each cell between two points: two points after
/// each other are in one row or in one column. Thus a long route takes a
/// few points, and the routes of a trunk do not copy its cells.
///
/// A path from a list of cells where a cell is not next to the cell
/// before it (a route that breaks R4) keeps the jump.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Path {
    points: Vec<(usize, usize)>,
    /// The points after which the path jumps to the next point, sorted
    jumps: Vec<usize>,
    len: usize,
}

impl Path {
    pub fn from_cells(cells: &[(usize, usize)]) -> Self {
        let next_to =
            |a: (usize, usize), b: (usize, usize)| a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1;
        let mut path = Path {
            points: Vec::new(),
            jumps: Vec::new(),
            len: cells.len(),
        };
        for (k, &c) in cells.iter().enumerate() {
            // A cell in the middle of a straight run is not a point.
            if let (Some(&a), Some(&b)) = (k.checked_sub(1).map(|p| &cells[p]), cells.get(k + 1)) {
                if next_to(a, c) && next_to(c, b) && a.0 + b.0 == 2 * c.0 && a.1 + b.1 == 2 * c.1 {
                    continue;
                }
            }
            if k > 0 && !next_to(cells[k - 1], c) {
                path.jumps.push(path.points.len() - 1);
            }
            path.points.push(c);
        }
        path
    }

    /// The number of cells
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn first(&self) -> Option<(usize, usize)> {
        self.points.first().copied()
    }

    pub fn last(&self) -> Option<(usize, usize)> {
        self.points.last().copied()
    }

    /// The first cell, the corners and the last cell
    pub fn points(&self) -> &[(usize, usize)] {
        &self.points
    }

    /// Each cell, in order
    pub fn iter(&self) -> impl Iterator<Item = (usize, usize)> + Clone + '_ {
        let runs = self.points.windows(2).enumerate().flat_map(move |(i, w)| {
            let (a, b) = (w[0], w[1]);
            let jump = self.jumps.binary_search(&i).is_ok();
            let steps = if jump {
                1
            } else {
                a.0.abs_diff(b.0) + a.1.abs_diff(b.1)
            };
            (1..=steps).map(move |s| {
                if jump {
                    b
                } else {
                    (toward(a.0, b.0, s), toward(a.1, b.1, s))
                }
            })
        });
        self.first().into_iter().chain(runs)
    }

    pub fn to_vec(&self) -> Vec<(usize, usize)> {
        self.iter().collect()
    }

    /// The path of the cells that `f` gives for each cell
    pub fn map(&self, f: impl Fn((usize, usize)) -> (usize, usize)) -> Self {
        Self::from_cells(&self.iter().map(f).collect::<Vec<_>>())
    }
}

/// `s` steps from `a` toward `b`
fn toward(a: usize, b: usize, s: usize) -> usize {
    if b >= a {
        a + s.min(b - a)
    } else {
        a - s.min(a - b)
    }
}

/// The cells of one edge.
///
/// The first cell is next to the `from` end, and the last cell is next to the
/// `to` end, also when `reversed` is true. Each cell is `(x, y)`. A route
/// does not enter a node: its end cells are one cell outside the border,
/// as the endpoints of the router are. The drawing stage can then put a
/// junction on the border cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Route {
    pub cells: Path,
    pub labels: EdgeLabels<Rect>,
    /// True if the placement turned the edge to break a cycle
    pub reversed: bool,
    /// True for the direct route of an edge without a legal route (it has
    /// a `Violation`); the drawing can show it in a different way
    pub fallback: bool,
    /// The side of the first cell and of the last cell where its box is.
    /// A mark in an end cell points to that side, and the line meets the
    /// border there. A route of one cell has no neighbour cell that would
    /// give this side.
    pub toward: (Side, Side),
}

/// The output of the core
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    pub size: Size,
    pub nodes: Vec<Rect>,
    pub groups: Vec<GroupBox>,
    /// `None` for an invisible edge
    pub edges: Vec<Option<Route>>,
    pub violations: Vec<Violation>,
    /// Each label without room, in the order of the edges. Its rectangle
    /// (in `Route::labels`) is a fallback row beside its line, or the
    /// marker of a footnote.
    pub fallbacks: Vec<Fallback>,
}

/// A label without room (see `Layout::fallbacks`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fallback {
    pub edge: EdgeId,
    pub place: Place,
    /// `Some(n)`: the rectangle holds the marker `[n]`, and the plugin
    /// writes the label as `[n] text` in a list below the drawing.
    pub note: Option<usize>,
}

/// How near to its end a start or end label stands: it covers or touches
/// one of the first (or last) `NEAR_END + 1` cells of its route. A label
/// such as a multiplicity has a wrong meaning near the other end.
pub(crate) const NEAR_END: usize = 6;

/// True if `cell` is in `r` or next to a side of `r`
pub(crate) fn touches(r: &Rect, (x, y): (usize, usize)) -> bool {
    let across = (r.x..r.right()).contains(&x);
    let down = (r.y..r.bottom()).contains(&y);
    (across && (down || y + 1 == r.y || y == r.bottom()))
        || (down && (x + 1 == r.x || x == r.right()))
}

/// The direction of a route through a cell where it does not turn
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Across,
    Down,
}

/// The axis of `cells[k]` if the route goes straight through the cell.
/// `None` at an end cell or a corner.
pub(crate) fn straight_at(cells: &[(usize, usize)], k: usize) -> Option<Axis> {
    let cell = cells[k];
    match (k.checked_sub(1).map(|p| cells[p]), cells.get(k + 1)) {
        (Some(p), Some(n)) if p.1 == cell.1 && n.1 == cell.1 => Some(Axis::Across),
        (Some(p), Some(n)) if p.0 == cell.0 && n.0 == cell.0 => Some(Axis::Down),
        _ => None,
    }
}

/// The mark in cell `k` of a route of `len` cells, if the cell holds a
/// mark of `edge`
pub(crate) fn mark_at(edge: &Edge, k: usize, len: usize) -> Option<CellMark> {
    match (k == 0, k + 1 == len) {
        (true, _) if edge.marks.start.is_some() => edge.marks.start.map(|m| (edge.from, m)),
        (_, true) => edge.marks.end.map(|m| (edge.to, m)),
        _ => None,
    }
}

impl Layout {
    /// The layout without the empty rows and columns at its sides
    fn trimmed(self) -> Self {
        self.trimmed_by().0
    }

    /// As `trimmed`, with the shift `(x0, y0)` that each cell took: a cell
    /// `(x, y)` is now at `(x - x0, y - y0)`
    fn trimmed_by(mut self) -> (Self, (usize, usize)) {
        let labels = self
            .edges
            .iter()
            .flatten()
            .flat_map(|r| r.labels.places().into_iter().flatten());
        let boxes = self
            .nodes
            .iter()
            .chain(self.groups.iter().map(|b| &b.rect))
            .chain(labels)
            .filter(|r| r.w > 0 && r.h > 0)
            .map(|r| (r.x, r.y, r.right(), r.bottom()));
        let cells = self
            .edges
            .iter()
            .flatten()
            .flat_map(|r| r.cells.iter())
            .map(|(x, y)| (x, y, x + 1, y + 1));
        let Some((x0, y0, x1, y1)) = boxes
            .chain(cells)
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        else {
            self.size = Size::default();
            return (self, (0, 0));
        };
        let shift = |r: &mut Rect| {
            r.x = r.x.saturating_sub(x0);
            r.y = r.y.saturating_sub(y0);
        };
        self.nodes.iter_mut().for_each(shift);
        for b in &mut self.groups {
            shift(&mut b.rect);
            shift(&mut b.title);
            b.dividers.iter_mut().for_each(|x| *x -= x0);
        }
        for route in self.edges.iter_mut().flatten() {
            route.cells = route.cells.map(|c| (c.0 - x0, c.1 - y0));
            let labels = &mut route.labels;
            [&mut labels.start, &mut labels.middle, &mut labels.end]
                .into_iter()
                .flatten()
                .for_each(shift);
        }
        self.size = Size::new(x1 - x0, y1 - y0);
        (self, (x0, y0))
    }
}

/// The part of a graph that a [`Violation`] is about
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Item {
    Node(NodeId),
    Group(GroupId),
    Edge(EdgeId),
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Item::Node(id) => write!(f, "node {}", id.0),
            Item::Group(id) => write!(f, "group {}", id.0),
            Item::Edge(id) => write!(f, "edge {}", id.0),
        }
    }
}

/// A broken rule of a layout.
///
/// The fields are data, not text, so that a test can compare them. The
/// plugin writes the `Display` text into its diagnostics. The order sorts
/// by rule first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Violation {
    pub rule: Rule,
    pub item: Item,
    /// The second part, if the rule is about two parts
    pub other: Option<Item>,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.rule, self.item)?;
        if let Some(other) = self.other {
            write!(f, " and {other}")?;
        }
        Ok(())
    }
}

/// The labels of a layout that a reader cannot see: a requested label
/// without a rectangle, or a label rectangle that shares a cell with
/// another label or with a node
pub(crate) fn hidden_labels(graph: &Graph, layout: &Layout) -> usize {
    let overlap = |a: &Rect, b: &Rect| {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    };
    let rects: Vec<Rect> = layout
        .edges
        .iter()
        .flatten()
        .flat_map(|r| r.labels.places().into_iter().flatten().copied())
        .collect();
    let mut hidden = 0;
    let mut k = 0;
    for (edge, route) in graph.edges.iter().zip(&layout.edges) {
        let Some(route) = route else { continue };
        for (want, got) in edge.labels.places().into_iter().zip(route.labels.places()) {
            match (want, got) {
                (Some(_), None) => hidden += 1,
                (Some(_), Some(r)) => {
                    let me = k;
                    k += 1;
                    let covered = rects
                        .iter()
                        .enumerate()
                        .any(|(j, o)| j != me && overlap(r, o))
                        || layout.nodes.iter().any(|n| overlap(r, n));
                    hidden += usize::from(covered);
                }
                (None, Some(_)) => k += 1,
                (None, None) => {}
            }
        }
    }
    hidden
}

/// In a debug build, panic if the layout breaks a rule that it does not
/// report, or hides a label. A plugin calls it after `layout`.
pub(crate) fn debug_assert_sound(graph: &Graph, layout: &Layout) {
    if cfg!(debug_assertions) {
        let failed: Vec<Item> = layout.violations.iter().map(|v| v.item).collect();
        let unreported = check(graph, layout)
            .into_iter()
            .find(|v| !failed.contains(&v.item) && !v.other.is_some_and(|o| failed.contains(&o)));
        assert!(
            unreported.is_none(),
            "a broken rule without a violation: {unreported:?}"
        );
        assert_eq!(hidden_labels(graph, layout), 0, "a hidden label");
    }
}

/// A fast hash for small keys such as cells (FxHash). The default hash
/// (SipHash) was a large part of the cost of a route search, which looks
/// up a cell several times for each step. The core never iterates a hash
/// map, so the order of the hash does not matter.
#[derive(Default, Clone, Copy)]
pub(crate) struct CellHasher(u64);

impl std::hash::Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
}

/// A hash map with the fast hash of `CellHasher`
pub(crate) type FastMap<K, V> =
    std::collections::HashMap<K, V, std::hash::BuildHasherDefault<CellHasher>>;
/// A hash set with the fast hash of `CellHasher`
pub(crate) type FastSet<K> =
    std::collections::HashSet<K, std::hash::BuildHasherDefault<CellHasher>>;

/// The crossings between adjacent ranks after the order stage of this
/// core, with its lanes in their slots. The layered core gives the same
/// number for its own order stage, so a test can compare the two.
#[cfg(test)]
pub(crate) fn order_crossings(graph: &Graph) -> usize {
    let ranked = rank::rank_units(graph, &tree::Tree::new(graph));
    let pos = order::order_units(graph, &ranked);
    let mut layers = vec![Vec::new(); ranked.rank_count];
    let ranked_units = (0..ranked.rank.len())
        .filter(|&u| u >= graph.nodes.len() || graph.note(NodeId(u)).is_none());
    for u in ranked_units {
        layers[ranked.rank[u]].push(u);
    }
    for layer in &mut layers {
        layer.sort_by_key(|&u| pos[u]);
    }
    let mut down = vec![Vec::new(); ranked.rank.len()];
    for &(a, b) in &ranked.pairs {
        if ranked.rank[b] == ranked.rank[a] + 1 {
            down[a].push(b);
        }
    }
    order::crossings(&layers, &down, &mut vec![0; ranked.rank.len()])
}

#[cfg(test)]
mod path_tests {
    use super::Path;
    use proptest::prelude::*;

    #[test]
    fn a_path_keeps_the_ends_and_the_corners() {
        let cells = [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 3)];
        let path = Path::from_cells(&cells);
        assert_eq!(path.points(), [(0, 0), (0, 2), (2, 2), (2, 3)]);
        assert_eq!(path.len(), 6);
        assert_eq!(path.to_vec(), cells);
    }

    proptest! {
        /// Each list of cells comes back the same, also with jumps and
        /// with cells two times (routes that break R4).
        #[test]
        fn a_path_gives_back_its_cells(
            steps in prop::collection::vec((0usize..4, 1usize..4), 0..30),
        ) {
            let mut cells: Vec<(usize, usize)> = vec![(10, 10)];
            for (dir, n) in steps {
                for _ in 0..n {
                    let (x, y) = *cells.last().unwrap();
                    cells.push(match dir {
                        0 => (x + 1, y),
                        1 => (x, y + 1),
                        2 => (x.saturating_sub(1), y),
                        _ => (x + 2, y + 3),
                    });
                }
            }
            prop_assert_eq!(Path::from_cells(&cells).to_vec(), cells);
        }
    }
}
