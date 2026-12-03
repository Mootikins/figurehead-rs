//! The route stage: a path of cells for each visible edge.
//!
//! [`route`] reads [`Boxes`]: the boxes, their ports, the group tree and
//! the lanes. `Boxes::new` makes them from a graph and its placement; a
//! plugin with its own placement (C4) can make them itself. `layout` in
//! `mod.rs` joins the stages.
//!
//! The work of one edge:
//!
//! 1. The placement gives a lane to each edge that crosses ranks. The route
//!    goes straight through each lane cell. Before the first edge, the
//!    stage records all lane cells, so that no other route takes them.
//! 2. Between two lane cells, and between an end and a lane cell, the
//!    stage searches a small window around the two terminals with the
//!    router (`router.rs`). If the window has no route, the stage tries a
//!    larger window, up to 48 cells around the terminals. An edge without a lane (an
//!    edge between adjacent ranks, a self loop, an edge to a group or a
//!    note) is one search from its start ports to its end ports.
//! 3. If no search finds a route, the edge gets a direct route and a
//!    `Violation`. Item B5 of the plan adds the retry that grows the gaps.
//!
//! The rules of a cell, the same rules that `check` tests:
//!
//! - A route never enters a node or a title (R1, R5). It crosses a group
//!   border or a divider only straight, and never at a corner (R5).
//! - A route can share a cell with another route if they have the same
//!   style and the same start or the same end, but not both (two parallel
//!   edges stay apart). A mark cell is shared only with a mark of the same
//!   end. Otherwise a route crosses another route straight, or does not
//!   enter the cell (R6).
//! - An end cell is next to a port of its box, and the route leaves it
//!   straight (R4). An edge between a group and a member ends inside the
//!   border.
//!
//! Each route lists the lane cells that it shares with other routes, so
//! many edges to one end give n² cells in the output. A route stays one
//! whole path, because the rules (R4, R6) and the label stage read it
//! whole; `draw_routes` draws each shared cell one time.
//!
//! Known limit: the ports. Each edge needs a port cell at each end, except
//! where edges share a trunk, and a self loop needs two port cells of one
//! box. A 5 x 5 node has about 12 port cells, so it has room for about 6
//! self loops. No retry adds ports: such an edge keeps a `Violation`. Of 77
//! failed edges in 2000 random plain graphs, 70 are self loops on nodes
//! with 7 to 13 loops, and 3 are parallel edges in a set of 7.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::router::{self, Dir, Endpoint, Pass, RectMask};
use super::{
    inside, mark_at, straight_at, Axis, CellMark, Direction, Edge, EdgeId, EdgeLabels, End,
    FastMap, FastSet, Graph, GroupBox, GroupId, Item, NodeId, Path, Placement, Rect, Route, Rule,
    Side, Sides, Size, Span, Violation,
};

/// The empty cells around the placement, for routes that go around
pub(crate) const MARGIN: usize = 2;

/// The side of a tile of the block index (see `Statics`)
const TILE: usize = 16;

/// The most tiles of a block in the tile index (see `Statics::large`)
const LARGE_TILES: usize = 64;

/// The extra cost of a step that crosses a border or another route
const CROSS_COST: u32 = 4;

/// The margin of the first search window around the terminals. If the
/// search fails, the margin doubles, up to a window of the full layout.
const FIRST_MARGIN: usize = 3;

/// The largest window of a fallback search (see `Search::around`), in
/// cells. A long stuck edge of a large graph had a window of 4700 x 2650
/// cells, and its search took seconds and hundreds of MB.
const AROUND_AREA: usize = 250_000;

/// The most rounds in one window that remove a goal (see `Search::find`)
const GOAL_ROUNDS: usize = 4;

/// The input of the route stage
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Boxes {
    /// The direction of the ranks: the axis of the lane cells
    pub direction: Direction,
    pub size: Size,
    pub nodes: Vec<Rect>,
    pub ports: Vec<Sides<Span>>,
    /// The innermost group of each node. A note is in the group of its
    /// target.
    pub node_group: Vec<Option<GroupId>>,
    pub groups: Vec<GroupBox>,
    pub group_parent: Vec<Option<GroupId>>,
    /// The lane cells of each edge (see `Placement::lanes`). Empty lists
    /// for a placement without lanes.
    pub lanes: Vec<Vec<Rect>>,
    /// True for each edge that the placement turned
    pub reversed: Vec<bool>,
}

impl Boxes {
    /// The boxes of a graph and its placement
    pub fn new(graph: &Graph, placed: Placement) -> Self {
        let count = graph.nodes.len();
        Self {
            direction: graph.direction,
            size: placed.size,
            nodes: placed.nodes,
            ports: graph.nodes.iter().map(|n| n.ports).collect(),
            node_group: (0..count).map(|v| graph.group_of(NodeId(v))).collect(),
            groups: placed.groups,
            group_parent: graph.groups.iter().map(|g| g.parent).collect(),
            lanes: placed.lanes,
            reversed: placed.reversed,
        }
    }

    /// The boxes with `m` empty cells on each side
    pub fn grown(mut self, m: usize) -> Self {
        let shift = |r: &mut Rect| {
            r.x += m;
            r.y += m;
        };
        self.nodes.iter_mut().for_each(shift);
        for b in &mut self.groups {
            shift(&mut b.rect);
            shift(&mut b.title);
            b.dividers.iter_mut().for_each(|x| *x += m);
        }
        self.lanes.iter_mut().flatten().for_each(shift);
        self.size = Size::new(self.size.w + 2 * m, self.size.h + 2 * m);
        self
    }

    /// The box of the innermost group that holds both ends of `edge`: the
    /// route and the labels of the edge stay inside it (R8)
    pub fn wall(&self, edge: &Edge) -> Option<Rect> {
        Some(self.groups[self.holder(edge)?.0].rect)
    }

    /// The innermost group that holds both ends of `edge` (see
    /// `check::holder`)
    pub fn holder(&self, edge: &Edge) -> Option<GroupId> {
        super::check::holder_in(
            edge,
            |h| self.group_parent[h.0],
            |v| self.node_group[v.0],
            |end, g| self.inside(end, g),
            self.groups.len(),
        )
    }

    /// True if `end` is inside group `g` (see `Graph::inside`)
    fn inside(&self, end: End, g: GroupId) -> bool {
        inside(
            end,
            g,
            |v| self.node_group[v.0],
            |h| self.group_parent[h.0],
            self.groups.len(),
        )
    }
}

/// The result of the route stage
#[derive(Debug)]
pub(crate) struct Routed {
    /// One entry for each edge: `None` for an invisible edge
    pub routes: Vec<Option<Route>>,
    /// One `Path` violation for each edge without a legal route
    pub violations: Vec<Violation>,
    /// Where the search of each edge without a legal route failed, in the
    /// order of `violations`
    pub stuck: Vec<Stuck>,
    /// The cells that the boxes and the routes take
    pub occupied: Occupied,
}

/// The part of an edge where the route stage found no path.
///
/// A route has one segment more than its lane runs: segment `k` goes from
/// terminal `k` to terminal `k + 1`. Terminal 0 is the start end, terminal
/// `k` (for `1 <= k <= lanes`) is lane run `k - 1`, and the last terminal is
/// the end. Thus segment 0 is the gap after the start end, and segment
/// `lanes` is the gap before the end. The retry of item B5 grows the gap of
/// that segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stuck {
    pub edge: EdgeId,
    pub segment: usize,
}

/// The cells that the boxes and the routes take, for the label stage. The
/// coordinates are the coordinates of the boxes.
#[derive(Debug)]
pub(crate) struct Occupied {
    statics: Statics,
    grid: Grid,
}

impl Occupied {
    /// True if no box, border, title or route is in `cell`
    pub fn is_free(&self, cell: (usize, usize)) -> bool {
        let fixed = self.statics.raster(Rect::new(cell.0, cell.1, 1, 1));
        fixed.first() == Some(&Fixed::Free) && !self.grid.visits.contains_key(&cell)
    }

    /// True if no box, border or title is in `cell`. A route can be there.
    pub fn is_open(&self, cell: (usize, usize)) -> bool {
        self.statics.raster(Rect::new(cell.0, cell.1, 1, 1)).first() == Some(&Fixed::Free)
    }

    /// True if no box, border, title or route of another edge is in `cell`
    pub fn is_free_for(&self, cell: (usize, usize), edge: usize) -> bool {
        let fixed = self.statics.raster(Rect::new(cell.0, cell.1, 1, 1));
        let others = self
            .grid
            .visits
            .get(&cell)
            .into_iter()
            .flatten()
            .any(|c| c.edges.iter().any(|&e| e != edge));
        fixed.first() == Some(&Fixed::Free) && !others
    }
}

/// Route each visible edge between the boxes.
///
/// An edge that the stage cannot route gets a direct route, which can
/// break the rules, and a `Violation`. The route stage needs no spacing:
/// the retry in `layout` grows the gaps.
pub(crate) fn route(boxes: &Boxes, edges: &[Edge]) -> Routed {
    route_with(boxes, edges, vec![None; edges.len()], &[])
}

/// Route the visible edges that have no route in `kept`. A kept route is
/// legal in the boxes (the retry moved it with its ranks), and the other
/// routes go around it. The edges of `first` go first, in their order;
/// the other edges follow in index order. The retry puts the failed edges
/// first, so that the edges that had room before go around them.
pub(crate) fn route_with(
    boxes: &Boxes,
    edges: &[Edge],
    mut kept: Vec<Option<Route>>,
    first: &[usize],
) -> Routed {
    let statics = Statics::new(boxes);
    let mut grid = Grid {
        visits: FastMap::default(),
    };
    let runs: Vec<Vec<Run>> = edges
        .iter()
        .enumerate()
        .map(|(e, edge)| bridged(lane_runs(boxes, edge, &boxes.lanes[e]), &statics))
        .collect();
    for (e, edge) in edges.iter().enumerate() {
        if edge.visible {
            for run in &runs[e] {
                grid.add_run(edges, e, run);
            }
        }
    }

    // A kept route that does not fit the boxes (an end moved away from it)
    // is routed again.
    for (e, route) in kept.iter_mut().enumerate() {
        let search = Search {
            edges,
            boxes,
            statics: &statics,
            grid: &grid,
            edge: e,
            wall: boxes.wall(&edges[e]),
        };
        let fits = route
            .as_ref()
            .is_some_and(|r| edges[e].visible && search.fits(&r.cells.to_vec(), &runs[e]));
        if !fits {
            *route = None;
        }
    }
    for e in 0..kept.len() {
        let Some(route) = kept[e].as_ref() else {
            continue;
        };
        let search = Search {
            edges,
            boxes,
            statics: &statics,
            grid: &grid,
            edge: e,
            wall: boxes.wall(&edges[e]),
        };
        let cells = route.cells.to_vec();
        if search.agrees(&cells, &runs[e]) {
            grid.add_route(edges, e, &cells, &runs[e]);
        } else {
            kept[e] = None;
        }
    }

    let mut routes: Vec<Option<Route>> = vec![None; edges.len()];
    let mut stuck = Vec::new();
    let mut done = vec![false; edges.len()];
    // The other edges go from the longest distance across the ranks to the
    // shortest. In a fan, the outer route then takes the outer port and the
    // first turn (see `router::route_turning`), and the inner routes turn below it,
    // without a crossing.
    let across_x = matches!(boxes.direction, Direction::TopDown | Direction::BottomUp);
    let center = |end: End| {
        let r = match end {
            End::Node(v) => boxes.nodes[v.0],
            End::Group(g) => boxes.groups[g.0].rect,
        };
        if across_x {
            2 * r.x + r.w
        } else {
            2 * r.y + r.h
        }
    };
    let mut rest: Vec<usize> = (0..edges.len()).collect();
    rest.sort_by_key(|&e| std::cmp::Reverse(center(edges[e].from).abs_diff(center(edges[e].to))));
    let order = first.iter().copied().chain(rest);
    for e in order {
        if std::mem::replace(&mut done[e], true) || !edges[e].visible {
            continue;
        }
        if let Some(route) = kept[e].take() {
            routes[e] = Some(route);
            continue;
        }
        let search = Search {
            edges,
            boxes,
            statics: &statics,
            grid: &grid,
            edge: e,
            wall: boxes.wall(&edges[e]),
        };
        let (cells, fallback) = match search.edge_cells(&runs[e]) {
            Ok(cells) => (cells, false),
            Err(segment) => {
                stuck.push(Stuck {
                    edge: EdgeId(e),
                    segment,
                });
                // The search of `route_fallbacks` replaces it after the
                // last round of the retry.
                (search.direct(), true)
            }
        };
        // A straight fallback line takes no cell: `route_fallbacks` moves
        // it after the last round, so other routes and labels need not go
        // around it.
        if !fallback {
            grid.add_route(edges, e, &cells, &runs[e]);
        }
        let edge = &edges[e];
        let toward = (
            box_side(boxes, edge.from, edge.to, cells[0]),
            box_side(boxes, edge.to, edge.from, cells[cells.len() - 1]),
        );
        routes[e] = Some(Route {
            cells: Path::from_cells(&cells),
            labels: EdgeLabels::default(),
            reversed: boxes.reversed[e],
            fallback,
            toward,
        });
    }
    stuck.sort_unstable_by_key(|s: &Stuck| s.edge);
    let violations = stuck
        .iter()
        .map(|s| Violation {
            rule: Rule::Path,
            item: Item::Edge(s.edge),
            other: None,
        })
        .collect();
    Routed {
        routes,
        violations,
        stuck,
        occupied: Occupied { statics, grid },
    }
}

