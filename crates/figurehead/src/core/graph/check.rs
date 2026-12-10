//! The rules of a layout, as a test that reads only a graph and a layout.
//!
//! R7 (two calls give the same layout) is a rule of `layout()`, not of one
//! layout. A test calls `layout()` two times to check it.
//!
//! The checker does not make a grid of the layout area: a deep nest of
//! groups can be very large and almost empty. It sorts the route cells two
//! times and finds the cells of a row or a column with a binary search.

use std::ops::Range;

use super::{
    straight_at, touches, Axis, CellMark, Edge, EdgeId, EdgeLabels, End, Graph, GroupBox,
    GroupFlow, GroupId, Item, Layout, NodeId, Rect, Route, Side, Sides, Size, Span, Violation,
    NEAR_END,
};

/// A rule of section 2.2 of the plan
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    /// R1. No route cell is inside a node. A route ends one cell outside
    /// its nodes, so this rule has no exception for the nodes of the edge.
    RouteInNode,
    /// R2. Each label has the requested size and is inside the layout. A
    /// start or end label covers or touches one of the `NEAR_END + 1` route
    /// cells at its end. It
    /// shares no cell with a node, a group border, a title, a divider,
    /// another label or another route. A label can cover its own route, as
    /// an inline flowchart label does. Two labels in one row keep 1 free
    /// cell between them.
    Label,
    /// R3. Each node and title has the requested size. Each member is inside
    /// its group, clear of the border. The boxes, the title and the
    /// dividers of one group do not overlap. All boxes are inside the
    /// layout.
    Boxes,
    /// R4. A visible edge has a route; an invisible edge has none. A route
    /// is a connected orthogonal path inside the layout, with no cell two
    /// times. Each end cell is next to a port and leaves the side straight.
    /// A route of one cell has at most one mark.
    Path,
    /// R5. A route meets the frame of a group only where it crosses a
    /// border or a divider straight. It never enters a title or a corner.
    /// A route along a border or a divider would draw over it.
    GroupFrame,
    /// R6. Two routes share a cell only where they cross straight, or where
    /// they have the same style and the same start or the same end. A mark
    /// cell is shared only with a mark of the same end. Of two edges with
    /// the same ends, neither has all its cells in the other route: the
    /// reader must see both.
    SharedCell,
    /// R8. The route and the labels of an edge whose two ends are inside a
    /// group stay inside the border of that group (review b4, item I1).
    LeavesGroup,
}

/// One route cell, in 16 bytes: a large layout has many
#[derive(Debug, Clone, Copy)]
struct Visit {
    x: u32,
    y: u32,
    edge: u32,
    /// `None` at an end cell or a corner
    straight: Option<Axis>,
    /// The mark in this cell: 0 for none, 1 for the start mark, 2 for
    /// the end mark (see `mark_at`)
    mark: u8,
}

impl Visit {
    fn x(&self) -> usize {
        self.x as usize
    }

    fn edge(&self) -> usize {
        self.edge as usize
    }

    /// The end that the mark in this cell points to, and its kind
    fn mark(&self, graph: &Graph) -> Option<CellMark> {
        let edge = &graph.edges[self.edge()];
        match self.mark {
            1 => edge.marks.start.map(|m| (edge.from, m)),
            2 => edge.marks.end.map(|m| (edge.to, m)),
            _ => None,
        }
    }
}

/// All route cells, sorted by row, for a search by position
struct Visits {
    by_row: Vec<Visit>,
}

impl Visits {
    fn new(mut by_row: Vec<Visit>) -> Self {
        by_row.sort_unstable_by_key(|v| (v.y, v.x, v.edge));
        Self { by_row }
    }

    /// The visits in row `y`, columns `xs`
    fn row(&self, y: usize, xs: Range<usize>) -> &[Visit] {
        let at = |v: &Visit, x: usize| (v.y as usize, v.x()) < (y, x);
        let lo = self.by_row.partition_point(|v| at(v, xs.start));
        let hi = self.by_row.partition_point(|v| at(v, xs.end));
        &self.by_row[lo..hi.max(lo)]
    }

    /// The visits in column `x`, rows `ys`
    fn column(&self, x: usize, ys: Range<usize>) -> impl Iterator<Item = &Visit> {
        ys.flat_map(move |y| self.row(y, x..x + 1))
    }

    /// The visits inside `r`, one row at a time
    fn inside(&self, r: Rect) -> impl Iterator<Item = &Visit> {
        (r.y..r.bottom()).flat_map(move |y| self.row(y, r.x..r.right()))
    }
}

/// Find each broken rule of `layout`.
///
/// The result is empty for a good layout. It is sorted, and it holds each
/// violation one time.
///
/// # Panics
///
/// If the lists of `layout` do not have the lengths of the lists of
/// `graph`. `layout()` makes them by construction.
pub(crate) fn check(graph: &Graph, layout: &Layout) -> Vec<Violation> {
    assert_eq!(graph.nodes.len(), layout.nodes.len(), "node count");
    assert_eq!(graph.groups.len(), layout.groups.len(), "group count");
    assert_eq!(graph.edges.len(), layout.edges.len(), "edge count");

    let mut found = Vec::new();
    check_boxes(graph, layout, &mut found);
    let visits = check_paths(graph, layout, &mut found);
    check_cells(layout, &visits, &mut found);
    check_shared(graph, layout, &visits, &mut found);
    check_labels(graph, layout, &visits, &mut found);
    check_inside(graph, layout, &mut found);
    found.sort_unstable();
    found.dedup();
    found
}