/// Give each fallback route (see `Route::fallback`) a route that never
/// enters a box (see `Search::around`), after the last round of the retry.
/// The result has the cells of all routes, for the label stage.
pub(crate) fn route_fallbacks(
    boxes: &Boxes,
    edges: &[Edge],
    routes: &mut [Option<Route>],
) -> Occupied {
    let statics = Statics::new(boxes);
    let mut grid = Grid {
        visits: FastMap::default(),
    };
    let runs: Vec<Vec<Run>> = edges
        .iter()
        .enumerate()
        .map(|(e, edge)| bridged(lane_runs(boxes, edge, &boxes.lanes[e]), &statics))
        .collect();
    for (e, edge) in edges.iter().enumerate() {
        if edge.visible {
            for run in &runs[e] {
                grid.add_run(edges, e, run);
            }
        }
    }
    for (e, route) in routes.iter().enumerate() {
        if let Some(route) = route.as_ref().filter(|r| !r.fallback) {
            grid.add_route(edges, e, &route.cells.to_vec(), &runs[e]);
        }
    }
    let failed: Vec<usize> = (0..routes.len())
        .filter(|&e| routes[e].as_ref().is_some_and(|r| r.fallback))
        .collect();
    if !failed.is_empty() {
        let size = statics.size;
        let fixed = statics.raster(Rect::new(0, 0, size.w, size.h));
        let nodes = RectMask::new(boxes.nodes.iter().copied());
        for &e in &failed {
            let search = Search {
                edges,
                boxes,
                statics: &statics,
                grid: &grid,
                edge: e,
                wall: boxes.wall(&edges[e]),
            };
            let found = search.around(&fixed, &nodes);
            let edge = &edges[e];
            let route = routes[e].as_mut().expect("a fallback route");
            if let Some(cells) = found {
                route.toward = (
                    box_side(boxes, edge.from, edge.to, cells[0]),
                    box_side(boxes, edge.to, edge.from, cells[cells.len() - 1]),
                );
                route.cells = Path::from_cells(&cells);
            }
            // The next fallback routes go around this one.
            grid.add_route(edges, e, &route.cells.to_vec(), &runs[e]);
        }
    }
    Occupied { statics, grid }
}

impl Axis {
    fn of(d: Dir) -> Self {
        if d.is_horizontal() {
            Axis::Across
        } else {
            Axis::Down
        }
    }
}

/// The routes in one cell with the same target end, style, axis and mark.
///
/// Many edges can share one lane cell. One class for all of them keeps the
/// test of a cell short: a binary search, not a loop over each edge.
#[derive(Debug, Clone)]
struct Class {
    to: End,
    style: u8,
    /// The edges do not share cells (`Edge::alone`)
    alone: bool,
    /// `None` at an end cell or a corner
    straight: Option<Axis>,
    /// The end that the mark in this cell points to
    mark: Option<CellMark>,
    /// The edges, sorted
    edges: Vec<usize>,
    /// The start end of each edge, sorted, with repeats
    froms: Vec<End>,
}

impl Class {
    /// The number of other edges (not `edge`) in the class that start at
    /// `from`
    fn others_from(&self, from: End, edge: usize, own_from: End) -> usize {
        let lo = self.froms.partition_point(|f| *f < from);
        let hi = self.froms.partition_point(|f| *f <= from);
        let own = usize::from(self.edges.binary_search(&edge).is_ok() && own_from == from);
        hi - lo - own
    }
}

/// The routes so far, cell by cell. The stage only looks up cells, so the
/// order of the map does not matter.
#[derive(Debug)]
struct Grid {
    visits: FastMap<(usize, usize), Vec<Class>>,
}

impl Grid {
    fn add(
        &mut self,
        cell: (usize, usize),
        e: usize,
        edge: &Edge,
        straight: Option<Axis>,
        mark: Option<CellMark>,
    ) {
        // Most cells hold one class with one edge: a capacity of one keeps
        // the grid of a large layout small (the default is four).
        let classes = self
            .visits
            .entry(cell)
            .or_insert_with(|| Vec::with_capacity(1));
        let same = |c: &&mut Class| {
            (c.to, c.style, c.straight, c.mark, c.alone)
                == (edge.to, edge.style.0, straight, mark, !edge.shares())
        };
        let class = match classes.iter_mut().position(|c| same(&c)) {
            Some(k) => &mut classes[k],
            None => {
                classes.push(Class {
                    to: edge.to,
                    style: edge.style.0,
                    alone: !edge.shares(),
                    straight,
                    mark,
                    edges: Vec::with_capacity(1),
                    froms: Vec::with_capacity(1),
                });
                classes.last_mut().expect("pushed")
            }
        };
        if let Err(k) = class.edges.binary_search(&e) {
            class.edges.insert(k, e);
            let k = class.froms.partition_point(|f| *f <= edge.from);
            class.froms.insert(k, edge.from);
        }
    }

    fn add_run(&mut self, edges: &[Edge], e: usize, run: &Run) {
        for &cell in &run.cells {
            self.add(cell, e, &edges[e], Some(Axis::of(run.dir)), None);
        }
    }

    /// Remove the record of edge `e` from `cell`
    fn remove(&mut self, cell: (usize, usize), e: usize, edge: &Edge) {
        let Some(classes) = self.visits.get_mut(&cell) else {
            return;
        };
        for class in classes.iter_mut() {
            if let Ok(k) = class.edges.binary_search(&e) {
                class.edges.remove(k);
                let k = class.froms.partition_point(|f| *f < edge.from);
                class.froms.remove(k);
            }
        }
        classes.retain(|c| !c.edges.is_empty());
    }

    /// Record the cells of a route. The lane cells are in the grid already,
    /// as straight cells without a mark. A lane cell that is an end of the
    /// route (possible with gaps of 0) gets its real record.
    fn add_route(&mut self, edges: &[Edge], e: usize, cells: &[(usize, usize)], runs: &[Run]) {
        let edge = &edges[e];
        let lane: FastMap<(usize, usize), Axis> = runs
            .iter()
            .flat_map(|r| r.cells.iter().map(move |&c| (c, Axis::of(r.dir))))
            .collect();
        for (k, &cell) in cells.iter().enumerate() {
            let straight = straight_at(cells, k);
            let mark = mark_at(edge, k, cells.len());
            if let Some(&axis) = lane.get(&cell) {
                if straight == Some(axis) && mark.is_none() {
                    continue;
                }
                self.remove(cell, e, edge);
            }
            self.add(cell, e, edge, straight, mark);
        }
    }
}

/// The cells of one lane rectangle, in the order of travel
#[derive(Debug, Clone)]
struct Run {
    cells: Vec<(usize, usize)>,
    dir: Dir,
}

/// The runs with the gap cells between two runs in one line.
///
/// When two runs of a lane follow each other in one column (one row in LR
/// and RL), the gap cells between them belong to the first run, if no box
/// is there and a border there is crossed straight. The stage records them
/// with the lane, so that another route crosses them only straight and
/// does not turn in them. Then the lane keeps its column through the gap.
fn bridged(mut runs: Vec<Run>, statics: &Statics) -> Vec<Run> {
    for k in 1..runs.len() {
        let (exit, enter, dir) = (
            runs[k - 1].cells[runs[k - 1].cells.len() - 1],
            runs[k].cells[0],
            runs[k].dir,
        );
        if runs[k - 1].dir != dir {
            continue;
        }
        let mut gap = Vec::new();
        let mut at = exit;
        let open = loop {
            let Some(next) = dir.step(at.0, at.1) else {
                break false;
            };
            if next == enter {
                break true;
            }
            if next.0 >= statics.size.w || next.1 >= statics.size.h {
                break false;
            }
            let fixed = statics.raster(Rect::new(next.0, next.1, 1, 1))[0];
            let ok = match fixed {
                Fixed::Free => true,
                Fixed::CrossAcross => dir.is_horizontal(),
                Fixed::CrossDown => !dir.is_horizontal(),
                Fixed::Blocked => false,
            };
            if !ok {
                break false;
            }
            gap.push(next);
            at = next;
        };
        if open {
            runs[k - 1].cells.extend(gap);
        }
    }
    runs
}

/// The lane rectangles of an edge as runs. The ranks give the axis of a
/// run: down in TB and BT, across in LR and RL. The box or the lane before
/// the run gives its direction on that axis.
fn lane_runs(boxes: &Boxes, edge: &Edge, lanes: &[Rect]) -> Vec<Run> {
    let down = matches!(boxes.direction, Direction::TopDown | Direction::BottomUp);
    let mut before = end_rect(boxes, edge.from);
    lanes
        .iter()
        .map(|&lane| {
            let dir = match (down, before.bottom() <= lane.y, before.right() <= lane.x) {
                (true, true, _) => Dir::Down,
                (true, false, _) => Dir::Up,
                (false, _, true) => Dir::Right,
                (false, _, false) => Dir::Left,
            };
            let mut cells: Vec<(usize, usize)> = (lane.y..lane.bottom())
                .flat_map(|y| (lane.x..lane.right()).map(move |x| (x, y)))
                .collect();
            if matches!(dir, Dir::Up | Dir::Left) {
                cells.reverse();
            }
            before = lane;
            Run { cells, dir }
        })
        .collect()
}

/// The side of `cell` where the box of `end` is. The cell is next to the
/// box from outside, or next to the inner side of the border for an edge
/// between a group and a member (see `Graph::inside`). A cell that is not
/// next to the box (a direct route) gets `Bottom`.
fn box_side(boxes: &Boxes, end: End, other: End, (x, y): (usize, usize)) -> Side {
    let r = end_rect(boxes, end);
    let inner = matches!(end, End::Group(g) if boxes.inside(other, g));
    let across = (r.x..r.right()).contains(&x);
    let down = (r.y..r.bottom()).contains(&y);
    if inner {
        if y == r.y + 1 {
            Side::Top
        } else if y + 2 == r.bottom() {
            Side::Bottom
        } else if x == r.x + 1 {
            Side::Left
        } else {
            Side::Right
        }
    } else if across && y + 1 == r.y {
        Side::Bottom
    } else if across && y == r.bottom() {
        Side::Top
    } else if down && x + 1 == r.x {
        Side::Right
    } else if down && x == r.right() {
        Side::Left
    } else {
        Side::Bottom
    }
}

fn end_rect(boxes: &Boxes, end: End) -> Rect {
    match end {
        End::Node(v) => boxes.nodes[v.0],
        End::Group(g) => boxes.groups[g.0].rect,
    }
}

/// What a cell holds, before any route
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fixed {
    Free,
    /// A node, a title or a group corner
    Blocked,
    /// A vertical border or divider: a route crosses it only across
    CrossAcross,
    /// A horizontal border: a route crosses it only down or up
    CrossDown,
}

/// The boxes, sorted for a search by position, without a grid of the
/// layout area
#[derive(Debug)]
struct Statics {
    size: Size,
    /// Nodes, titles and corners
    blocks: Vec<Rect>,
    /// The blocks in each tile of `TILE` x `TILE` cells, for a lookup that
    /// does not depend on the number of boxes in a row or a column
    tiles: FastMap<(usize, usize), Vec<usize>>,
    /// The blocks in more than `LARGE_TILES` tiles: a nested `Own` group is
    /// one large block, and its tiles cost time in proportion to its area
    large: Vec<usize>,
    /// Vertical lines `(x, first row, end row)`, sorted. The lines of one
    /// column do not overlap (R3), so a binary search finds the lines of a
    /// window in each column.
    columns: Vec<(usize, usize, usize)>,
    /// Horizontal lines `(y, first column, end column)`, sorted in the same
    /// way
    rows: Vec<(usize, usize, usize)>,
}

/// The lines of `lines` (sorted, see `Statics::columns`) at positions
/// `at`, that reach into `span`
fn lines_in(
    lines: &[(usize, usize, usize)],
    at: Range<usize>,
    span: Range<usize>,
) -> impl Iterator<Item = &(usize, usize, usize)> {
    at.flat_map(move |p| {
        let lo = lines.partition_point(|l| (l.0, l.2) <= (p, span.start));
        lines[lo..]
            .iter()
            .take_while(move |l| l.0 == p && l.1 < span.end)
    })
}

impl Statics {
    fn new(boxes: &Boxes) -> Self {
        let mut blocks: Vec<Rect> = boxes.nodes.clone();
        let mut columns = Vec::new();
        let mut rows = Vec::new();
        for b in &boxes.groups {
            let r = b.rect;
            if r.w == 0 || r.h == 0 {
                continue;
            }
            blocks.push(b.title);
            // The title rows below the border: a route crosses them straight
            // down or up, as a border (see `check::title_band`).
            if let Some(band) = super::check::title_band(b) {
                for y in band.y..band.bottom() {
                    rows.push((y, band.x, band.right()));
                }
            }
            for (x, y) in [
                (r.x, r.y),
                (r.right() - 1, r.y),
                (r.x, r.bottom() - 1),
                (r.right() - 1, r.bottom() - 1),
            ] {
                blocks.push(Rect::new(x, y, 1, 1));
            }
            let inner_rows = (r.y + 1, r.bottom().saturating_sub(1));
            for x in [r.x, r.right() - 1] {
                columns.push((x, inner_rows.0, inner_rows.1));
            }
            // A divider starts below the title rows (see `check::dividers`).
            let below_title = r.y + b.title.h.max(1);
            for &x in &b.dividers {
                columns.push((x, below_title, inner_rows.1));
            }
            for y in [r.y, r.bottom() - 1] {
                rows.push((y, r.x + 1, r.right().saturating_sub(1)));
            }
        }
        let mut tiles: FastMap<(usize, usize), Vec<usize>> = FastMap::default();
        let mut large = Vec::new();
        for (i, r) in blocks
            .iter()
            .enumerate()
            .filter(|(_, r)| r.w > 0 && r.h > 0)
        {
            let count = ((r.right() - 1) / TILE - r.x / TILE + 1)
                * ((r.bottom() - 1) / TILE - r.y / TILE + 1);
            if count > LARGE_TILES {
                large.push(i);
                continue;
            }
            for ty in r.y / TILE..=(r.bottom() - 1) / TILE {
                for tx in r.x / TILE..=(r.right() - 1) / TILE {
                    tiles.entry((tx, ty)).or_default().push(i);
                }
            }
        }
        columns.sort_unstable();
        rows.sort_unstable();
        Self {
            size: boxes.size,
            blocks,
            tiles,
            large,
            columns,
            rows,
        }
    }

    /// The fixed content of each cell of `window`, row by row
    fn raster(&self, window: Rect) -> Vec<Fixed> {
        let mut out = vec![Fixed::Free; window.w * window.h];
        let mut paint = |x0: usize, x1: usize, y0: usize, y1: usize, kind: Fixed| {
            for y in y0.max(window.y)..y1.min(window.bottom()) {
                for x in x0.max(window.x)..x1.min(window.right()) {
                    out[(y - window.y) * window.w + x - window.x] = kind;
                }
            }
        };
        let (xs, ys) = (window.x..window.right(), window.y..window.bottom());
        for &(x, y0, y1) in lines_in(&self.columns, xs.clone(), ys.clone()) {
            paint(x, x + 1, y0, y1, Fixed::CrossAcross);
        }
        for &(y, x0, x1) in lines_in(&self.rows, ys, xs) {
            paint(x0, x1, y, y + 1, Fixed::CrossDown);
        }
        if window.w > 0 && window.h > 0 {
            // A block in more tiles of the window is drawn one time.
            let mut found: Vec<usize> = Vec::new();
            for ty in window.y / TILE..=(window.bottom() - 1) / TILE {
                for tx in window.x / TILE..=(window.right() - 1) / TILE {
                    found.extend(self.tiles.get(&(tx, ty)).into_iter().flatten());
                }
            }
            found.extend(self.large.iter().filter(|&&i| {
                let r = self.blocks[i];
                r.x < window.right()
                    && window.x < r.right()
                    && r.y < window.bottom()
                    && window.y < r.bottom()
            }));
            found.sort_unstable();
            found.dedup();
            for r in found.into_iter().map(|i| self.blocks[i]) {
                paint(r.x, r.right(), r.y, r.bottom(), Fixed::Blocked);
            }
        }
        out
    }
}

/// A cell where a search starts or ends
#[derive(Debug, Clone)]
struct Terminal {
    cell: (usize, usize),
    /// The direction that leaves a start, or that enters a goal
    dir: Dir,
    /// The end whose mark the cell holds
    mark: Option<CellMark>,
    /// The side of the box that the cell is next to. `None` for the end of
    /// a lane run
    side: Option<Side>,
}

/// The search for the route of one edge
struct Search<'a> {
    edges: &'a [Edge],
    boxes: &'a Boxes,
    statics: &'a Statics,
    grid: &'a Grid,
    edge: usize,
    /// The group box that the route stays inside (see `Boxes::wall`)
    wall: Option<Rect>,
}

/// True if `cell` is not inside the border of `wall`
fn beyond(wall: Option<Rect>, (x, y): (usize, usize)) -> bool {
    wall.is_some_and(|w| x <= w.x || y <= w.y || x + 1 >= w.right() || y + 1 >= w.bottom())
}