/// The routes that cross the frame of a group with no end of their edge
/// inside it (R5 for the layered layout): such a route goes around the
/// group. The route stage of C4 does not obey this rule, so it is not a
/// part of `check`.
pub(crate) fn foreign_frames(graph: &Graph, layout: &Layout) -> Vec<Violation> {
    let mut found = Vec::new();
    for (i, (edge, route)) in graph.edges.iter().zip(&layout.edges).enumerate() {
        let Some(route) = route else { continue };
        for (g, b) in layout.groups.iter().enumerate() {
            let (group, r) = (GroupId(g), b.rect);
            let ends_inside = graph.inside(edge.from, group) || graph.inside(edge.to, group);
            // A region of a `Row` group has no frame: only a divider, which
            // a route crosses straight (see `check`).
            let region = graph.groups[g]
                .parent
                .is_some_and(|p| graph.groups[p.0].flow == GroupFlow::Row);
            if r.w == 0 || r.h == 0 || ends_inside || region {
                continue;
            }
            let on_frame = |(x, y): (usize, usize)| {
                r.contains_point(x, y)
                    && (x == r.x || x + 1 == r.right() || y == r.y || y + 1 == r.bottom())
            };
            let hits_frame = route.cells.points().iter().copied().any(on_frame)
                || route.cells.segments().any(|(a, b)| {
                    if a.0 == b.0 {
                        let x = a.0;
                        let (lo, hi) = (a.1.min(b.1), a.1.max(b.1));
                        if x == r.x || x + 1 == r.right() {
                            lo < r.bottom() && hi >= r.y
                        } else if x > r.x && x + 1 < r.right() {
                            (lo <= r.y && r.y <= hi)
                                || (lo <= r.bottom() - 1 && r.bottom() - 1 <= hi)
                        } else {
                            false
                        }
                    } else if a.1 == b.1 {
                        let y = a.1;
                        let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
                        if y == r.y || y + 1 == r.bottom() {
                            lo < r.right() && hi >= r.x
                        } else if y > r.y && y + 1 < r.bottom() {
                            (lo <= r.x && r.x <= hi)
                                || (lo <= r.right() - 1 && r.right() - 1 <= hi)
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                });
            if hits_frame {
                let item = Item::Edge(EdgeId(i));
                add(&mut found, Rule::GroupFrame, item, Some(Item::Group(group)));
            }
        }
    }
    found
}

/// The innermost group that holds both ends of `edge`, if any. An edge
/// between a group and a member ends inside its border, so that group
/// holds it; a self loop of a group goes around it, in its parent.
pub(crate) fn holder(graph: &Graph, edge: &Edge) -> Option<GroupId> {
    holder_in(
        edge,
        |h| graph.groups.get(h.0).and_then(|g| g.parent),
        |v| graph.group_of(v),
        |end, g| graph.inside(end, g),
        graph.groups.len(),
    )
}

/// `holder`, with the parent of each group, the group of each node, the
/// `inside` test and the number of groups
pub(crate) fn holder_in(
    edge: &Edge,
    parent: impl Fn(GroupId) -> Option<GroupId>,
    group_of: impl Fn(NodeId) -> Option<GroupId>,
    inside: impl Fn(End, GroupId) -> bool,
    groups: usize,
) -> Option<GroupId> {
    let mut at = match edge.from {
        End::Node(v) => group_of(v),
        End::Group(h) if edge.to == End::Group(h) => parent(h),
        End::Group(h) => Some(h),
    };
    for _ in 0..=groups {
        let g = at?;
        if inside(edge.to, g) || (edge.to == End::Group(g) && edge.from != edge.to) {
            return Some(g);
        }
        at = parent(g);
    }
    None
}

/// R8: the route and labels of an edge inside a group stay inside it
fn check_inside(graph: &Graph, layout: &Layout, found: &mut Vec<Violation>) {
    for (e, (edge, route)) in graph.edges.iter().zip(&layout.edges).enumerate() {
        let (Some(route), Some(g)) = (route, holder(graph, edge)) else {
            continue;
        };
        let Some(b) = layout.groups.get(g.0) else {
            continue;
        };
        let inner = interior(&b.rect);
        let cells = route.cells.iter().all(|(x, y)| inner.contains_point(x, y));
        let labels = route.labels.places().into_iter().flatten().all(|r| {
            r.x >= inner.x
                && r.y >= inner.y
                && r.right() <= inner.right()
                && r.bottom() <= inner.bottom()
        });
        if !cells || !labels {
            add(
                found,
                Rule::LeavesGroup,
                Item::Edge(EdgeId(e)),
                Some(Item::Group(g)),
            );
        }
    }
}

fn add(found: &mut Vec<Violation>, rule: Rule, item: Item, other: Option<Item>) {
    found.push(Violation { rule, item, other });
}

/// True if two rectangles share a cell. A rectangle of size 0 has no cell.
fn overlaps(a: &Rect, b: &Rect) -> bool {
    let cells = |r: &Rect| r.w > 0 && r.h > 0;
    cells(a)
        && cells(b)
        && a.x < b.right()
        && b.x < a.right()
        && a.y < b.bottom()
        && b.y < a.bottom()
}

/// The cells inside the border of `r`
fn interior(r: &Rect) -> Rect {
    Rect::new(
        r.x + 1,
        r.y + 1,
        r.w.saturating_sub(2),
        r.h.saturating_sub(2),
    )
}

/// The rows of a title of more rows below the top border, across the
/// group inside its border: a state composite has its title row and its
/// divider row there. No box or label goes into them, and a route crosses
/// them only straight down or up, as it crosses a border.
pub(crate) fn title_band(b: &GroupBox) -> Option<Rect> {
    let inside = interior(&b.rect);
    (b.title.h > 1 && inside.w > 0).then(|| Rect::new(inside.x, inside.y, inside.w, b.title.h - 1))
}

/// The cells of each divider column of a group, inside its border
fn dividers(b: &GroupBox) -> impl Iterator<Item = Rect> + '_ {
    // From below the title rows to the bottom border
    let inside = interior(&b.rect);
    let top = b.rect.y + b.title.h.max(1);
    let h = inside.bottom().saturating_sub(top);
    b.dividers.iter().map(move |&x| Rect::new(x, top, 1, h))
}

fn has_size(r: &Rect, size: Size) -> bool {
    r.w == size.w && r.h == size.h
}

/// Call `hit` for each two parts that overlap and have different keys.
///
/// A sweep from left to right compares each rectangle only with the
/// rectangles that start before its right side.
fn sweep<K: Copy + PartialEq>(parts: &mut [(Rect, K)], mut hit: impl FnMut(K, K)) {
    parts.sort_by_key(|(r, _)| (r.x, r.y));
    for (i, (a, key_a)) in parts.iter().enumerate() {
        for (b, key_b) in &parts[i + 1..] {
            if b.x >= a.right() {
                break;
            }
            if key_a != key_b && overlaps(a, b) {
                hit(*key_a, *key_b);
            }
        }
    }
}

/// R3: sizes, containment, and no overlap between the parts of one group.
fn check_boxes(graph: &Graph, layout: &Layout, found: &mut Vec<Violation>) {
    let whole = Rect::new(0, 0, layout.size.w, layout.size.h);
    // The direct parts of each group; the last list is the top level.
    let top = graph.groups.len();
    let mut parts: Vec<Vec<(Rect, Item)>> = vec![Vec::new(); top + 1];

    for (i, (node, r)) in graph.nodes.iter().zip(&layout.nodes).enumerate() {
        let item = Item::Node(NodeId(i));
        if !has_size(r, node.size) || !whole.contains(r) {
            add(found, Rule::Boxes, item, None);
        }
        parts[graph.group_of(NodeId(i)).map_or(top, |g| g.0)].push((*r, item));
    }
    for (i, (group, b)) in graph.groups.iter().zip(&layout.groups).enumerate() {
        let item = Item::Group(GroupId(i));
        if !has_size(&b.title, group.title)
            || !b.rect.contains(&b.title)
            || !whole.contains(&b.rect)
        {
            add(found, Rule::Boxes, item, None);
        }
        parts[group.parent.map_or(top, |g| g.0)].push((b.rect, item));
        // The title and the dividers have the key of the group itself, so
        // the sweep does not compare them with each other.
        parts[i].push((b.title, item));
        parts[i].extend(title_band(b).map(|t| (t, item)));
        parts[i].extend(dividers(b).map(|d| (d, item)));
    }

    for (container, list) in parts.iter_mut().enumerate() {
        if let Some(b) = layout.groups.get(container) {
            let me = Item::Group(GroupId(container));
            let inside = interior(&b.rect);
            for (r, item) in list.iter() {
                if *item != me && !inside.contains(r) {
                    add(found, Rule::Boxes, *item, Some(me));
                }
            }
        }
        sweep(list, |a, b| add(found, Rule::Boxes, a, Some(b)));
    }
}

/// The rectangle and the ports of one end of an edge
fn end_box(graph: &Graph, layout: &Layout, end: End) -> (Rect, Sides<Span>) {
    match end {
        End::Node(id) => (layout.nodes[id.0], graph.nodes[id.0].ports),
        End::Group(id) => {
            let rect = layout.groups[id.0].rect;
            (rect, Sides::inside_corners(Size::new(rect.w, rect.h)))
        }
    }
}

/// The side of `r` that `cell` is next to, from outside, if the cell is
/// next to a port of that side
fn port_side(r: &Rect, ports: &Sides<Span>, (x, y): (usize, usize)) -> Option<Side> {
    let across = (r.x..r.right()).contains(&x);
    let down = (r.y..r.bottom()).contains(&y);
    let (side, offset) = if across && y + 1 == r.y {
        (Side::Top, x - r.x)
    } else if across && y == r.bottom() {
        (Side::Bottom, x - r.x)
    } else if down && x + 1 == r.x {
        (Side::Left, y - r.y)
    } else if down && x == r.right() {
        (Side::Right, y - r.y)
    } else {
        return None;
    };
    ports.get(side).contains(offset).then_some(side)
}

/// The next cell away from `side`
fn outward((x, y): (usize, usize), side: Side) -> Option<(usize, usize)> {
    match side {
        Side::Top => y.checked_sub(1).map(|y| (x, y)),
        Side::Bottom => Some((x, y + 1)),
        Side::Left => x.checked_sub(1).map(|x| (x, y)),
        Side::Right => Some((x + 1, y)),
    }
}

/// The side of group rectangle `r` that `cell` is next to, from inside
fn inner_side(r: &Rect, (x, y): (usize, usize)) -> Option<Side> {
    let i = interior(r);
    if !i.contains_point(x, y) {
        None
    } else if y == i.y {
        Some(Side::Top)
    } else if y + 1 == i.bottom() {
        Some(Side::Bottom)
    } else if x == i.x {
        Some(Side::Left)
    } else if x + 1 == i.right() {
        Some(Side::Right)
    } else {
        None
    }
}

/// True if the end cell `cells[0]` is next to a port of `end`, and the route
/// leaves that side straight.
///
/// An edge between a group and a node or group inside it ends inside the
/// border: the route goes from the inner end to the inner side of the
/// border.
fn end_is_good(
    graph: &Graph,
    layout: &Layout,
    end: End,
    other: End,
    cells: &[(usize, usize)],
    toward: Side,
) -> bool {
    // The second cell is one step away from the side, and `toward` names
    // the side of the end cell where the box is: a mark there points into
    // the box.
    let straight = |away: Side| cells.len() == 1 || outward(cells[0], away) == Some(cells[1]);
    match end {
        End::Group(g) if graph.inside(other, g) => inner_side(&layout.groups[g.0].rect, cells[0])
            .is_some_and(|side| straight(side.opposite()) && toward == side),
        _ => {
            let (rect, ports) = end_box(graph, layout, end);
            port_side(&rect, &ports, cells[0])
                .is_some_and(|side| straight(side) && toward == side.opposite())
        }
    }
}

fn adjacent(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1
}

/// R4. Returns each route cell for the other rules.
fn check_paths(graph: &Graph, layout: &Layout, found: &mut Vec<Violation>) -> Visits {
    let mut visits = Vec::new();
    for (i, (edge, route)) in graph.edges.iter().zip(&layout.edges).enumerate() {
        let item = Item::Edge(EdgeId(i));
        let (cells, toward) = match (edge.visible, route) {
            (true, Some(Route { cells, toward, .. })) if !cells.is_empty() => {
                (cells.to_vec(), *toward)
            }
            (false, None) => continue,
            _ => {
                add(found, Rule::Path, item, None);
                continue;
            }
        };

        let cells = &cells;
        let reversed: Vec<_> = cells.iter().rev().copied().collect();
        let mut sorted = cells.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != cells.len()
            || !cells.windows(2).all(|w| adjacent(w[0], w[1]))
            || cells
                .iter()
                .any(|&(x, y)| x >= layout.size.w || y >= layout.size.h)
            || !end_is_good(graph, layout, edge.from, edge.to, cells, toward.0)
            || !end_is_good(graph, layout, edge.to, edge.from, &reversed, toward.1)
            // One cell cannot hold two marks.
            || (cells.len() == 1 && edge.marks.start.is_some() && edge.marks.end.is_some())
        {
            add(found, Rule::Path, item, None);
        }

        let len = cells.len();
        for (k, &(x, y)) in cells.iter().enumerate() {
            // As `mark_at`
            let mark = match (k == 0, k + 1 == len) {
                (true, _) if edge.marks.start.is_some() => 1,
                (_, true) if edge.marks.end.is_some() => 2,
                _ => 0,
            };
            visits.push(Visit {
                x: x as u32,
                y: y as u32,
                edge: i as u32,
                straight: straight_at(cells, k),
                mark,
            });
        }
    }
    Visits::new(visits)
}

/// R1 and R5
fn check_cells(layout: &Layout, visits: &Visits, found: &mut Vec<Violation>) {
    for (n, r) in layout.nodes.iter().enumerate() {
        for v in visits.inside(*r) {
            let node = Item::Node(NodeId(n));
            add(
                found,
                Rule::RouteInNode,
                Item::Edge(EdgeId(v.edge())),
                Some(node),
            );
        }
    }

    for (g, b) in layout.groups.iter().enumerate() {
        let r = b.rect;
        let mut breach = |v: &Visit| {
            let item = Item::Edge(EdgeId(v.edge()));
            add(found, Rule::GroupFrame, item, Some(Item::Group(GroupId(g))));
        };
        visits.inside(b.title).for_each(&mut breach);
        // A route crosses the title rows straight down or up, as a border.
        if let Some(band) = title_band(b) {
            for y in band.y..band.bottom() {
                for v in visits.row(y, band.x..band.right()) {
                    if v.straight != Some(Axis::Down) {
                        breach(v);
                    }
                }
            }
        }
        if r.w == 0 || r.h == 0 {
            continue;
        }
        let inner_rows = r.y + 1..r.bottom() - 1;
        let inner_columns = r.x + 1..r.right() - 1;
        // The corners are in the rows, so a route there is never straight
        // across the border.
        for y in [r.y, r.bottom() - 1] {
            for v in visits.row(y, r.x..r.right()) {
                if v.straight != Some(Axis::Down) || !inner_columns.contains(&v.x()) {
                    breach(v);
                }
            }
        }
        let columns = [r.x, r.right() - 1]
            .into_iter()
            .chain(b.dividers.iter().copied());
        for x in columns {
            for v in visits.column(x, inner_rows.clone()) {
                if v.straight != Some(Axis::Across) {
                    breach(v);
                }
            }
        }
    }
}

/// True if two edges can share a trunk under the shared-cells rule
fn may_share(a: &Edge, b: &Edge) -> bool {
    a.shares() && b.shares() && a.style == b.style && (a.from == b.from || a.to == b.to)
}

/// The cells of a route
type Cells = Vec<(usize, usize)>;

/// R6
fn check_shared(graph: &Graph, layout: &Layout, visits: &Visits, found: &mut Vec<Violation>) {
    // Parallel edges: the same ends, the same cells. Only the edges with
    // the same ends need their cells.
    let mut ends: Vec<(End, End, usize)> = graph
        .edges
        .iter()
        .zip(&layout.edges)
        .enumerate()
        .filter(|(_, (_, r))| r.is_some())
        .map(|(i, (e, _))| (e.from, e.to, i))
        .collect();
    ends.sort_unstable();
    for same_ends in ends.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        if same_ends.len() < 2 {
            continue;
        }
        let cells: Vec<Cells> = same_ends
            .iter()
            .map(|&(_, _, i)| {
                let mut cells = layout.edges[i]
                    .as_ref()
                    .map_or(Vec::new(), |r| r.cells.to_vec());
                cells.sort_unstable();
                cells
            })
            .collect();
        let within = |x: &Cells, y: &Cells| x.iter().all(|c| y.binary_search(c).is_ok());
        for k in 0..cells.len() {
            for j in k + 1..cells.len() {
                if within(&cells[k], &cells[j]) || within(&cells[j], &cells[k]) {
                    let a = Item::Edge(EdgeId(same_ends[k].2));
                    let b = Item::Edge(EdgeId(same_ends[j].2));
                    add(found, Rule::SharedCell, a, Some(b));
                }
            }
        }
    }

    // In one cell, two routes that cross straight are good. Each other
    // pair must share. Thus the visits that do not go straight across
    // must share with each other, and the visits that do not go straight
    // down too. Each group can share if all its edges share a look and a
    // mark, and all have the same start or all the same end: for three
    // edges or more, two pairs that share by different ends force a third
    // pair that does not. Only a group that cannot share needs the pairs,
    // for the report.
    let mut group: Vec<&Visit> = Vec::new();
    for same_cell in visits.by_row.chunk_by(|a, b| (a.x, a.y) == (b.x, b.y)) {
        if same_cell.len() < 2 {
            continue;
        }
        for skip in [Axis::Across, Axis::Down] {
            group.clear();
            group.extend(same_cell.iter().filter(|v| v.straight != Some(skip)));
            if group.len() < 2 || shares(graph, &group) {
                continue;
            }
            for (k, a) in group.iter().enumerate() {
                for b in &group[k + 1..] {
                    let (ea, eb) = (&graph.edges[a.edge()], &graph.edges[b.edge()]);
                    let shared = may_share(ea, eb) && a.mark(graph) == b.mark(graph);
                    if a.edge != b.edge && !shared {
                        let (a, b) = (Item::Edge(EdgeId(a.edge())), Item::Edge(EdgeId(b.edge())));
                        add(found, Rule::SharedCell, a, Some(b));
                    }
                }
            }
        }
    }
}

/// True if each pair of the visits in one cell may share it: the same
/// edge, or two edges that `may_share` with the same mark
fn shares(graph: &Graph, group: &[&Visit]) -> bool {
    let first = group[0];
    let edge = &graph.edges[first.edge()];
    if group.iter().all(|v| v.edge == first.edge) {
        return true;
    }
    let mark = first.mark(graph);
    let alike = group.iter().all(|v| {
        let e = &graph.edges[v.edge()];
        e.shares() && e.style == edge.style && v.mark(graph) == mark
    });
    alike
        && edge.shares()
        && (group
            .iter()
            .all(|v| graph.edges[v.edge()].from == edge.from)
            || group.iter().all(|v| graph.edges[v.edge()].to == edge.to))
}

/// True if each requested label has a rectangle of its size, and no other
/// label exists
fn labels_match(want: &EdgeLabels<Size>, got: &EdgeLabels<Rect>) -> bool {
    want.places()
        .into_iter()
        .zip(got.places())
        .all(|pair| match pair {
            (Some(size), Some(rect)) => has_size(rect, *size),
            (None, None) => true,
            _ => false,
        })
}

/// A part of the label sweep
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    /// A node or a group title
    Box(Item),
    /// The label with this position in the list, and its edge
    Label(usize, usize),
}