impl Search<'_> {
    fn this(&self) -> &Edge {
        &self.edges[self.edge]
    }

    /// The route of the edge: from the start ports through each lane run
    /// to the end ports
    /// The route of the edge, or the segment where no search found a path
    /// (see `Stuck`)
    fn edge_cells(&self, runs: &[Run]) -> Result<Vec<(usize, usize)>, usize> {
        let edge = self.this();
        let start_mark = edge.marks.start.map(|m| (edge.from, m));
        let end_mark = edge.marks.end.map(|m| (edge.to, m));
        let mut starts = self.ports(edge.from, edge.to, true, start_mark);
        if edge.alone {
            self.spread(&mut starts, edge.labels.start);
        }
        let mut cells: Vec<(usize, usize)> = Vec::new();
        let mut used: FastSet<(usize, usize)> = FastSet::default();
        for (segment, run) in runs.iter().enumerate() {
            let goal = Terminal {
                cell: run.cells[0],
                dir: run.dir,
                mark: None,
                side: None,
            };
            // Most lanes keep their column from rank to rank: the route then
            // goes straight through the gap, without a search.
            let path = match (cells.last(), &starts[..]) {
                (Some(&last), [only]) if only.dir == run.dir => self.straight(last, &goal, &used),
                _ => None,
            };
            let path = match path {
                Some(path) => path,
                None => self.find(&starts, &[goal], &used).ok_or(segment)?,
            };
            append(&mut cells, &mut used, path);
            append(&mut cells, &mut used, run.cells.clone());
            starts = vec![Terminal {
                cell: run.cells[run.cells.len() - 1],
                dir: run.dir,
                mark: None,
                side: None,
            }];
        }
        let mut goals = self.ports(edge.to, edge.from, false, end_mark);
        if edge.alone {
            self.spread(&mut goals, edge.labels.end);
        }
        if start_mark.is_some() && end_mark.is_some() && edge.from != edge.to {
            // One cell cannot hold two marks (R4). A self loop has its start
            // and its goal on different sides already.
            goals.retain(|g| starts.iter().all(|s| s.cell != g.cell));
        }
        if edge.from == edge.to {
            // A self loop: the start and the goal are on different sides, so
            // that the route cannot turn back to its start cell.
            return Side::ALL
                .iter()
                .filter_map(|&side| {
                    let starts: Vec<Terminal> = starts
                        .iter()
                        .filter(|t| t.side == Some(side))
                        .cloned()
                        .collect();
                    let goals: Vec<Terminal> = goals
                        .iter()
                        .filter(|t| t.side != Some(side))
                        .cloned()
                        .collect();
                    self.find(&starts, &goals, &FastSet::default())
                })
                .min_by_key(Vec::len)
                .ok_or(0);
        }
        // Trunk preference: a goal that is the end cell of a sibling route
        // that this edge can share (see `trunk_at`), or a start that is the
        // start cell of one, so that the lines of one box join one trunk
        // and one mark, as the inheritance lines of a UML tree.
        let near = runs.is_empty();
        let path = self
            .find(&starts, &goals, &used)
            .map(|direct| {
                let pick = |list: &[Terminal], start: bool| -> Vec<Terminal> {
                    list.iter()
                        .filter(|t| near && self.trunk_at(t, start))
                        .cloned()
                        .collect()
                };
                let (trunk_goals, trunk_starts) = (pick(&goals, false), pick(&starts, true));
                let direct = if trunk_goals.is_empty() {
                    direct
                } else {
                    let path = self.find(&starts, &trunk_goals, &used);
                    self.joined(direct, path, &goals, false)
                };
                if trunk_starts.is_empty() {
                    direct
                } else {
                    let path = self.find(&trunk_starts, &goals, &used);
                    self.joined(direct, path, &starts, true)
                }
            })
            .ok_or(runs.len())?;
        append(&mut cells, &mut used, path);
        Ok(cells)
    }

    /// `path` (into a trunk) instead of `direct`, if it meets the box at
    /// the same side (`ends`: the starts if `start`, else the goals), is
    /// longer only by the distance between the two end cells (and 2 cells
    /// for the turns), and crosses no more other lines. Else `direct`.
    fn joined(
        &self,
        direct: Vec<(usize, usize)>,
        path: Option<Vec<(usize, usize)>>,
        ends: &[Terminal],
        start: bool,
    ) -> Vec<(usize, usize)> {
        let Some(path) = path else {
            return direct;
        };
        let end = |p: &[(usize, usize)]| if start { p[0] } else { p[p.len() - 1] };
        let (a, b) = (end(&direct), end(&path));
        let side = |cell| ends.iter().find(|t| t.cell == cell).and_then(|t| t.side);
        let apart = a.0.abs_diff(b.0) + a.1.abs_diff(b.1);
        // A cell of another route that this edge does not share
        let this = self.this();
        let crossings = |p: &[(usize, usize)]| {
            p.iter()
                .filter(|cell| {
                    self.grid.visits.get(cell).is_some_and(|classes| {
                        classes.iter().any(|c| {
                            c.alone
                                || c.style != this.style.0
                                || (c.to != this.to && c.froms.iter().any(|f| *f != this.from))
                        })
                    })
                })
                .count()
        };
        if side(a) == side(b)
            && path.len() <= direct.len() + apart + 2
            && crossings(&path) <= crossings(&direct)
        {
            path
        } else {
            direct
        }
    }

    /// True if terminal `t` is the end cell (or with `start`, the start
    /// cell) of another route that this edge can share: the same target
    /// (or source), style and mark, and both edges share (see `Edge::shares`). The other edge
    /// is a sibling: both go to the next rank, in the order of the ranks,
    /// and their other ends are in one rank (as the subclasses of a UML
    /// tree).
    fn trunk_at(&self, t: &Terminal, start: bool) -> bool {
        let this = self.this();
        let boxes = self.boxes;
        // In the next rank, not turned
        let near = |e: usize| !boxes.reversed[e] && boxes.lanes[e].is_empty();
        let rank_span = |end: End| {
            let r = end_rect(boxes, end);
            match boxes.direction {
                Direction::TopDown | Direction::BottomUp => (r.y, r.bottom()),
                Direction::LeftRight | Direction::RightLeft => (r.x, r.right()),
            }
        };
        let far = |e: &Edge| if start { e.to } else { e.from };
        let own = rank_span(far(this));
        let sibling = |e: usize| {
            let other = rank_span(far(&self.edges[e]));
            e != self.edge && near(e) && other.0 < own.1 && own.0 < other.1
        };
        let same_end = |c: &Class| {
            if start {
                c.froms.iter().all(|f| *f == this.from)
            } else {
                c.to == this.to
            }
        };
        // A trunk ends in a mark: one arrow or one triangle for the tree. A
        // fan of lines without a mark keeps its own ports.
        t.mark.is_some()
            && this.shares()
            && near(self.edge)
            && self.grid.visits.get(&t.cell).is_some_and(|classes| {
                classes.iter().any(|c| {
                    !c.alone
                        && same_end(c)
                        && c.style == this.style.0
                        && c.mark == t.mark
                        && c.straight.is_none()
                        && c.edges.iter().any(|&e| sibling(e))
                })
            })
    }

    /// True if `cells` is still a legal route of the edge in the boxes: a
    /// connected path from a start port to an end port, through the lane
    /// cells, with no cell in a box or a title, and only straight steps
    /// across a border. The other routes are not tested: a kept route moved
    /// with its ranks, as the routes around it did.
    fn fits(&self, cells: &[(usize, usize)], runs: &[Run]) -> bool {
        let edge = self.this();
        let (Some(&first), Some(&last)) = (cells.first(), cells.last()) else {
            return false;
        };
        let starts = self.ports(edge.from, edge.to, true, None);
        let goals = self.ports(edge.to, edge.from, false, None);
        let leaves = starts.iter().any(|t| {
            t.cell == first && (cells.len() == 1 || t.dir.step(first.0, first.1) == Some(cells[1]))
        });
        let enters = goals.iter().any(|t| {
            let before = cells.len().checked_sub(2).map(|k| cells[k]);
            t.cell == last && before.is_none_or(|b| t.dir.step(b.0, b.1) == Some(last))
        });
        let lanes = runs
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| cells.contains(c));
        let connected = cells
            .windows(2)
            .all(|w| w[0].0.abs_diff(w[1].0) + w[0].1.abs_diff(w[1].1) == 1);
        let clear = cells.iter().enumerate().all(|(k, &(x, y))| {
            let kind = self.statics.raster(Rect::new(x, y, 1, 1));
            match kind.first() {
                Some(Fixed::Free) => true,
                Some(Fixed::CrossAcross) => straight_at(cells, k) == Some(Axis::Across),
                Some(Fixed::CrossDown) => straight_at(cells, k) == Some(Axis::Down),
                _ => false,
            }
        });
        let inside = !cells.iter().any(|&c| beyond(self.wall, c));
        leaves && enters && lanes && connected && clear && inside
    }

    /// True if `cells` shares no cell against the rules with the routes and
    /// lanes in the grid (R6, as in `check`): a cell of another edge is a
    /// crossing, or the two edges may share it with the same mark. A kept
    /// route moved with its ends, and the routes around it can move by
    /// another amount.
    fn agrees(&self, cells: &[(usize, usize)], runs: &[Run]) -> bool {
        let edge = self.this();
        cells.iter().enumerate().all(|(k, cell)| {
            if runs.iter().any(|r| r.cells.contains(cell)) {
                return true;
            }
            let straight = straight_at(cells, k);
            let mark = mark_at(edge, k, cells.len());
            self.grid.visits.get(cell).into_iter().flatten().all(|c| {
                let own = c.edges.binary_search(&self.edge).is_ok();
                let others = c.edges.len() - usize::from(own);
                if others == 0 {
                    return true;
                }
                let crossing = matches!((straight, c.straight), (Some(a), Some(b)) if a != b);
                let same_from = c.others_from(edge.from, self.edge, edge.from);
                let shared = !c.alone
                    && edge.shares()
                    && c.style == edge.style.0
                    && c.mark == mark
                    && if c.to == edge.to {
                        same_from == 0
                    } else {
                        same_from == others
                    };
                crossing || shared
            })
        })
    }

    /// The straight path from `from` to the goal, in the direction of the
    /// goal, if each cell obeys the rules
    fn straight(
        &self,
        from: (usize, usize),
        goal: &Terminal,
        used: &FastSet<(usize, usize)>,
    ) -> Option<Vec<(usize, usize)>> {
        let dir = goal.dir;
        // The goal must be on the line from `from` in the direction `dir`.
        let (dx, dy) = (goal.cell.0.cmp(&from.0), goal.cell.1.cmp(&from.1));
        let aligned = match dir {
            Dir::Down => dx.is_eq() && dy.is_gt(),
            Dir::Up => dx.is_eq() && dy.is_lt(),
            Dir::Right => dy.is_eq() && dx.is_gt(),
            Dir::Left => dy.is_eq() && dx.is_lt(),
        };
        if !aligned {
            return None;
        }
        let mut path = vec![from];
        let mut at = from;
        while at != goal.cell {
            at = dir.step(at.0, at.1)?;
            if at.0 >= self.statics.size.w || at.1 >= self.statics.size.h {
                return None;
            }
            let kind = self.statics.raster(Rect::new(at.0, at.1, 1, 1))[0];
            let ok = if at == goal.cell {
                self.rule(at, kind, dir, Some(goal.mark)) == Pass::Free
            } else {
                !used.contains(&at) && self.rule(at, kind, dir, None) != Pass::Blocked
            };
            if !ok {
                return None;
            }
            path.push(at);
        }
        Some(path)
    }

    /// A route for an edge with no legal route: it can cross and run on
    /// other routes, but it never enters a box, a title or a group corner.
    /// The margin of the layout is free, so a route can go around the
    /// outside. If no such route exists, a second search blocks only the
    /// nodes (`nodes`) and can end on each cell beside the two boxes.
    ///
    /// `fixed` is the raster of the whole layout. The search runs in a
    /// window around the two boxes, which doubles until a route fits or
    /// the window holds the layout.
    fn around(&self, fixed: &[Fixed], nodes: &RectMask) -> Option<Vec<(usize, usize)>> {
        let edge = self.this();
        let size = self.statics.size;
        let point = |t: &Terminal| Endpoint {
            x: t.cell.0,
            y: t.cell.1,
            dir: t.dir,
            cost: 0,
        };
        // A box without ports (too small) uses each cell beside its sides.
        let beside = |end: End, start: bool| -> Vec<Endpoint> {
            let r = end_rect(self.boxes, end);
            let mut out = Vec::new();
            let mut add = |x: usize, y: usize, out_dir: Dir| {
                let dir = if start { out_dir } else { out_dir.opposite() };
                out.push(Endpoint { x, y, dir, cost: 0 });
            };
            for x in r.x..r.right() {
                if let Some(y) = r.y.checked_sub(1) {
                    add(x, y, Dir::Up);
                }
                add(x, r.bottom(), Dir::Down);
            }
            for y in r.y..r.bottom() {
                if let Some(x) = r.x.checked_sub(1) {
                    add(x, y, Dir::Left);
                }
                add(r.right(), y, Dir::Right);
            }
            out.retain(|e| e.x < size.w && e.y < size.h);
            out
        };
        let terminals = |end: End, other: End, start: bool| {
            let ports: Vec<_> = self
                .ports(end, other, start, None)
                .iter()
                .map(point)
                .collect();
            if ports.is_empty() {
                beside(end, start)
            } else {
                ports
            }
        };
        let starts = terminals(edge.from, edge.to, true);
        let goals = terminals(edge.to, edge.from, false);
        // A port can be on another route or on a group border: the line
        // then joins it there.
        let ends: FastSet<(usize, usize)> =
            starts.iter().chain(&goals).map(|e| (e.x, e.y)).collect();
        let strict = |x: usize, y: usize, d: Dir| {
            let on_route = || !ends.contains(&(x, y)) && self.grid.visits.contains_key(&(x, y));
            if beyond(self.wall, (x, y)) {
                return Pass::Blocked;
            }
            match fixed[y * size.w + x] {
                Fixed::Blocked => Pass::Blocked,
                // A terminal on a group border: the line starts there.
                _ if ends.contains(&(x, y)) => Pass::Free,
                Fixed::Free if on_route() => Pass::Cross(CROSS_COST),
                Fixed::Free => Pass::Free,
                Fixed::CrossAcross if Axis::of(d) == Axis::Across => Pass::Cross(CROSS_COST),
                Fixed::CrossDown if Axis::of(d) == Axis::Down => Pass::Cross(CROSS_COST),
                Fixed::CrossAcross | Fixed::CrossDown => Pass::Blocked,
            }
        };
        // The second search keeps the route in its group (R8) if it can;
        // the third one only keeps it out of the boxes, which matters more.
        let loose = |x: usize, y: usize, walled: bool| {
            if nodes.contains(x, y) || (walled && beyond(self.wall, (x, y))) {
                Pass::Blocked
            } else {
                Pass::Free
            }
        };
        // Each cell beside the boxes is a terminal of the second search, in
        // each direction: a box between other boxes can have no cell that a
        // line meets straight, and a line beside it is better than a line
        // through the boxes.
        let all = |ts: &[Endpoint], end: End, start: bool| -> Vec<Endpoint> {
            let near = beside(end, start)
                .into_iter()
                .flat_map(|e| Dir::ALL.into_iter().map(move |dir| Endpoint { dir, ..e }));
            ts.iter().copied().chain(near).collect()
        };
        let (starts2, goals2) = (all(&starts, edge.from, true), all(&goals, edge.to, false));
        let (a, b) = (
            end_rect(self.boxes, edge.from),
            end_rect(self.boxes, edge.to),
        );
        let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
        let (x1, y1) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
        let mut grow = 4;
        loop {
            let wx = x0.saturating_sub(grow);
            let wy = y0.saturating_sub(grow);
            let window = Rect::new(
                wx,
                wy,
                (x1 + grow).min(size.w) - wx,
                (y1 + grow).min(size.h) - wy,
            );
            // A window larger than AROUND_AREA cells costs too much time
            // and memory: then the straight line stays.
            if window.w * window.h > AROUND_AREA {
                return None;
            }
            let local = |ts: &[Endpoint]| -> Vec<Endpoint> {
                ts.iter()
                    .filter(|t| window.contains_point(t.x, t.y))
                    .map(|t| Endpoint {
                        x: t.x - wx,
                        y: t.y - wy,
                        ..*t
                    })
                    .collect()
            };
            let global = |cells: Vec<(usize, usize)>| {
                cells.into_iter().map(|(x, y)| (x + wx, y + wy)).collect()
            };
            let (w, h) = (window.w, window.h);
            let found = router::route(w, h, &local(&starts), &local(&goals), &|x, y, d| {
                strict(x + wx, y + wy, d)
            })
            .or_else(|| {
                router::route(w, h, &local(&starts2), &local(&goals2), &|x, y, _| {
                    loose(x + wx, y + wy, true)
                })
            })
            .or_else(|| {
                router::route(w, h, &local(&starts2), &local(&goals2), &|x, y, _| {
                    loose(x + wx, y + wy, false)
                })
            });
            if let Some(cells) = found {
                return Some(global(cells));
            }
            if w == size.w && h == size.h {
                return None;
            }
            grow *= 2;
        }
    }

    /// A route that ignores the rules, for an edge with no legal route and
    /// no free port: from the center of one end to the center of the other
    fn direct(&self) -> Vec<(usize, usize)> {
        let (a, b) = (
            end_rect(self.boxes, self.this().from),
            end_rect(self.boxes, self.this().to),
        );
        let (mut x, mut y) = (
            a.cx(),
            a.bottom().min(self.statics.size.h.saturating_sub(1)),
        );
        let mut cells = vec![(x, y)];
        while x != b.cx() {
            x = if x < b.cx() { x + 1 } else { x - 1 };
            cells.push((x, y));
        }
        while y != b.y.saturating_sub(1) {
            y = if y < b.y { y + 1 } else { y - 1 };
            cells.push((x, y));
        }
        cells
    }

    /// The port cells of `end`. `start` gives the direction: away from the
    /// box for a start, into the box for a goal. An edge between a group
    /// and a member uses the inner side of the border.
    fn ports(&self, end: End, other: End, start: bool, mark: Option<CellMark>) -> Vec<Terminal> {
        let terminal = |cell, out: Dir, side: Side| Terminal {
            cell,
            dir: if start { out } else { out.opposite() },
            mark,
            side: Some(side),
        };
        let mut out = Vec::new();
        match end {
            End::Group(g) if self.boxes.inside(other, g) => {
                let r = self.boxes.groups[g.0].rect;
                if r.w < 5 || r.h < 5 {
                    return out;
                }
                // The inner ring without its corners: the route leaves the
                // border inward, or arrives at it outward.
                for x in r.x + 2..r.right() - 2 {
                    out.push(terminal((x, r.y + 1), Dir::Down, Side::Top));
                    out.push(terminal((x, r.bottom() - 2), Dir::Up, Side::Bottom));
                }
                for y in r.y + 2..r.bottom() - 2 {
                    out.push(terminal((r.x + 1, y), Dir::Right, Side::Left));
                    out.push(terminal((r.right() - 2, y), Dir::Left, Side::Right));
                }
            }
            _ => {
                let (r, ports) = match end {
                    End::Node(v) => (self.boxes.nodes[v.0], self.boxes.ports[v.0]),
                    End::Group(g) => {
                        let r = self.boxes.groups[g.0].rect;
                        (r, Sides::inside_corners(Size::new(r.w, r.h)))
                    }
                };
                let span = |side: Side| -> Span { *ports.get(side) };
                for o in (span(Side::Top).start..span(Side::Top).end).filter(|&o| o < r.w) {
                    if let Some(y) = r.y.checked_sub(1) {
                        out.push(terminal((r.x + o, y), Dir::Up, Side::Top));
                    }
                }
                for o in (span(Side::Bottom).start..span(Side::Bottom).end).filter(|&o| o < r.w) {
                    out.push(terminal((r.x + o, r.bottom()), Dir::Down, Side::Bottom));
                }
                for o in (span(Side::Left).start..span(Side::Left).end).filter(|&o| o < r.h) {
                    if let Some(x) = r.x.checked_sub(1) {
                        out.push(terminal((x, r.y + o), Dir::Left, Side::Left));
                    }
                }
                for o in (span(Side::Right).start..span(Side::Right).end).filter(|&o| o < r.h) {
                    out.push(terminal((r.right(), r.y + o), Dir::Right, Side::Right));
                }
            }
        }
        out.retain(|t| t.cell.0 < self.statics.size.w && t.cell.1 < self.statics.size.h);
        out
    }

    /// Keep the ports of an edge that is alone apart from other routes: no
    /// other route within the size of the end label plus one cell, along
    /// the side. Then the label has room beside the line. A side with no
    /// port so far apart keeps all its ports.
    fn spread(&self, ports: &mut Vec<Terminal>, label: Option<Size>) {
        let apart = |t: &Terminal| {
            let Some(side) = t.side else { return true };
            let along_x = matches!(side, Side::Top | Side::Bottom);
            let gap = 1 + label.map_or(0, |l| if along_x { l.w } else { l.h });
            let (x, y) = t.cell;
            !self.grid.visits.contains_key(&t.cell)
                && (1..=gap).all(|d| {
                    let near = if along_x {
                        [x.checked_sub(d).map(|x| (x, y)), Some((x + d, y))]
                    } else {
                        [y.checked_sub(d).map(|y| (x, y)), Some((x, y + d))]
                    };
                    near.into_iter()
                        .flatten()
                        .all(|c| !self.grid.visits.contains_key(&c))
                })
        };
        // Per side: a side without such a port keeps all its ports, so that
        // a crowded side does not send the route around the box.
        let sides: Vec<Option<Side>> = ports.iter().map(|t| t.side).collect();
        let has_apart = |side: Option<Side>| ports.iter().any(|t| t.side == side && apart(t));
        let keep: Vec<bool> = ports
            .iter()
            .zip(&sides)
            .map(|(t, &side)| apart(t) || !has_apart(side))
            .collect();
        let mut keep = keep.into_iter();
        ports.retain(|_| keep.next().unwrap_or(true));
    }

    /// The cheapest path from a start to a goal that obeys the rules. The
    /// path does not use a cell of `used`, except at a terminal.
    fn find(
        &self,
        starts: &[Terminal],
        goals: &[Terminal],
        used: &FastSet<(usize, usize)>,
    ) -> Option<Vec<(usize, usize)>> {
        if starts.is_empty() || goals.is_empty() {
            return None;
        }
        let cells = starts.iter().chain(goals).map(|t| t.cell);
        let (x0, x1) = cells
            .clone()
            .fold((usize::MAX, 0), |a, c| (a.0.min(c.0), a.1.max(c.0)));
        let (y0, y1) = cells.fold((usize::MAX, 0), |a, c| (a.0.min(c.1), a.1.max(c.1)));
        let size = self.statics.size;
        let full = Rect::new(0, 0, size.w, size.h);
        let windows = std::iter::successors(Some(FIRST_MARGIN), |&m| Some(m * 2))
            .map(|m| {
                let (wx, wy) = (x0.saturating_sub(m), y0.saturating_sub(m));
                let (wr, wb) = ((x1 + m + 1).min(size.w), (y1 + m + 1).min(size.h));
                Rect::new(wx, wy, wr - wx, wb - wy)
            })
            .scan(false, |done, w| {
                // The windows up to and with the full layout
                let last = *done;
                *done = w == full;
                (!last).then_some(w)
            });
        // The best path can hold a cell two times: it can pass a goal cell
        // along the side of the box, and come back to it. Then the search
        // removes that goal and runs again, for at most `GOAL_ROUNDS` rounds.
        // A path that holds another cell two times (the router turns two
        // times in one cell) fails in this window.
        for window in windows {
            let mut goals = goals.to_vec();
            // True while each search in this window has the result that a
            // larger window would give: then a larger window fails too.
            let mut settled = true;
            for _ in 0..GOAL_ROUNDS {
                let (path, done) = self.find_in(window, starts, &goals, used);
                settled &= done;
                let Some(path) = path else {
                    break;
                };
                let mut seen = path.clone();
                seen.sort_unstable();
                let twice: Vec<(usize, usize)> = seen
                    .windows(2)
                    .filter(|w| w[0] == w[1])
                    .map(|w| w[0])
                    .collect();
                if twice.is_empty() {
                    return Some(path);
                }
                let before = goals.len();
                goals.retain(|g| !twice.contains(&g.cell));
                if goals.len() == before {
                    break;
                }
            }
            if settled {
                return None;
            }
        }
        None
    }

    fn find_in(
        &self,
        window: Rect,
        starts: &[Terminal],
        goals: &[Terminal],
        used: &FastSet<(usize, usize)>,
    ) -> (Option<Vec<(usize, usize)>>, bool) {
        let fixed = self.statics.raster(window);
        // The terminals of each cell, and the start cells: an index, so that
        // a step does not scan all ports (a wide box has hundreds)
        let mut at: FastMap<(usize, usize), Vec<&Terminal>> = FastMap::default();
        for t in starts.iter().chain(goals) {
            at.entry(t.cell).or_default().push(t);
        }
        let start_cells: FastSet<(usize, usize)> = starts.iter().map(|t| t.cell).collect();
        let passable = |lx: usize, ly: usize, d: Dir| {
            let cell = (window.x + lx, window.y + ly);
            let kind = fixed[ly * window.w + lx];
            // A cell of the route so far is closed, except the start of this
            // search, which is the last cell of the route.
            if used.contains(&cell) && !start_cells.contains(&cell) {
                return Pass::Blocked;
            }
            let here: &[&Terminal] = at.get(&cell).map_or(&[], Vec::as_slice);
            let mut ends = here.iter().filter(|t| t.dir == d).peekable();
            if ends.peek().is_some() {
                // A step out of a start or into a goal: no crossing there.
                // One cell can be a start and a goal: a mark of either one
                // is in the cell.
                let mark = ends.find_map(|t| t.mark);
                return match self.rule(cell, kind, d, Some(mark)) {
                    Pass::Free => Pass::Free,
                    _ => Pass::Blocked,
                };
            }
            // A start cell allows only its own direction, so that the route
            // leaves it straight. A route can pass a goal cell.
            if start_cells.contains(&cell) {
                return Pass::Blocked;
            }
            self.rule(cell, fixed[ly * window.w + lx], d, None)
        };
        // The rules of a cell are the same through one search, and the
        // search asks for most cells many times: a table keeps each answer.
        // 0 is not known yet, 1 Free, 2 Blocked, 3 + k Cross(k).
        let known: Vec<std::cell::Cell<u8>> =
            vec![std::cell::Cell::new(0); window.w * window.h * 4];
        let passable = |lx: usize, ly: usize, d: Dir| {
            let slot = &known[(ly * window.w + lx) * 4 + d as usize];
            match slot.get() {
                0 => {
                    let pass = passable(lx, ly, d);
                    slot.set(match pass {
                        Pass::Free => 1,
                        Pass::Blocked => 2,
                        Pass::Cross(k) => u8::try_from(k + 3).unwrap_or(u8::MAX),
                    });
                    pass
                }
                1 => Pass::Free,
                2 => Pass::Blocked,
                k => Pass::Cross(u32::from(k) - 3),
            }
        };
        let local = |ts: &[Terminal]| -> Vec<Endpoint> {
            ts.iter()
                .filter(|t| window.contains_point(t.cell.0, t.cell.1))
                .map(|t| Endpoint {
                    x: t.cell.0 - window.x,
                    y: t.cell.1 - window.y,
                    dir: t.dir,
                    cost: 0,
                })
                .collect()
        };
        let ends = (&local(starts)[..], &local(goals)[..]);
        // A straight, L or Z path first; the search only if none is legal
        // The cheap path on free cells, then the search. A spent work
        // budget skips the search: then the cheap path may cross a line.
        let (path, touched) = match router::simple(window.w, window.h, ends, &passable, false) {
            Some(path) => (Some(path), false),
            None if router::spent() => (
                router::simple(window.w, window.h, ends, &passable, true),
                false,
            ),
            None => router::route_in(window.w, window.h, ends, &passable, true),
        };
        // The result is final (true) if the search did not meet the border
        // of the window. A failed search is also final if the states that
        // reach the goals do not meet it. A spent work budget stops each
        // search, so a larger window fails too.
        let Some(path) = path else {
            let closed = router::spent() || router::closed(window.w, window.h, ends.1, &passable);
            return (None, !touched || closed);
        };
        let path = path
            .into_iter()
            .map(|(x, y)| (x + window.x, y + window.y))
            .collect();
        (Some(path), !touched)
    }

    /// The rules of one cell for a step in direction `d`. `terminal` is
    /// `Some(mark)` at a terminal cell, with the mark that the cell holds.
    fn rule(
        &self,
        cell: (usize, usize),
        fixed: Fixed,
        d: Dir,
        terminal: Option<Option<CellMark>>,
    ) -> Pass {
        if beyond(self.wall, cell) {
            return Pass::Blocked;
        }
        let axis = Axis::of(d);
        let mut cross = match fixed {
            Fixed::Free => false,
            Fixed::Blocked => return Pass::Blocked,
            Fixed::CrossAcross if axis == Axis::Across => true,
            Fixed::CrossDown if axis == Axis::Down => true,
            Fixed::CrossAcross | Fixed::CrossDown => return Pass::Blocked,
        };
        let mark = terminal.flatten();
        let this = self.this();
        for c in self.grid.visits.get(&cell).into_iter().flatten() {
            let own = c.edges.binary_search(&self.edge).is_ok();
            if own && terminal.is_none() {
                // A lane cell of this edge: only as a terminal.
                return Pass::Blocked;
            }
            let others = c.edges.len() - usize::from(own);
            if others == 0 {
                continue;
            }
            // The shared-cells rule (R6) for each other edge of the class: the
            // same style, and the same target or the same source, not both.
            let same_from = c.others_from(this.from, self.edge, this.from);
            let shared = !c.alone
                && this.shares()
                && c.style == this.style.0
                && c.mark == mark
                && if c.to == this.to {
                    same_from == 0
                } else {
                    same_from == others
                };
            if shared {
                continue;
            }
            if terminal.is_none() && c.straight.is_some_and(|a| a != axis) {
                cross = true;
                continue;
            }
            return Pass::Blocked;
        }
        if cross {
            Pass::Cross(CROSS_COST)
        } else {
            Pass::Free
        }
    }
}