/// R2
fn check_labels(graph: &Graph, layout: &Layout, visits: &Visits, found: &mut Vec<Violation>) {
    let whole = Rect::new(0, 0, layout.size.w, layout.size.h);
    let mut labels = Vec::new();
    for (i, (edge, route)) in graph.edges.iter().zip(&layout.edges).enumerate() {
        let Some(route) = route else { continue };
        if !labels_match(&edge.labels, &route.labels) {
            add(found, Rule::Label, Item::Edge(EdgeId(i)), None);
        }
        // A start or end label stands near its end (see `NEAR_END`).
        let cells = &route.cells.to_vec();
        let near = NEAR_END + 1;
        let start = &cells[..cells.len().min(near)];
        let end = &cells[cells.len().saturating_sub(near)..];
        let far = |label: Option<Rect>, cells: &[(usize, usize)]| {
            label.is_some_and(|r| !cells.iter().any(|&c| touches(&r, c)))
        };
        if far(route.labels.start, start) || far(route.labels.end, end) {
            add(found, Rule::Label, Item::Edge(EdgeId(i)), None);
        }
        labels.extend(route.labels.places().into_iter().flatten().map(|r| (*r, i)));
    }

    for &(label, edge) in &labels {
        let item = Item::Edge(EdgeId(edge));
        if !whole.contains(&label) {
            add(found, Rule::Label, item, None);
        }
        for v in visits.inside(label).filter(|v| v.edge() != edge) {
            add(found, Rule::Label, item, Some(Item::Edge(EdgeId(v.edge()))));
        }
        // shortcut: each label against each group is O(labels x groups);
        // add an index if a diagram has many labels and many groups.
        for (g, b) in layout.groups.iter().enumerate() {
            let on_border = overlaps(&label, &b.rect) && !interior(&b.rect).contains(&label);
            if on_border || dividers(b).any(|d| overlaps(&label, &d)) {
                add(found, Rule::Label, item, Some(Item::Group(GroupId(g))));
            }
        }
    }

    let nodes = layout.nodes.iter().enumerate();
    let mut parts: Vec<(Rect, Part)> = nodes
        .map(|(n, r)| (*r, Part::Box(Item::Node(NodeId(n)))))
        .chain(layout.groups.iter().enumerate().flat_map(|(g, b)| {
            let part = Part::Box(Item::Group(GroupId(g)));
            [Some(b.title), title_band(b)]
                .into_iter()
                .flatten()
                .map(move |r| (r, part))
        }))
        .chain(
            labels
                .iter()
                .enumerate()
                .map(|(k, &(r, e))| (r, Part::Label(k, e))),
        )
        .collect();
    sweep(&mut parts, |a, b| match (a, b) {
        (Part::Label(_, e), Part::Box(other)) | (Part::Box(other), Part::Label(_, e)) => {
            add(found, Rule::Label, Item::Edge(EdgeId(e)), Some(other));
        }
        (Part::Label(..), Part::Label(..)) | (Part::Box(_), Part::Box(_)) => {}
    });
    // Two labels keep 1 free cell between them in a row: each label with
    // one more column on its right overlaps no other label.
    let mut spaced: Vec<(Rect, Part)> = labels
        .iter()
        .enumerate()
        .map(|(k, &(r, e))| (Rect::new(r.x, r.y, r.w + 1, r.h), Part::Label(k, e)))
        .collect();
    sweep(&mut spaced, |a, b| {
        if let (Part::Label(_, e), Part::Label(_, f)) = (a, b) {
            add(
                found,
                Rule::Label,
                Item::Edge(EdgeId(e)),
                Some(Item::Edge(EdgeId(f))),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::{
        Direction, Edge, EdgeLabels, Graph, Group, GroupBox, GroupFlow, MarkKind, Marks, Node,
        Spacing, StyleClass,
    };
    use super::*;

    fn node(w: usize, h: usize, group: Option<usize>) -> Node {
        let size = Size::new(w, h);
        Node {
            size,
            group: group.map(GroupId),
            ports: Sides::inside_corners(size),
            beside: None,
        }
    }

    fn edge(from: End, to: End, style: u8) -> Edge {
        Edge {
            from,
            to,
            labels: EdgeLabels::default(),
            style: StyleClass(style),
            marks: Marks {
                start: None,
                end: Some(MarkKind(0)),
            },
            visible: true,
            alone: false,
        }
    }

    fn n(i: usize) -> End {
        End::Node(NodeId(i))
    }

    fn route(cells: &[(usize, usize)]) -> Option<Route> {
        Some(Route {
            cells: crate::core::graph::Path::from_cells(cells),
            labels: EdgeLabels::default(),
            reversed: false,
            fallback: false,
            toward: (Side::Top, Side::Bottom),
        })
    }

    /// The cells from `a` to `b` on one row or one column, both included
    fn line(a: (usize, usize), b: (usize, usize)) -> Vec<(usize, usize)> {
        if a.1 == b.1 {
            let xs: Vec<_> = if a.0 <= b.0 {
                (a.0..=b.0).collect()
            } else {
                (b.0..=a.0).rev().collect()
            };
            xs.into_iter().map(|x| (x, a.1)).collect()
        } else {
            let ys: Vec<_> = if a.1 <= b.1 {
                (a.1..=b.1).collect()
            } else {
                (b.1..=a.1).rev().collect()
            };
            ys.into_iter().map(|y| (a.0, y)).collect()
        }
    }

    /// A path through the corner points, without a cell two times
    fn path(points: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut cells = vec![points[0]];
        for w in points.windows(2) {
            cells.extend(line(w[0], w[1]).into_iter().skip(1));
        }
        cells
    }

    /// The layout with the `toward` sides of its routes from the geometry:
    /// the tests of the other rules build routes without them.
    fn aimed(graph: &Graph, layout: &Layout) -> Layout {
        let mut out = layout.clone();
        for (edge, route) in graph.edges.iter().zip(&mut out.edges) {
            let Some(route) = route else { continue };
            let cells = route.cells.to_vec();
            let side = |end: End, other: End, cell: (usize, usize)| match end {
                End::Group(g) if graph.inside(other, g) => {
                    inner_side(&layout.groups[g.0].rect, cell)
                }
                _ => {
                    let (rect, ports) = end_box(graph, layout, end);
                    port_side(&rect, &ports, cell).map(Side::opposite)
                }
            };
            let (first, last) = (cells[0], cells[cells.len() - 1]);
            route.toward = (
                side(edge.from, edge.to, first).unwrap_or(route.toward.0),
                side(edge.to, edge.from, last).unwrap_or(route.toward.1),
            );
        }
        out
    }

    fn rules(graph: &Graph, layout: &Layout) -> Vec<Rule> {
        let mut rules: Vec<_> = check(graph, &aimed(graph, layout))
            .iter()
            .map(|v| v.rule)
            .collect();
        rules.sort();
        rules.dedup();
        rules
    }

    const SPACING: Spacing = Spacing {
        node_gap: 3,
        rank_gap: 3,
        padding: 1,
    };

    /// Four nodes of 5 x 3 in two columns: A (0) above B (1), C (2) above
    /// D (3). Edge 0 is A to B. Edge 1 is C to D.
    ///
    /// ```text
    ///  0   5  8   13
    ///  A────┐ C────┐   rows 0 to 2
    ///    │      │      rows 3 to 5: the routes in columns 2 and 10
    ///  B────┐ D────┐   rows 6 to 8
    /// ```
    fn columns() -> (Graph, Layout) {
        let graph = Graph {
            direction: Direction::TopDown,
            nodes: (0..4).map(|_| node(5, 3, None)).collect(),
            groups: Vec::new(),
            edges: vec![edge(n(0), n(1), 0), edge(n(2), n(3), 0)],
            spacing: SPACING,
        };
        let layout = Layout {
            size: Size::new(13, 9),
            nodes: vec![
                Rect::new(0, 0, 5, 3),
                Rect::new(0, 6, 5, 3),
                Rect::new(8, 0, 5, 3),
                Rect::new(8, 6, 5, 3),
            ],
            groups: Vec::new(),
            edges: vec![route(&line((2, 3), (2, 5))), route(&line((10, 3), (10, 5)))],
            violations: Vec::new(),
            fallbacks: Vec::new(),
        };
        (graph, layout)
    }

    /// Group 0 (columns 0 to 8, rows 0 to 13, title "abc" on the top
    /// border) holds A (0) above B (1). C (2) is outside, on the right.
    /// Edge 0 is A to B. Edge 1 goes from C to the border of group 0.
    fn group() -> (Graph, Layout) {
        let graph = Graph {
            direction: Direction::TopDown,
            nodes: vec![node(5, 3, Some(0)), node(5, 3, Some(0)), node(5, 3, None)],
            groups: vec![Group {
                parent: None,
                title: Size::new(3, 1),
                flow: GroupFlow::Shared,
            }],
            edges: vec![edge(n(0), n(1), 0), edge(n(2), End::Group(GroupId(0)), 0)],
            spacing: SPACING,
        };
        let layout = Layout {
            size: Size::new(17, 14),
            nodes: vec![
                Rect::new(2, 2, 5, 3),
                Rect::new(2, 9, 5, 3),
                Rect::new(12, 2, 5, 3),
            ],
            groups: vec![GroupBox {
                rect: Rect::new(0, 0, 9, 14),
                title: Rect::new(2, 0, 3, 1),
                dividers: Vec::new(),
            }],
            edges: vec![route(&line((4, 5), (4, 8))), route(&line((11, 3), (9, 3)))],
            violations: Vec::new(),
            fallbacks: Vec::new(),
        };
        (graph, layout)
    }

    #[test]
    fn a_route_or_label_that_leaves_its_group_is_found() {
        // Edge 0 (A to B, both in group 0) goes out over the right border
        // (column 8) and back.
        let (graph, mut layout) = group();
        layout.edges[0] = route(&path(&[(4, 5), (4, 6), (10, 6), (10, 7), (4, 7), (4, 8)]));
        assert!(rules(&graph, &layout).contains(&Rule::LeavesGroup));
        // A label of edge 0 outside the group
        let (mut graph, mut layout) = group();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(10, 7, 3, 1),
        );
        assert!(rules(&graph, &layout).contains(&Rule::LeavesGroup));
        // Edge 1 ends at the border from outside: no member edge
        let (graph, layout) = group();
        assert!(!rules(&graph, &layout).contains(&Rule::LeavesGroup));
    }

    fn middle_label(graph: &mut Graph, layout: &mut Layout, edge: usize, want: Size, got: Rect) {
        graph.edges[edge].labels.middle = Some(want);
        layout.edges[edge].as_mut().unwrap().labels.middle = Some(got);
    }

    // Good layouts

    #[test]
    fn an_empty_graph_is_good() {
        let graph = Graph {
            direction: Direction::LeftRight,
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: Vec::new(),
            spacing: SPACING,
        };
        let layout = Layout {
            size: Size::default(),
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: Vec::new(),
            violations: Vec::new(),
            fallbacks: Vec::new(),
        };
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn two_columns_are_good() {
        let (graph, layout) = columns();
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn a_group_and_an_edge_to_its_border_are_good() {
        let (graph, layout) = group();
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn a_label_beside_its_route_and_one_on_its_route_are_good() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(3, 4, 3, 1),
        );
        middle_label(
            &mut graph,
            &mut layout,
            1,
            Size::new(3, 1),
            Rect::new(9, 4, 3, 1),
        );
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn a_label_inside_a_group_is_good() {
        let (mut graph, mut layout) = group();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(2, 1),
            Rect::new(5, 6, 2, 1),
        );
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn routes_with_one_style_share_a_start_or_an_end() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is A to D: it shares its start with edge 0 and its end with
        // edge 1.
        graph.edges.push(edge(n(0), n(3), 0));
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (10, 4), (10, 5)])));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn r6_two_kinds_of_marks_in_one_cell() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is C to D, as edge 1, on the same cells, with another kind
        // of mark: the drawing could show only one mark.
        graph.edges[1].marks.end = Some(MarkKind(0));
        graph.edges.push(Edge {
            marks: Marks {
                start: None,
                end: Some(MarkKind(1)),
            },
            ..edge(n(0), n(3), 0)
        });
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (10, 4), (10, 5)])));
        assert_eq!(rules(&graph, &layout), [Rule::SharedCell]);
    }

    #[test]
    fn routes_of_two_styles_can_cross() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is A to D, dotted. It crosses edge 1 at (10, 4).
        graph.edges.push(edge(n(0), n(3), 1));
        layout
            .edges
            .push(route(&path(&[(5, 1), (6, 1), (6, 4), (11, 4), (11, 5)])));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn an_invisible_edge_has_no_route() {
        let (mut graph, mut layout) = columns();
        graph.edges[1].visible = false;
        layout.edges[1] = None;
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    // R1

    #[test]
    fn r1_a_route_through_a_node() {
        let (mut graph, mut layout) = columns();
        graph.nodes.push(node(3, 3, None));
        layout.nodes.push(Rect::new(1, 3, 3, 3));
        // Three route cells are inside node 4: the result holds one
        // violation.
        assert_eq!(
            check(&graph, &aimed(&graph, &layout)),
            [Violation {
                rule: Rule::RouteInNode,
                item: Item::Edge(EdgeId(0)),
                other: Some(Item::Node(NodeId(4))),
            }]
        );
    }

    // R2

    #[test]
    fn r2_a_label_of_the_wrong_size() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(3, 4, 2, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    /// Review of B15: two labels in one row keep 1 free cell between
    /// them, so that their texts stand apart.
    #[test]
    fn r2_two_labels_side_by_side_without_a_free_cell() {
        for (x, broken) in [(6, true), (7, false)] {
            let (mut graph, mut layout) = columns();
            let s = Size::new(3, 1);
            middle_label(&mut graph, &mut layout, 0, s, Rect::new(3, 4, 3, 1));
            middle_label(&mut graph, &mut layout, 1, s, Rect::new(x, 4, 3, 1));
            let found = rules(&graph, &layout);
            assert_eq!(found.contains(&Rule::Label), broken, "{x}: {found:?}");
        }
    }

    #[test]
    fn r2_a_missing_label() {
        let (mut graph, layout) = columns();
        graph.edges[0].labels.end = Some(Size::new(1, 1));
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_a_node() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(1, 1, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_another_route() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(9, 4, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_two_labels_on_each_other() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(3, 4, 3, 1),
        );
        middle_label(
            &mut graph,
            &mut layout,
            1,
            Size::new(3, 1),
            Rect::new(5, 4, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_a_group_border() {
        let (mut graph, mut layout) = group();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(2, 1),
            Rect::new(7, 6, 2, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label, Rule::LeavesGroup]);
    }

    // R3

    #[test]
    fn r3_a_node_of_the_wrong_size() {
        let (graph, mut layout) = columns();
        layout.nodes[0].w = 6;
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_two_nodes_on_each_other() {
        let (mut graph, mut layout) = columns();
        graph.nodes.push(node(3, 2, None));
        layout.nodes.push(Rect::new(1, 0, 3, 2));
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_a_member_outside_its_group() {
        let (mut graph, mut layout) = group();
        graph.nodes[2].group = Some(GroupId(0));
        // Edge 1 would then go from a member to its group: remove its route.
        graph.edges[1].visible = false;
        layout.edges[1] = None;
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_a_group_on_a_node_that_is_not_a_member() {
        let (mut graph, mut layout) = group();
        graph.nodes.push(node(3, 3, None));
        layout.nodes.push(Rect::new(8, 10, 3, 3));
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_a_node_outside_the_layout() {
        let (graph, mut layout) = columns();
        layout.size.h = 8;
        // The routes stay inside the smaller layout.
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    // R4

    #[test]
    fn r4_a_gap_in_a_route() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&[(2, 3), (2, 5)]);
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_route_that_ends_next_to_a_corner() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&line((0, 3), (0, 5)));
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_route_that_leaves_its_side_at_an_angle() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&path(&[(2, 3), (3, 3), (3, 5)]));
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_visible_edge_without_a_route() {
        let (graph, mut layout) = columns();
        layout.edges[0] = None;
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_an_invisible_edge_with_a_route() {
        let (mut graph, layout) = columns();
        graph.edges[0].visible = false;
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_route_with_a_cell_two_times() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&[(2, 3), (2, 4), (3, 4), (2, 4), (2, 5)]);
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    // R5

    #[test]
    fn r5_a_route_through_a_title() {
        let (mut graph, mut layout) = group();
        // Edge 2 goes from C over the top border of group 0, through the
        // title, and down to A.
        graph.edges.push(edge(n(2), n(0), 1));
        layout
            .edges
            .push(route(&path(&[(14, 1), (14, 0), (4, 0), (4, 1)])));
        assert_eq!(rules(&graph, &layout), [Rule::GroupFrame]);
    }

    /// Review of B15, item I2: a title of more rows (a state composite: the
    /// title row and the divider row below the border) blocks those rows
    /// across the group. Edge 2 goes from C into the group in row 2, to A.
    #[test]
    fn r5_a_route_through_a_title_row() {
        for (rows, broken) in [(1, false), (3, true)] {
            let (mut graph, mut layout) = group();
            graph.groups[0].title = Size::new(3, rows);
            layout.groups[0].title = Rect::new(2, 0, 3, rows);
            layout.nodes[0] = Rect::new(2, 4, 5, 3);
            layout.edges[0] = route(&line((4, 7), (4, 8)));
            graph.edges.push(edge(n(2), n(0), 1));
            layout.edges.push(route(&path(&[(11, 2), (7, 2), (7, 5)])));
            let found = rules(&graph, &layout);
            assert_eq!(
                found.contains(&Rule::GroupFrame),
                broken,
                "{rows}: {found:?}"
            );
        }
    }

    // R6

    #[test]
    fn r6_routes_of_two_styles_on_one_trunk() {
        let (mut graph, mut layout) = columns();
        graph.edges.push(edge(n(0), n(3), 1));
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (10, 4), (10, 5)])));
        assert_eq!(rules(&graph, &layout), [Rule::SharedCell]);
    }

    #[test]
    fn r6_routes_without_a_common_end_on_one_trunk() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is B to A, with the style of edge 0, on the cells of edge 0.
        graph.edges.push(edge(n(1), n(0), 0));
        layout.edges.push(route(&line((2, 5), (2, 3))));
        assert_eq!(rules(&graph, &layout), [Rule::SharedCell]);
    }

    /// Group 0 has the `Row` flow: group 1 and group 2 stand side by side,
    /// with the divider column 7 between them. Node 0 is in group 1, node 1
    /// is in group 2. Edge 0 goes from node 0 straight across to node 1.
    fn row() -> (Graph, Layout) {
        let group = |parent: Option<usize>, flow| Group {
            parent: parent.map(GroupId),
            title: Size::default(),
            flow,
        };
        let graph = Graph {
            direction: Direction::LeftRight,
            nodes: vec![node(3, 3, Some(1)), node(3, 5, Some(2))],
            groups: vec![
                group(None, GroupFlow::Row),
                group(Some(0), GroupFlow::Shared),
                group(Some(0), GroupFlow::Shared),
            ],
            edges: vec![edge(n(0), n(1), 0)],
            spacing: SPACING,
        };
        let group_box = |rect: Rect, dividers: Vec<usize>| GroupBox {
            rect,
            title: Rect::new(rect.x, rect.y, 0, 0),
            dividers,
        };
        let layout = Layout {
            size: Size::new(15, 9),
            nodes: vec![Rect::new(2, 2, 3, 3), Rect::new(10, 2, 3, 5)],
            groups: vec![
                group_box(Rect::new(0, 0, 15, 9), vec![7]),
                group_box(Rect::new(1, 1, 6, 7), Vec::new()),
                group_box(Rect::new(8, 1, 6, 7), Vec::new()),
            ],
            edges: vec![route(&line((5, 3), (9, 3)))],
            violations: Vec::new(),
            fallbacks: Vec::new(),
        };
        (graph, layout)
    }

    #[test]
    fn a_route_can_cross_borders_and_a_divider_straight() {
        let (graph, layout) = row();
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn a_route_can_cross_a_region_that_it_does_not_enter() {
        // The edge goes from region 1 over region 2 to node 2 in region 3.
        let (mut graph, mut layout) = row();
        graph.groups.push(Group {
            parent: Some(GroupId(0)),
            title: Size::default(),
            flow: GroupFlow::Shared,
        });
        graph.nodes.push(node(3, 3, Some(3)));
        graph.nodes[1] = node(3, 3, Some(2));
        graph.edges[0].to = n(2);
        layout.size = Size::new(23, 9);
        layout.groups[0].rect = Rect::new(0, 0, 23, 9);
        layout.groups[0].dividers = vec![7, 15];
        layout.groups.push(GroupBox {
            rect: Rect::new(16, 1, 6, 7),
            title: Rect::new(16, 1, 0, 0),
            dividers: Vec::new(),
        });
        layout.nodes[1] = Rect::new(10, 4, 3, 3);
        layout.nodes.push(Rect::new(18, 2, 3, 3));
        layout.edges[0] = route(&line((5, 3), (17, 3)));
        let layout = aimed(&graph, &layout);
        assert_eq!(check(&graph, &layout), Vec::new());
        // A region has no drawn frame.
        assert_eq!(foreign_frames(&graph, &layout), Vec::new());
    }

    #[test]
    fn a_route_can_cross_a_group_border_straight() {
        let (mut graph, mut layout) = group();
        graph.edges.push(edge(n(2), n(1), 0));
        layout
            .edges
            .push(route(&path(&[(14, 5), (14, 10), (7, 10)])));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn a_large_and_almost_empty_layout_needs_no_grid() {
        let graph = Graph {
            direction: Direction::TopDown,
            nodes: vec![node(5, 3, None), node(5, 3, None)],
            groups: Vec::new(),
            edges: Vec::new(),
            spacing: SPACING,
        };
        let far = 1_000_000;
        let layout = Layout {
            size: Size::new(far, far),
            nodes: vec![Rect::new(0, 0, 5, 3), Rect::new(far - 5, far - 3, 5, 3)],
            groups: Vec::new(),
            edges: Vec::new(),
            violations: Vec::new(),
            fallbacks: Vec::new(),
        };
        assert_eq!(check(&graph, &aimed(&graph, &layout)), Vec::new());
    }

    #[test]
    fn r2_a_label_outside_the_layout() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(12, 4, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_a_divider() {
        let (mut graph, mut layout) = row();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(1, 1),
            Rect::new(7, 6, 1, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r3_a_node_on_a_divider() {
        let (mut graph, mut layout) = row();
        graph.nodes.push(node(1, 1, Some(0)));
        layout.nodes.push(Rect::new(7, 6, 1, 1));
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r5_a_route_along_a_group_border() {
        let (mut graph, mut layout) = group();
        graph.edges.push(edge(n(2), n(1), 0));
        layout
            .edges
            .push(route(&path(&[(14, 5), (14, 6), (8, 6), (8, 10), (7, 10)])));
        assert_eq!(rules(&graph, &layout), [Rule::GroupFrame]);
    }

    #[test]
    fn r5_a_route_along_a_divider() {
        let (graph, mut layout) = row();
        layout.edges[0] = route(&path(&[(5, 3), (7, 3), (7, 4), (9, 4)]));
        assert_eq!(rules(&graph, &layout), [Rule::GroupFrame]);
    }

    #[test]
    fn r6_a_mark_on_a_shared_start() {
        let (mut graph, mut layout) = columns();
        // Edge 0 is A <--> B. Edge 2 is A --> D. The start arrow of edge 0
        // would be lost on the shared start cell.
        graph.edges[0].marks.start = Some(MarkKind(0));
        graph.edges.push(edge(n(0), n(3), 0));
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (10, 4), (10, 5)])));
        assert_eq!(
            check(&graph, &aimed(&graph, &layout)),
            [Violation {
                rule: Rule::SharedCell,
                item: Item::Edge(EdgeId(0)),
                other: Some(Item::Edge(EdgeId(2))),
            }]
        );
    }

    #[test]
    fn r6_parallel_edges_on_the_same_cells() {
        let (mut graph, mut layout) = columns();
        graph.edges.push(graph.edges[0].clone());
        layout.edges.push(layout.edges[0].clone());
        assert_eq!(
            check(&graph, &aimed(&graph, &layout)),
            [Violation {
                rule: Rule::SharedCell,
                item: Item::Edge(EdgeId(0)),
                other: Some(Item::Edge(EdgeId(2))),
            }]
        );
    }

    #[test]
    fn r4_a_route_of_one_cell_with_two_marks() {
        let (mut graph, mut layout) = columns();
        layout.nodes[1] = Rect::new(0, 4, 5, 3);
        layout.edges[0] = route(&[(2, 3)]);
        assert_eq!(check(&graph, &aimed(&graph, &layout)), []);
        graph.edges[0].marks.start = Some(MarkKind(0));
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn an_edge_from_a_member_to_its_group_ends_inside_the_border() {
        let (mut graph, mut layout) = group();
        graph.edges.push(edge(n(0), End::Group(GroupId(0)), 0));
        layout.edges.push(route(&[(1, 3)]));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), []);
    }

    #[test]
    fn r4_an_edge_from_a_member_to_its_group_that_stops_short() {
        let (mut graph, mut layout) = group();
        graph.edges.push(edge(n(0), End::Group(GroupId(0)), 0));
        layout.edges.push(route(&[(3, 5), (3, 6)]));
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn a_note_is_in_the_group_of_its_target() {
        let (mut graph, mut layout) = group();
        // The note says no group, but its target A is in group 0.
        let note = Node {
            beside: Some((n(0), Side::Bottom)),
            ..node(2, 1, None)
        };
        graph.nodes.push(note);
        layout.nodes.push(Rect::new(5, 6, 2, 1));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), []);
    }

    #[test]
    fn r6_a_parallel_edge_inside_the_cells_of_another() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is a second A -> B: its cells are a part of a longer route
        // of edge 0, so the reader cannot see it.
        graph.edges.push(graph.edges[0].clone());
        layout.edges.push(layout.edges[0].clone());
        layout.edges[0] = route(&path(&[(2, 3), (2, 4), (3, 4), (3, 5)]));
        let route = layout.edges[0].as_mut().unwrap();
        let mut cells = route.cells.to_vec();
        cells.push((2, 5));
        route.cells = crate::core::graph::Path::from_cells(&cells);
        assert!(rules(&graph, &layout).contains(&Rule::SharedCell));
    }

    #[test]
    fn parallel_edges_that_split_before_the_end_are_good() {
        let (mut graph, mut layout) = columns();
        graph.edges.push(graph.edges[0].clone());
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (3, 4), (3, 5)])));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), []);
    }

    #[test]
    fn a_rectangle_of_size_0_overlaps_nothing() {
        let line = Rect::new(11, 15, 0, 2);
        assert!(!overlaps(&Rect::new(10, 16, 4, 1), &line));
        assert!(overlaps(&Rect::new(10, 16, 4, 1), &Rect::new(11, 15, 1, 2)));
    }

    #[test]
    fn r2_an_end_label_far_from_its_end() {
        let (mut graph, mut layout) = columns();
        // A route of 10 cells from A to B; the end label stands beside the
        // first cell, 9 cells from the end.
        layout.nodes[1] = Rect::new(0, 13, 5, 3);
        layout.size.h = 16;
        layout.edges[0] = route(&line((2, 3), (2, 12)));
        graph.edges[0].labels.end = Some(Size::new(1, 1));
        layout.edges[0].as_mut().unwrap().labels.end = Some(Rect::new(3, 4, 1, 1));
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
        layout.edges[0].as_mut().unwrap().labels.end = Some(Rect::new(3, 10, 1, 1));
        assert_eq!(check(&graph, &aimed(&graph, &layout)), []);
    }

    /// A mark points into the box that its end cell touches: a route
    /// with the sides of its ends swapped breaks R4.
    #[test]
    fn r4_a_mark_that_points_away_from_its_box() {
        let (graph, layout) = columns();
        let mut layout = aimed(&graph, &layout);
        let route = layout.edges[0].as_mut().unwrap();
        route.toward = (route.toward.1, route.toward.0);
        assert!(check(&graph, &layout).iter().any(|v| v.rule == Rule::Path));
    }

    /// A route between two nodes outside a group goes around it, not
    /// across its frame.
    #[test]
    fn r5_a_route_across_a_group_of_neither_end() {
        let (mut graph, layout) = columns();
        let mut layout = aimed(&graph, &layout);
        // A group around the middle of the route of edge 0, with no member
        let cells = layout.edges[0].as_ref().unwrap().cells.to_vec();
        // A flat group across the middle cell of the route (2, 4)
        let (x, y) = cells[1];
        graph.groups.push(Group {
            parent: None,
            title: Size::default(),
            flow: GroupFlow::Shared,
        });
        layout.groups.push(GroupBox {
            rect: Rect::new(x - 1, y, 3, 1),
            title: Rect::new(x - 1, y, 0, 0),
            dividers: Vec::new(),
        });
        assert_eq!(check(&graph, &layout), []);
        assert!(!foreign_frames(&graph, &layout).is_empty());
    }
}