/// Add `path` to the route. The first cell of a path after the first one
/// is the last cell of the route already.
fn append(
    cells: &mut Vec<(usize, usize)>,
    used: &mut FastSet<(usize, usize)>,
    path: Vec<(usize, usize)>,
) {
    let skip = usize::from(!cells.is_empty());
    used.extend(path.iter().skip(skip).copied());
    cells.extend(path.into_iter().skip(skip));
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::testing::*;
    use super::super::{
        check, hidden_labels, layout, Direction, Graph, GroupId, Layout, MarkKind, Marks, Spacing,
        StyleClass,
    };
    use super::*;

    /// Review b4: the cheap path before the search crossed a line, where
    /// the search finds a path without a crossing. Two edges in opposite
    /// directions between nodes 0 and 1 (BT) crossed at one cell.
    #[test]
    fn a_cheap_path_does_not_cross_a_line() {
        use super::super::{Group, GroupFlow, Node, Sides, Span};
        let span = |end| Span { start: 1, end };
        let box_node = |w: usize, group: usize, beside| Node {
            size: Size::new(w, 5),
            group: Some(GroupId(group)),
            ports: Sides {
                top: span(w - 1),
                right: span(4),
                bottom: span(w - 1),
                left: span(4),
            },
            beside,
        };
        let group = |parent: Option<usize>, w, h| Group {
            parent: parent.map(GroupId),
            title: Size::new(w, h),
            flow: GroupFlow::Shared,
        };
        let edge = |from: usize, to: usize| Edge {
            from: End::Node(NodeId(from)),
            to: End::Node(NodeId(to)),
            labels: EdgeLabels {
                start: None,
                middle: None,
                end: None,
            },
            style: StyleClass(0),
            marks: Marks {
                start: None,
                end: Some(MarkKind(0)),
            },
            visible: true,
            alone: false,
        };
        let g = Graph {
            direction: Direction::BottomUp,
            nodes: vec![
                box_node(7, 2, None),
                box_node(8, 0, None),
                box_node(8, 0, Some((End::Group(GroupId(1)), Side::Top))),
            ],
            groups: vec![
                group(None, 2, 1),
                group(Some(0), 1, 1),
                group(None, 1, 2),
                group(Some(0), 3, 1),
                group(Some(0), 2, 1),
            ],
            edges: vec![edge(0, 1), edge(1, 0)],
            spacing: Spacing {
                node_gap: 4,
                rank_gap: 3,
                padding: 3,
            },
        };
        let out = layout(&g);
        let [Some(a), Some(b)] = &out.edges[..] else {
            panic!("two routes");
        };
        let b = b.cells.to_vec();
        let shared: Vec<_> = a.cells.iter().filter(|c| b.contains(c)).collect();
        assert!(shared.is_empty(), "the routes cross at {shared:?}");
    }

    /// The only path goes around a wide box, far beyond the first window
    /// (`FIRST_MARGIN`): the window doubles until it holds the path.
    #[test]
    fn a_path_beyond_the_first_window_is_found() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), node(5, 3, None), node(61, 3, None)],
            vec![],
            edges(&[(0, 1)]),
        );
        // Node 2 is a wall between nodes 0 and 1: the path goes around one
        // of its ends, about 28 cells away from the ports.
        let nodes = vec![
            Rect::new(28, 0, 5, 3),
            Rect::new(28, 8, 5, 3),
            Rect::new(0, 4, 61, 3),
        ];
        let (out, _) = super::super::layout_placed(&g, nodes, vec![], Size::new(61, 11));
        assert_eq!(out.violations, []);
        let route = out.edges[0].as_ref().expect("a route");
        let wall = out.nodes[2];
        let around = |&(x, _): &(usize, usize)| x < wall.x || x >= wall.right();
        assert!(route.cells.iter().any(|c| around(&c)), "{:?}", route.cells);
    }

    /// With a spent work budget the search does not run: an edge that
    /// needs a crossing then takes the cheap path with the crossing, not
    /// the fallback route.
    #[test]
    fn a_spent_budget_gives_a_cheap_path_with_a_crossing() {
        // Nodes 0 and 1 above, 2 and 3 below; the edges 0 -> 3 and 1 -> 2
        // cross.
        let mut g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 4],
            vec![],
            edges(&[(0, 3), (1, 2), (0, 2), (1, 3)]),
        );
        g.spacing.rank_gap = 5;
        let boxes = Boxes::new(&g, super::super::place(&g)).grown(MARGIN);
        let routed = {
            let _budget = router::Budget::new(0);
            route(&boxes, &g.edges)
        };
        assert_eq!(routed.stuck, []);
        let routes: Vec<&Route> = routed.routes.iter().flatten().collect();
        assert!(routes.iter().all(|r| !r.fallback));
        let crossed = routes.iter().enumerate().any(|(k, a)| {
            routes[k + 1..]
                .iter()
                .any(|b| a.cells.iter().any(|c| b.cells.to_vec().contains(&c)))
        });
        assert!(crossed);
    }

    fn edges(pairs: &[(usize, usize)]) -> Vec<Edge> {
        pairs.iter().map(|&(a, b)| edge(n(a), n(b))).collect()
    }

    /// Lay out `g` and check the rules
    fn good(g: &Graph) -> Layout {
        let out = layout(g);
        assert_eq!(out.violations, [], "the stage reports a failure");
        assert_eq!(check(g, &out), [], "{:?}", out.edges);
        assert_eq!(layout(g), out, "R7");
        out
    }

    fn cells(out: &Layout, e: usize) -> Vec<(usize, usize)> {
        out.edges[e].as_ref().unwrap().cells.to_vec()
    }

    fn inside(r: &Rect, cell: (usize, usize)) -> bool {
        r.contains_point(cell.0, cell.1)
    }

    #[test]
    fn a_chain_has_straight_routes_in_each_direction() {
        for direction in DIRECTIONS {
            let g = graph(
                direction,
                vec![node(5, 3, None); 3],
                vec![],
                edges(&[(0, 1), (1, 2)]),
            );
            let out = good(&g);
            for e in 0..2 {
                let c = cells(&out, e);
                let straight = c.iter().all(|p| p.0 == c[0].0) || c.iter().all(|p| p.1 == c[0].1);
                assert!(straight, "{direction:?} {c:?}");
            }
        }
    }

    #[test]
    fn r1_a_long_edge_goes_around_the_node_between() {
        // A -> B, B -> C, A -> C, C -> A
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 3],
            vec![],
            edges(&[(0, 1), (1, 2), (0, 2), (2, 0)]),
        );
        let out = good(&g);
        for e in [2, 3] {
            assert!(cells(&out, e).iter().all(|&c| !inside(&out.nodes[1], c)));
        }
    }

    #[test]
    fn r4_the_end_cells_touch_the_ports() {
        let mut g = graph(
            Direction::LeftRight,
            vec![node(7, 5, None); 2],
            vec![],
            edges(&[(0, 1)]),
        );
        g.nodes[1].ports.left = Span { start: 3, end: 4 };
        let out = good(&g);
        let c = cells(&out, 0);
        assert_eq!(c[c.len() - 1], (out.nodes[1].x - 1, out.nodes[1].y + 3));
    }

    #[test]
    fn r6_two_styles_from_one_node_do_not_share_a_trunk() {
        let mut list = edges(&[(0, 1), (0, 2)]);
        list[1].style = StyleClass(1);
        let g = graph(Direction::TopDown, vec![node(5, 3, None); 3], vec![], list);
        let out = good(&g);
        assert!(cells(&out, 0).iter().all(|c| !cells(&out, 1).contains(c)));
    }

    #[test]
    fn r6_a_start_arrow_is_not_shared() {
        // A <--> B and A --> C
        let mut list = edges(&[(0, 1), (0, 2)]);
        list[0].marks = Marks {
            start: Some(MarkKind(0)),
            end: Some(MarkKind(0)),
        };
        list[1].marks.end = Some(MarkKind(0));
        let g = graph(Direction::TopDown, vec![node(5, 3, None); 3], vec![], list);
        let out = good(&g);
        assert_ne!(cells(&out, 0)[0], cells(&out, 1)[0]);
    }

    #[test]
    fn r6_parallel_edges_stay_apart() {
        let g = graph(
            Direction::TopDown,
            vec![node(7, 3, None); 2],
            vec![],
            edges(&[(0, 1), (0, 1)]),
        );
        let out = good(&g);
        assert!(cells(&out, 0).iter().all(|c| !cells(&out, 1).contains(c)));
    }

    #[test]
    fn r6_routes_cross_straight() {
        // A -> D and B -> C, with A, B above C, D: the routes cross.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 4],
            vec![],
            edges(&[(0, 3), (1, 2), (0, 2), (1, 3)]),
        );
        good(&g);
    }

    #[test]
    fn many_edges_into_one_node_share_its_arrow() {
        let mut list = edges(&[(0, 4), (1, 4), (2, 4), (3, 4)]);
        for e in &mut list {
            e.marks.end = Some(MarkKind(0));
        }
        let g = graph(Direction::TopDown, vec![node(3, 3, None); 5], vec![], list);
        good(&g);
    }

    /// Plan item B16, trunk preference: two edges into one node with the
    /// same style and the same mark join one trunk and share one arrow, as
    /// the inheritance edges of a UML tree.
    #[test]
    fn edges_into_one_node_join_one_trunk() {
        let mut list = edges(&[(1, 0), (2, 0)]);
        for e in &mut list {
            e.marks.end = Some(MarkKind(0));
        }
        let g = graph(Direction::TopDown, vec![node(9, 3, None); 3], vec![], list);
        let out = good(&g);
        let end = |e: usize| *cells(&out, e).last().unwrap();
        assert_eq!(end(0), end(1), "{:?} {:?}", cells(&out, 0), cells(&out, 1));
    }

    /// Review of B16, item I1 (b16-labels.mmd): a line with a label never
    /// joins a trunk, so that its label stays with its own line.
    #[test]
    fn lines_with_labels_do_not_join_one_trunk() {
        for place in 0..3 {
            let mut list = edges(&[(1, 0), (2, 0)]);
            for e in &mut list {
                e.marks.end = Some(MarkKind(0));
                let label = Some(Size::new(3, 1));
                match place {
                    0 => e.labels.middle = label,
                    1 => e.labels.start = label,
                    _ => e.labels.end = label,
                }
            }
            let g = graph(Direction::TopDown, vec![node(9, 3, None); 3], vec![], list);
            let out = good(&g);
            let shared = cells(&out, 0)
                .iter()
                .filter(|c| cells(&out, 1).contains(c))
                .count();
            assert_eq!(
                shared,
                0,
                "{place}: {:?} {:?}",
                cells(&out, 0),
                cells(&out, 1)
            );
        }
    }

    /// As `edges_into_one_node_join_one_trunk`, with the mark at the
    /// start: a class diagram stores `Shape <|-- Circle` from the parent.
    #[test]
    fn edges_out_of_one_node_with_a_start_mark_join_one_trunk() {
        let mut list = edges(&[(0, 1), (0, 2)]);
        for e in &mut list {
            e.marks.start = Some(MarkKind(0));
        }
        let g = graph(Direction::TopDown, vec![node(9, 3, None); 3], vec![], list);
        let out = good(&g);
        assert_eq!(cells(&out, 0)[0], cells(&out, 1)[0]);
    }

    #[test]
    fn two_kinds_of_marks_do_not_share_a_cell() {
        // An inheritance and an association into one class: one style, two
        // kinds of marks.
        let mut list = edges(&[(0, 2), (1, 2)]);
        list[0].marks.end = Some(MarkKind(0));
        list[1].marks.end = Some(MarkKind(1));
        let g = graph(Direction::TopDown, vec![node(5, 3, None); 3], vec![], list);
        let out = good(&g);
        let last = |e: usize| *cells(&out, e).last().unwrap();
        assert_ne!(last(0), last(1));
    }

    #[test]
    fn a_self_loop_goes_around_a_corner() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None)],
            vec![],
            edges(&[(0, 0)]),
        );
        let out = good(&g);
        assert!(cells(&out, 0).len() > 2);
    }

    #[test]
    fn an_edge_to_a_group_stops_at_its_border() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), node(5, 3, Some(0))],
            vec![group(None, Size::new(3, 1))],
            vec![edge(n(0), End::Group(GroupId(0)))],
        );
        good(&g);
    }

    #[test]
    fn an_edge_from_a_member_to_its_group_ends_inside() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)), node(5, 3, Some(0))],
            vec![group(None, Size::new(3, 1))],
            vec![edge(n(0), End::Group(GroupId(0)))],
        );
        let out = good(&g);
        let c = cells(&out, 0);
        assert!(inside(&out.groups[0].rect, c[c.len() - 1]));
    }

    #[test]
    fn a_route_crosses_a_group_border_into_a_member() {
        let g = graph(
            Direction::LeftRight,
            vec![node(5, 3, None), node(5, 3, Some(0)), node(5, 3, Some(0))],
            vec![group(None, Size::new(5, 1))],
            edges(&[(0, 1), (1, 2), (0, 2)]),
        );
        good(&g);
    }

    /// With gaps of 0, an end cell of a route can be a cell of its own
    /// lane. The grid must record it as an end cell, so that no other route
    /// passes it unseen (found by a review of item B4).
    #[test]
    fn an_end_cell_in_a_lane_is_an_end_cell() {
        let g = Graph {
            direction: Direction::BottomUp,
            nodes: vec![
                node(6, 2, None),
                node(7, 2, None),
                node(7, 4, Some(3)),
                node(5, 3, Some(1)),
                node(4, 1, Some(4)),
                node(2, 1, Some(1)),
                node(4, 1, Some(2)),
                node(6, 1, None),
                node(1, 3, Some(3)),
            ],
            groups: vec![
                group(None, Size::new(4, 0)),
                group(None, Size::new(5, 0)),
                group(None, Size::new(0, 1)),
                group(Some(1), Size::new(4, 0)),
                group(Some(2), Size::new(2, 2)),
            ],
            edges: vec![
                edge(n(0), n(3)),
                edge(n(3), n(6)),
                edge(End::Group(GroupId(4)), End::Group(GroupId(0))),
                Edge {
                    visible: false,
                    ..edge(n(7), n(3))
                },
                edge(n(4), n(7)),
                edge(n(4), n(1)),
                edge(n(7), n(6)),
                Edge {
                    visible: false,
                    ..edge(n(1), n(3))
                },
            ],
            spacing: Spacing {
                node_gap: 0,
                rank_gap: 0,
                padding: 0,
            },
        };
        let out = layout(&g);
        let failed: Vec<Item> = out.violations.iter().map(|v| v.item).collect();
        for v in check(&g, &out) {
            let named = failed.contains(&v.item) || v.other.is_some_and(|o| failed.contains(&o));
            assert!(named, "{v:?}");
        }
    }

    /// A chain with an edge from each node to the node five ranks below:
    /// each lane keeps one column, so the width stays small and each edge
    /// has a route (found by a review of item B4). The rank gap is 2.
    #[test]
    fn a_chain_with_long_edges_keeps_each_lane_in_one_column() {
        let count = 300;
        let mut list: Vec<Edge> = (1..count).map(|i| edge(n(i - 1), n(i))).collect();
        list.extend((0..count - 5).map(|i| edge(n(i), n(i + 5))));
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); count],
            vec![],
            list,
        );
        let placed = super::super::place(&g);
        for lane in &placed.lanes {
            assert!(lane.iter().all(|r| r.x == lane[0].x), "{lane:?}");
        }
        assert!(placed.size.w < 40, "width {}", placed.size.w);
        assert_eq!(layout(&g).violations, []);
        // With an arrow at the end of each edge, the arrows of the chain and
        // of the lanes need one more row in each gap: the retry of item B5
        // grows the gap to that size.
        let mut g = g;
        g.edges
            .iter_mut()
            .for_each(|e| e.marks.end = Some(MarkKind(0)));
        // At rank gap 2, the arrows have no room in some gaps: the route
        // stage says where, so that the retry grows those gaps.
        let boxes = Boxes::new(&g, super::super::place(&g)).grown(MARGIN);
        let routed = route(&boxes, &g.edges);
        assert!(!routed.stuck.is_empty());
        for s in &routed.stuck {
            assert!(s.segment <= boxes.lanes[s.edge.0].len(), "{s:?}");
        }
        // The retry grows those gaps: each edge gets a route.
        let out = layout(&g);
        assert_eq!(out.violations, []);
        assert_eq!(check(&g, &out), []);
        g.spacing.rank_gap = 3;
        assert_eq!(layout(&g).violations, []);
    }

    #[test]
    fn occupied_cells_are_the_boxes_and_the_routes() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 2],
            vec![],
            edges(&[(0, 1)]),
        );
        let boxes = Boxes::new(&g, super::super::place(&g));
        let routed = route(&boxes, &g.edges);
        let route = &routed.routes[0].as_ref().unwrap().cells.to_vec();
        assert!(!routed.occupied.is_free((1, 1)));
        assert!(!routed.occupied.is_free(route[0]));
        assert!(routed.occupied.is_free((0, 3)));
    }

    #[test]
    fn the_borders_of_stacked_groups_are_not_free() {
        // Three groups in one column, one node in each, in a chain.
        let g = graph(
            Direction::TopDown,
            vec![
                node(5, 3, Some(0)),
                node(5, 3, Some(1)),
                node(5, 3, Some(2)),
            ],
            (0..3).map(|_| group(None, Size::new(0, 0))).collect(),
            edges(&[(0, 1), (1, 2)]),
        );
        let boxes = Boxes::new(&g, super::super::place(&g));
        let routed = route(&boxes, &g.edges);
        for b in &boxes.groups {
            let r = b.rect;
            assert!(!routed.occupied.is_free((r.x, r.y + 1)), "{r:?}");
            assert!(!routed.occupied.is_free((r.right() - 1, r.y + 1)), "{r:?}");
            assert!(!routed.occupied.is_free((r.x + 1, r.y)), "{r:?}");
            assert!(routed.occupied.is_free((r.x, r.bottom())), "{r:?}");
        }
    }

    #[test]
    fn an_invisible_edge_has_no_route() {
        let mut g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 2],
            vec![],
            edges(&[(0, 1)]),
        );
        g.edges[0].visible = false;
        let out = good(&g);
        assert_eq!(out.edges, [None]);
    }

    #[test]
    fn a_note_connector_is_short() {
        let mut list = edges(&[(1, 0)]);
        list[0].style = StyleClass(2);
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), note(5, 3, None, n(0), Side::Right)],
            vec![],
            list,
        );
        let out = good(&g);
        assert_eq!(cells(&out, 0).len(), 1);
    }

    #[test]
    fn the_margin_is_removed() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, None); 2],
            vec![],
            edges(&[(0, 1)]),
        );
        let out = good(&g);
        assert_eq!(out.nodes[0], Rect::new(0, 0, 5, 3));
        assert_eq!(out.size, Size::new(5, 8));
    }

    /// Random graphs with ports and gaps: each node has three ports on
    /// each side, each gap is at least one cell, and the edges have two
    /// styles and random marks. Some of these graphs need more room than
    /// the placement gives: item B5 adds the retry that grows the gaps.
    const ROOMY: Shape = Shape {
        min_side: 5,
        min_gap: 1,
        styles: 2,
        marks: true,
        end_marks: false,
        invisible: false,
        labels: false,
        alone: false,
        flows: false,
    };

    /// Plain random graphs: one style, an arrow at the end of each edge, and
    /// gaps of two cells
    const PLAIN: Shape = Shape {
        min_side: 5,
        min_gap: 2,
        styles: 1,
        marks: false,
        end_marks: true,
        invisible: false,
        labels: false,
        alone: false,
        flows: false,
    };

    /// Roomy graphs with random labels
    const LABELLED: Shape = Shape {
        labels: true,
        ..ROOMY
    };

    /// A crowded random graph gives a real footnote: the label stage puts
    /// the marker `[n]` beside the route, on cells that no box or other
    /// label takes, and the text goes to the list below the drawing.
    #[test]
    fn a_crowded_graph_gives_a_real_footnote() {
        use super::super::{label_texts, with_footnotes, EdgeLabels};
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;
        let mut runner = TestRunner::deterministic();
        let (g, out, note) = (0..200)
            .find_map(|_| {
                let g = graphs_with(LABELLED)
                    .new_tree(&mut runner)
                    .unwrap()
                    .current();
                let out = layout(&g);
                let note = out.fallbacks.iter().find(|f| f.note.is_some()).copied()?;
                Some((g, out, note))
            })
            .expect("a footnote in 200 crowded graphs");
        let n = note.note.unwrap();
        let route = out.edges[note.edge.0].as_ref().unwrap();
        let mut labels = route.labels;
        let rect = labels.at_mut(note.place).expect("a marker rectangle");
        // The marker cell holds `[n]` and touches no box and no other label.
        assert_eq!(rect.w, n.to_string().len() + 2);
        assert_eq!(super::super::hidden_labels(&g, &out), 0);
        let texts: Vec<EdgeLabels<String>> = g
            .edges
            .iter()
            .map(|e| EdgeLabels {
                start: e.labels.start.map(|_| "s".to_string()),
                middle: e.labels.middle.map(|_| "m".to_string()),
                end: e.labels.end.map(|_| "e".to_string()),
            })
            .collect();
        let placed = label_texts(&out, &texts, 0);
        let marker = format!("[{n}]");
        assert!(placed.texts[note.edge.0].contains(&(marker.clone(), rect.x, rect.y)));
        let drawing = with_footnotes(String::new(), &placed.footnotes);
        assert!(
            drawing
                .lines()
                .any(|l| l.starts_with(&format!("{marker} "))),
            "{drawing}"
        );
    }

    /// Ten copies of a crowded graph with a footnote, each in a group with
    /// its own layout: the parts are laid out alone, and the markers count
    /// past 9. Each marker has the width of its final number.
    #[test]
    fn the_markers_of_own_parts_have_their_final_width() {
        use super::super::{GroupFlow, Node, NodeId};
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;
        let mut runner = TestRunner::deterministic();
        let g = (0..200)
            .find_map(|_| {
                let g = graphs_with(LABELLED)
                    .new_tree(&mut runner)
                    .unwrap()
                    .current();
                let notes = layout(&g)
                    .fallbacks
                    .iter()
                    .filter(|f| f.note.is_some())
                    .count();
                (notes > 0).then_some(g)
            })
            .expect("a footnote in 200 crowded graphs");
        let mut all = Graph {
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: Vec::new(),
            ..g.clone()
        };
        for _ in 0..10 {
            let (nodes, groups) = (all.nodes.len(), all.groups.len());
            let wrapper = GroupId(groups);
            all.groups.push(super::super::Group {
                parent: None,
                title: Size::default(),
                flow: GroupFlow::Own(g.direction),
            });
            let shift_end = |end: End| match end {
                End::Node(v) => End::Node(NodeId(v.0 + nodes)),
                End::Group(h) => End::Group(GroupId(h.0 + groups + 1)),
            };
            all.groups
                .extend(g.groups.iter().map(|h| super::super::Group {
                    parent: Some(h.parent.map_or(wrapper, |p| GroupId(p.0 + groups + 1))),
                    ..*h
                }));
            all.nodes.extend(g.nodes.iter().map(|n| Node {
                group: Some(n.group.map_or(wrapper, |h| GroupId(h.0 + groups + 1))),
                beside: n.beside.map(|(t, side)| (shift_end(t), side)),
                ..n.clone()
            }));
            all.edges.extend(g.edges.iter().map(|e| Edge {
                from: shift_end(e.from),
                to: shift_end(e.to),
                ..e.clone()
            }));
        }
        let out = layout(&all);
        let mut numbers: Vec<usize> = Vec::new();
        for f in &out.fallbacks {
            let Some(n) = f.note else { continue };
            let mut labels = out.edges[f.edge.0].as_ref().unwrap().labels;
            let rect = labels.at_mut(f.place).expect("a marker rectangle");
            assert_eq!(rect.w, n.to_string().len() + 2, "marker [{n}]");
            numbers.push(n);
        }
        numbers.sort_unstable();
        assert!(numbers.len() >= 10, "{numbers:?}");
        assert_eq!(numbers, (1..=numbers.len()).collect::<Vec<_>>());
    }

    /// Review b4, item I1 (b12-foot.mmd): two groups, each with one node
    /// and six self loops with long labels, and an edge between the nodes.
    /// The loops and their labels stay inside their group.
    #[test]
    fn self_loops_in_a_group_stay_inside_it() {
        let mut list = Vec::new();
        for v in 0..2 {
            for _ in 0..6 {
                let mut e = edge(n(v), n(v));
                e.labels.middle = Some(Size::new(22, 1));
                list.push(e);
            }
        }
        list.push(edge(n(0), n(1)));
        let g = graph(
            Direction::LeftRight,
            vec![node(7, 5, Some(0)), node(7, 5, Some(1))],
            vec![group(None, Size::new(4, 1)), group(None, Size::new(4, 1))],
            list,
        );
        let out = layout(&g);
        let outside: Vec<_> = check(&g, &out)
            .into_iter()
            .filter(|v| v.rule == super::super::Rule::LeavesGroup)
            .collect();
        assert_eq!(outside, []);
    }

    /// Review b4, B12 fixes round 2, item I1 (b12f2-foot2.mmd): a node with
    /// six labelled self loops in a group, and a line to a node outside.
    /// The failures inside the group grow the room inside the group, not
    /// the rank gap outside it: no more failures than without the group
    /// (b12f2-foot3.mmd), and no larger gap to the outside node.
    #[test]
    fn loops_in_a_group_grow_the_group_not_the_gap() {
        let make = |grouped: bool| {
            let mut list = Vec::new();
            for _ in 0..6 {
                let mut e = edge(n(0), n(0));
                e.labels.middle = Some(Size::new(22, 1));
                list.push(e);
            }
            list.push(edge(n(0), n(1)));
            let group_of = grouped.then_some(0);
            graph(
                Direction::LeftRight,
                vec![node(7, 5, group_of), node(5, 3, None)],
                if grouped {
                    vec![group(None, Size::new(4, 1))]
                } else {
                    vec![]
                },
                list,
            )
        };
        let (plain, grouped) = (make(false), make(true));
        let (a, b) = (layout(&plain), layout(&grouped));
        let fails = |out: &Layout| out.violations.len();
        // One more: the line to the outside node shares no trunk with a
        // labelled loop (review of B16, item I1), and the group has less
        // room for the labels than the plain layout.
        assert!(
            fails(&b) <= fails(&a) + 1,
            "{:?} > {:?}",
            b.violations,
            a.violations
        );
        let gap_plain = a.nodes[1].x - a.nodes[0].right();
        let gap_grouped = b.nodes[1].x - b.groups[0].rect.right();
        assert!(gap_grouped <= gap_plain, "gap {gap_grouped} > {gap_plain}");
    }

    /// Review of the B12 fixes, item 1 (b12-foot.mmd): the group grows by
    /// the size of a label without room, so each loop gets a route, and
    /// at most 6 of the 12 labels are footnotes, as before R8.
    #[test]
    fn a_group_grows_for_the_labels_of_its_loops() {
        let mut list = Vec::new();
        for v in 0..2 {
            for _ in 0..6 {
                let mut e = edge(n(v), n(v));
                e.labels.middle = Some(Size::new(22, 1));
                list.push(e);
            }
        }
        list.push(edge(n(0), n(1)));
        let g = graph(
            Direction::LeftRight,
            vec![node(7, 5, Some(0)), node(7, 5, Some(1))],
            vec![group(None, Size::new(4, 1)), group(None, Size::new(4, 1))],
            list,
        );
        let out = layout(&g);
        let paths = out
            .violations
            .iter()
            .filter(|v| v.rule == super::super::Rule::Path)
            .count();
        let notes = out.fallbacks.iter().filter(|f| f.note.is_some()).count();
        assert_eq!(paths, 0, "{:?}", out.violations);
        assert!(notes <= 6, "{notes} footnotes");
    }

    /// Review b4, B12 fixes round 2, minor 2: a fallback route that leaves
    /// the group of its edge has the reason that it leaves the group.
    #[test]
    fn a_fallback_that_leaves_its_group_says_so() {
        use super::super::{label_texts, problems, Rule};
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;
        let mut runner = TestRunner::deterministic();
        let strategy = graphs_with(Shape {
            flows: true,
            ..Shape::ANY
        });
        let (g, out, e) = (0..3000)
            .find_map(|_| {
                let g = strategy.new_tree(&mut runner).unwrap().current();
                let out = layout(&g);
                let v = out
                    .violations
                    .iter()
                    .find(|v| v.rule == Rule::LeavesGroup)?;
                let Item::Edge(e) = v.item else { return None };
                Some((g, out, e))
            })
            .expect("a fallback that leaves its group in 3000 graphs");
        let texts = vec![EdgeLabels::default(); g.edges.len()];
        let placed = label_texts(&out, &texts, 0);
        let reasons: Vec<String> = problems(&out, &placed, |item| format!("{item:?}"))
            .into_iter()
            .filter(|(part, _)| *part == format!("{:?}", Item::Edge(e)))
            .map(|(_, reason)| reason)
            .collect();
        assert!(
            reasons.iter().any(|r| r.contains("leaves the group")),
            "{reasons:?}"
        );
        assert!(
            !reasons.iter().any(|r| r.contains("can cross other parts")),
            "{reasons:?}"
        );
    }

    /// Four edges from one node with one style share a trunk, unless they
    /// are alone
    #[test]
    fn edges_that_are_alone_share_no_cell() {
        let edges = |alone: bool| -> Vec<Edge> {
            (1..5)
                .map(|t| Edge {
                    alone,
                    ..edge(n(0), n(t))
                })
                .collect()
        };
        let shared = |alone: bool, w: usize| {
            let g = graph(
                Direction::TopDown,
                vec![node(w, 3, None); 5],
                vec![],
                edges(alone),
            );
            let out = layout(&g);
            let routes: Vec<&Route> = out.edges.iter().flatten().collect();
            routes.iter().enumerate().any(|(k, a)| {
                routes[k + 1..]
                    .iter()
                    .any(|b| a.cells.iter().any(|c| b.cells.to_vec().contains(&c)))
            })
        };
        // Three ports on a side: four edges share them.
        assert!(shared(false, 5));
        // Alone edges need a port each, and then they need no crossing.
        assert!(!shared(true, 13));
    }

    /// A random graph of the B7 review hid labels: no label is hidden.
    #[test]
    fn a_crowded_random_graph_hides_no_label() {
        use super::super::{Group, GroupFlow, GroupId, MarkKind, Node, Span};
        let g = Graph {
            direction: Direction::LeftRight,
            nodes: vec![
                Node {
                    size: Size { w: 8, h: 5 },
                    group: Some(GroupId(1)),
                    ports: Sides {
                        top: Span { start: 1, end: 7 },
                        right: Span { start: 1, end: 4 },
                        bottom: Span { start: 1, end: 7 },
                        left: Span { start: 1, end: 4 },
                    },
                    beside: None,
                },
                Node {
                    size: Size { w: 7, h: 5 },
                    group: Some(GroupId(2)),
                    ports: Sides {
                        top: Span { start: 1, end: 6 },
                        right: Span { start: 1, end: 4 },
                        bottom: Span { start: 1, end: 6 },
                        left: Span { start: 1, end: 4 },
                    },
                    beside: None,
                },
                Node {
                    size: Size { w: 6, h: 5 },
                    group: Some(GroupId(2)),
                    ports: Sides {
                        top: Span { start: 1, end: 5 },
                        right: Span { start: 1, end: 4 },
                        bottom: Span { start: 1, end: 5 },
                        left: Span { start: 1, end: 4 },
                    },
                    beside: None,
                },
                Node {
                    size: Size { w: 6, h: 5 },
                    group: Some(GroupId(0)),
                    ports: Sides {
                        top: Span { start: 1, end: 5 },
                        right: Span { start: 1, end: 4 },
                        bottom: Span { start: 1, end: 5 },
                        left: Span { start: 1, end: 4 },
                    },
                    beside: Some((End::Node(NodeId(0)), Side::Right)),
                },
            ],
            groups: vec![
                Group {
                    parent: None,
                    title: Size { w: 5, h: 2 },
                    flow: GroupFlow::Shared,
                },
                Group {
                    parent: None,
                    title: Size { w: 4, h: 1 },
                    flow: GroupFlow::Shared,
                },
                Group {
                    parent: Some(GroupId(0)),
                    title: Size { w: 3, h: 0 },
                    flow: GroupFlow::Shared,
                },
                Group {
                    parent: Some(GroupId(0)),
                    title: Size { w: 4, h: 2 },
                    flow: GroupFlow::Shared,
                },
            ],
            edges: vec![
                Edge {
                    from: End::Node(NodeId(3)),
                    to: End::Node(NodeId(3)),
                    labels: EdgeLabels {
                        start: Some(Size { w: 5, h: 1 }),
                        middle: None,
                        end: None,
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: None,
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(0)),
                    to: End::Node(NodeId(2)),
                    labels: EdgeLabels {
                        start: None,
                        middle: Some(Size { w: 1, h: 2 }),
                        end: None,
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: None,
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(2)),
                    to: End::Node(NodeId(3)),
                    labels: EdgeLabels {
                        start: Some(Size { w: 5, h: 2 }),
                        middle: None,
                        end: Some(Size { w: 4, h: 1 }),
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: None,
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(0)),
                    to: End::Node(NodeId(1)),
                    labels: EdgeLabels {
                        start: None,
                        middle: None,
                        end: None,
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: Some(MarkKind(0)),
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(2)),
                    to: End::Node(NodeId(0)),
                    labels: EdgeLabels {
                        start: Some(Size { w: 5, h: 2 }),
                        middle: None,
                        end: Some(Size { w: 5, h: 1 }),
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: Some(MarkKind(0)),
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(0)),
                    to: End::Node(NodeId(1)),
                    labels: EdgeLabels {
                        start: None,
                        middle: Some(Size { w: 3, h: 2 }),
                        end: None,
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: None,
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(0)),
                    to: End::Node(NodeId(0)),
                    labels: EdgeLabels {
                        start: None,
                        middle: None,
                        end: None,
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: None,
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(1)),
                    to: End::Node(NodeId(1)),
                    labels: EdgeLabels {
                        start: Some(Size { w: 1, h: 1 }),
                        middle: None,
                        end: None,
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: Some(MarkKind(0)),
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(2)),
                    to: End::Node(NodeId(3)),
                    labels: EdgeLabels {
                        start: None,
                        middle: Some(Size { w: 5, h: 1 }),
                        end: Some(Size { w: 3, h: 2 }),
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: None,
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(1)),
                    to: End::Node(NodeId(1)),
                    labels: EdgeLabels {
                        start: Some(Size { w: 1, h: 2 }),
                        middle: Some(Size { w: 4, h: 1 }),
                        end: None,
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: None,
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(1)),
                    to: End::Node(NodeId(2)),
                    labels: EdgeLabels {
                        start: None,
                        middle: None,
                        end: None,
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: None,
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(0)),
                    to: End::Node(NodeId(0)),
                    labels: EdgeLabels {
                        start: None,
                        middle: Some(Size { w: 1, h: 2 }),
                        end: Some(Size { w: 4, h: 1 }),
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: Some(MarkKind(0)),
                        end: None,
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Group(GroupId(3)),
                    to: End::Group(GroupId(0)),
                    labels: EdgeLabels {
                        start: None,
                        middle: None,
                        end: None,
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: None,
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
                Edge {
                    from: End::Node(NodeId(0)),
                    to: End::Node(NodeId(2)),
                    labels: EdgeLabels {
                        start: Some(Size { w: 5, h: 1 }),
                        middle: None,
                        end: Some(Size { w: 3, h: 1 }),
                    },
                    style: StyleClass(1),
                    marks: Marks {
                        start: Some(MarkKind(0)),
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                },
            ],
            spacing: Spacing {
                node_gap: 1,
                rank_gap: 1,
                padding: 2,
            },
        };
        assert_eq!(hidden_labels(&g, &layout(&g)), 0);
    }

    /// The fallback search of item B7 was slow: a chain of 4000 nodes
    /// with 60 self loops on node 0 took 42 s
    #[test]
    fn many_fallback_routes_are_fast() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let cases = [(1000, 0), (1000, 30), (2000, 30), (4000, 30), (4000, 60)];
            let times: Vec<_> = cases
                .iter()
                .map(|&(count, loops)| {
                    let mut list: Vec<Edge> = (1..count).map(|i| edge(n(i - 1), n(i))).collect();
                    list.extend((0..loops).map(|_| edge(n(0), n(0))));
                    let g = graph(
                        Direction::TopDown,
                        vec![node(5, 3, None); count],
                        vec![],
                        list,
                    );
                    let t = std::time::Instant::now();
                    let out = layout(&g);
                    let routes = out.edges.iter().flatten();
                    let inside = routes
                        .flat_map(|r| r.cells.iter())
                        .any(|(x, y)| out.nodes.iter().any(|b| b.contains_point(x, y)));
                    assert!(!inside, "{count} nodes, {loops} loops");
                    (count, loops, t.elapsed())
                })
                .collect();
            let _ = done.send(times);
        });
        let times = wait
            .recv_timeout(std::time::Duration::from_secs(120))
            .expect("the chains take less than 120 s");
        eprintln!("fallback times {times:?}");
    }

    /// Each of 100 plain random graphs with a fixed seed has a legal route
    /// for each edge, after the retry (the route stage alone left 2).
    #[test]
    fn each_plain_graph_has_a_route_for_each_edge() {
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;
        let mut runner = TestRunner::deterministic();
        let failed = (0..100)
            .filter(|_| {
                let g = graphs_with(PLAIN).new_tree(&mut runner).unwrap().current();
                let out = layout(&g);
                assert_eq!(check(&g, &out).is_empty(), out.violations.is_empty());
                !out.violations.is_empty()
            })
            .count();
        assert_eq!(failed, 0, "plain graphs with a failed edge");
    }

    /// True if a path of free cells (in the layout, in no box) joins a
    /// cell beside the box of `from` to a cell beside the box of `to`. If
    /// not, no route can join them without entering a box: for example a
    /// note between other boxes with no gap, or a node in a pocket of
    /// boxes.
    fn reachable(out: &Layout, from: End, to: End) -> bool {
        // The flood runs in the layout with MARGIN free rings around it:
        // the route stage has that room, and the trim takes it away when
        // no route uses it. A cell is free if no box and no group title
        // holds it.
        let m = MARGIN;
        let shift = |r: Rect| Rect::new(r.x + m, r.y + m, r.w, r.h);
        let rect = |end: End| match end {
            End::Node(v) => shift(out.nodes[v.0]),
            End::Group(g) => shift(out.groups[g.0].rect),
        };
        let (w, h) = (out.size.w + 2 * m, out.size.h + 2 * m);
        let blocks: Vec<Rect> = out
            .nodes
            .iter()
            .copied()
            .chain(out.groups.iter().map(|b| b.title))
            .map(shift)
            .collect();
        let free =
            |x: usize, y: usize| x < w && y < h && !blocks.iter().any(|b| b.contains_point(x, y));
        let ring = |r: Rect| {
            let mut cells = Vec::new();
            for x in r.x..r.right() {
                cells.push((x, r.y.wrapping_sub(1)));
                cells.push((x, r.bottom()));
            }
            for y in r.y..r.bottom() {
                cells.push((r.x.wrapping_sub(1), y));
                cells.push((r.right(), y));
            }
            cells
        };
        let goals = ring(rect(to));
        let mut seen = vec![false; w * h];
        let mut stack: Vec<(usize, usize)> = ring(rect(from))
            .into_iter()
            .filter(|&(x, y)| free(x, y))
            .collect();
        while let Some((x, y)) = stack.pop() {
            if std::mem::replace(&mut seen[y * w + x], true) {
                continue;
            }
            if goals.contains(&(x, y)) {
                return true;
            }
            let next = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            stack.extend(next.into_iter().filter(|&(x, y)| free(x, y)));
        }
        false
    }

    /// Review b4, B12 fixes round 3, item I2: a box in the outer row of
    /// a trimmed layout can reach the outside through the margin around
    /// the layout. N (top row) has notes on its left, its right and below
    /// it, with no gaps: its only free side is the top, outside the
    /// trimmed layout. X stands below.
    #[test]
    fn reachable_sees_the_margin_around_the_layout() {
        let g = graph(
            Direction::TopDown,
            vec![
                node(5, 3, None),
                node(5, 3, None),
                note(3, 3, None, n(0), Side::Left),
                note(3, 3, None, n(0), Side::Right),
                note(5, 3, None, n(0), Side::Bottom),
            ],
            vec![],
            edges(&[(0, 1)]),
        );
        let out = Layout {
            size: Size::new(11, 9),
            nodes: vec![
                Rect::new(3, 0, 5, 3),
                Rect::new(3, 6, 5, 3),
                Rect::new(0, 0, 3, 3),
                Rect::new(8, 0, 3, 3),
                Rect::new(3, 3, 5, 3),
            ],
            groups: Vec::new(),
            edges: vec![None; g.edges.len()],
            violations: Vec::new(),
            fallbacks: Vec::new(),
        };
        assert!(reachable(&out, n(0), n(1)));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        /// Review b4, item I2: the same rules with nested groups of the
        /// three flows (Shared, Own with a random direction, Row), so that
        /// the layout of `own.rs` meets random graphs too
        #[test]
        fn each_broken_rule_with_group_flows_names_a_reported_edge(
            g in prop_oneof![
                graphs_with(Shape { flows: true, ..Shape::ANY }),
                graphs_with(Shape { flows: true, ..LABELLED }),
                graphs_with(Shape { flows: true, ..ROOMY }),
            ]
        ) {
            let out = layout(&g);
            let failed: Vec<Item> = out.violations.iter().map(|v| v.item).collect();
            for v in check(&g, &out) {
                let named = failed.contains(&v.item) || v.other.is_some_and(|o| failed.contains(&o));
                prop_assert!(named, "{:?}", v);
            }
            prop_assert_eq!(hidden_labels(&g, &out), 0);
            for (e, r) in out.edges.iter().enumerate() {
                let Some(r) = r else { continue };
                let inside = r.cells.iter().any(|(x, y)| out.nodes.iter().any(|n| n.contains_point(x, y)));
                let edge = &g.edges[e];
                prop_assert!(!inside || !reachable(&out, edge.from, edge.to), "fallback {} {:?}", r.fallback, r.cells);
            }
            prop_assert_eq!(layout(&g), out);
        }

        /// The stage reports each edge that it cannot route: each broken
        /// rule names such an edge. The graphs come from two families:
        /// roomy graphs, and any graph (gaps of 0, nodes without ports,
        /// invisible edges). The second call gives the same layout (R7).
        #[test]
        fn each_broken_rule_names_a_reported_edge(
            g in prop_oneof![
                graphs_with(ROOMY),
                graphs_with(Shape::ANY),
                graphs_with(LABELLED),
                graphs_with(Shape { alone: true, ..LABELLED }),
            ]
        ) {
            let out = layout(&g);
            let failed: Vec<Item> = out.violations.iter().map(|v| v.item).collect();
            for v in check(&g, &out) {
                let named = failed.contains(&v.item) || v.other.is_some_and(|o| failed.contains(&o));
                prop_assert!(named, "{:?}", v);
            }
            // Each label gets a rectangle that the reader can see.
            prop_assert_eq!(hidden_labels(&g, &out), 0);
            // No route, not even a fallback, enters a box.
            for (e, r) in out.edges.iter().enumerate() {
                let Some(r) = r else { continue };
                let inside = r.cells.iter().any(|(x, y)| out.nodes.iter().any(|n| n.contains_point(x, y)));
                let edge = &g.edges[e];
                prop_assert!(!inside || !reachable(&out, edge.from, edge.to), "fallback {} {:?}", r.fallback, r.cells);
            }
            prop_assert_eq!(layout(&g), out);
        }
    }
}
