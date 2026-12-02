//! The route stage: a path of cells for each visible edge.
//!
//! [`layout`] runs the placement, adds a margin of [`MARGIN`] cells for the
//! routes that go around the outside, routes each edge, and removes the
//! margin that no route uses.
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

use std::collections::{HashMap, HashSet};

use super::router::{self, Dir, Endpoint, Pass};
use super::{
    place, Direction, Edge, EdgeId, EdgeLabels, End, Graph, Item, Layout, Placement, Rect, Route,
    Rule, Side, Size, Span, Violation,
};

/// The empty cells around the placement, for routes that go around
pub(crate) const MARGIN: usize = 2;

/// The extra cost of a step that crosses a border or another route
const CROSS_COST: u32 = 4;

/// The margins of the search windows around the terminals. The last
/// window limits the cost of an edge without a route: a search of the full
/// layout costs time in proportion to its area.
const WINDOWS: [usize; 3] = [3, 12, 48];

/// The most rounds in one window that remove a goal (see `Search::find`)
const GOAL_ROUNDS: usize = 4;

/// Place and route `graph`.
pub(crate) fn layout(graph: &Graph) -> Layout {
    let placed = grown(place(graph), MARGIN);
    let (edges, violations) = route(graph, &placed);
    trimmed(Layout {
        size: placed.size,
        nodes: placed.nodes,
        groups: placed.groups,
        edges,
        violations,
    })
}

/// Route each visible edge between the boxes of `placed`.
///
/// The result has one entry for each edge: `None` for an invisible edge.
/// An edge that the stage cannot route gets a direct route, which can
/// break the rules, and a `Violation`.
pub(crate) fn route(graph: &Graph, placed: &Placement) -> (Vec<Option<Route>>, Vec<Violation>) {
    let statics = Statics::new(placed);
    let mut grid = Grid {
        visits: HashMap::new(),
    };
    let runs: Vec<Vec<Run>> = graph
        .edges
        .iter()
        .enumerate()
        .map(|(e, edge)| lane_runs(placed, graph.direction, edge, &placed.lanes[e]))
        .collect();
    for (e, edge) in graph.edges.iter().enumerate() {
        if edge.visible {
            for run in &runs[e] {
                grid.add_run(graph, e, run);
            }
        }
    }

    let mut routes = Vec::with_capacity(graph.edges.len());
    let mut violations = Vec::new();
    for (e, edge) in graph.edges.iter().enumerate() {
        if !edge.visible {
            routes.push(None);
            continue;
        }
        let search = Search {
            graph,
            placed,
            statics: &statics,
            grid: &grid,
            edge: e,
        };
        let cells = search.edge_cells(&runs[e]).unwrap_or_else(|| {
            violations.push(Violation {
                rule: Rule::Path,
                item: Item::Edge(EdgeId(e)),
                other: None,
            });
            search.direct()
        });
        grid.add_route(graph, e, &cells, &runs[e]);
        routes.push(Some(Route {
            cells,
            labels: EdgeLabels::default(),
            reversed: placed.reversed[e],
        }));
    }
    (routes, violations)
}

/// The direction of a route through a cell where it does not turn
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Across,
    Down,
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
    /// `None` at an end cell or a corner
    straight: Option<Axis>,
    /// The end that the mark in this cell points to
    mark: Option<End>,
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
struct Grid {
    visits: HashMap<(usize, usize), Vec<Class>>,
}

impl Grid {
    fn add(
        &mut self,
        cell: (usize, usize),
        e: usize,
        edge: &Edge,
        straight: Option<Axis>,
        mark: Option<End>,
    ) {
        let classes = self.visits.entry(cell).or_default();
        let same = |c: &&mut Class| {
            (c.to, c.style, c.straight, c.mark) == (edge.to, edge.style.0, straight, mark)
        };
        let class = match classes.iter_mut().position(|c| same(&c)) {
            Some(k) => &mut classes[k],
            None => {
                classes.push(Class {
                    to: edge.to,
                    style: edge.style.0,
                    straight,
                    mark,
                    edges: Vec::new(),
                    froms: Vec::new(),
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

    fn add_run(&mut self, graph: &Graph, e: usize, run: &Run) {
        for &cell in &run.cells {
            self.add(cell, e, &graph.edges[e], Some(Axis::of(run.dir)), None);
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
    fn add_route(&mut self, graph: &Graph, e: usize, cells: &[(usize, usize)], runs: &[Run]) {
        let edge = &graph.edges[e];
        let lane: HashMap<(usize, usize), Axis> = runs
            .iter()
            .flat_map(|r| r.cells.iter().map(move |&c| (c, Axis::of(r.dir))))
            .collect();
        let last = cells.len() - 1;
        for (k, &cell) in cells.iter().enumerate() {
            let straight = match (k.checked_sub(1).map(|p| cells[p]), cells.get(k + 1)) {
                (Some(p), Some(n)) if p.1 == cell.1 && n.1 == cell.1 => Some(Axis::Across),
                (Some(p), Some(n)) if p.0 == cell.0 && n.0 == cell.0 => Some(Axis::Down),
                _ => None,
            };
            let mark = if k == 0 && edge.marks.start {
                Some(edge.from)
            } else if k == last && edge.marks.end {
                Some(edge.to)
            } else {
                None
            };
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

/// The lane rectangles of an edge as runs. The ranks give the axis of a
/// run: down in TB and BT, across in LR and RL. The box or the lane before
/// the run gives its direction on that axis.
fn lane_runs(placed: &Placement, direction: Direction, edge: &Edge, lanes: &[Rect]) -> Vec<Run> {
    let down = matches!(direction, Direction::TopDown | Direction::BottomUp);
    let mut before = end_rect(placed, edge.from);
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

fn end_rect(placed: &Placement, end: End) -> Rect {
    match end {
        End::Node(v) => placed.nodes[v.0],
        End::Group(g) => placed.groups[g.0].rect,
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
struct Statics {
    size: Size,
    /// Nodes, titles and corners, sorted by x
    blocks: Vec<Rect>,
    widest: usize,
    /// Vertical lines `(x, rows)`, sorted by x
    columns: Vec<(usize, usize, usize)>,
    /// Horizontal lines `(y, columns)`, sorted by y
    rows: Vec<(usize, usize, usize)>,
}

impl Statics {
    fn new(placed: &Placement) -> Self {
        let mut blocks: Vec<Rect> = placed.nodes.clone();
        let mut columns = Vec::new();
        let mut rows = Vec::new();
        for b in &placed.groups {
            let r = b.rect;
            if r.w == 0 || r.h == 0 {
                continue;
            }
            blocks.push(b.title);
            for (x, y) in [
                (r.x, r.y),
                (r.right() - 1, r.y),
                (r.x, r.bottom() - 1),
                (r.right() - 1, r.bottom() - 1),
            ] {
                blocks.push(Rect::new(x, y, 1, 1));
            }
            let inner_rows = (r.y + 1, r.bottom().saturating_sub(1));
            for x in [r.x, r.right() - 1]
                .into_iter()
                .chain(b.dividers.iter().copied())
            {
                columns.push((x, inner_rows.0, inner_rows.1));
            }
            for y in [r.y, r.bottom() - 1] {
                rows.push((y, r.x + 1, r.right().saturating_sub(1)));
            }
        }
        blocks.sort_by_key(|r| (r.x, r.y));
        columns.sort_unstable();
        rows.sort_unstable();
        Self {
            size: placed.size,
            widest: blocks.iter().map(|r| r.w).max().unwrap_or(0),
            blocks,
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
        let lo = self.columns.partition_point(|c| c.0 < window.x);
        for &(x, y0, y1) in self.columns[lo..]
            .iter()
            .take_while(|c| c.0 < window.right())
        {
            paint(x, x + 1, y0, y1, Fixed::CrossAcross);
        }
        let lo = self.rows.partition_point(|r| r.0 < window.y);
        for &(y, x0, x1) in self.rows[lo..].iter().take_while(|r| r.0 < window.bottom()) {
            paint(x0, x1, y, y + 1, Fixed::CrossDown);
        }
        let first = window.x.saturating_sub(self.widest);
        let lo = self.blocks.partition_point(|r| r.x < first);
        for r in self.blocks[lo..]
            .iter()
            .take_while(|r| r.x < window.right())
        {
            paint(r.x, r.right(), r.y, r.bottom(), Fixed::Blocked);
        }
        out
    }
}

/// A cell where a search starts or ends, with the directions that it
/// allows: the direction that leaves a start, or that enters a goal
#[derive(Debug, Clone)]
struct Terminal {
    cell: (usize, usize),
    dirs: Vec<Dir>,
    /// The end whose mark the cell holds
    mark: Option<End>,
    /// The side of the box that the cell is next to
    side: Side,
}

/// The search for the route of one edge
struct Search<'a> {
    graph: &'a Graph,
    placed: &'a Placement,
    statics: &'a Statics,
    grid: &'a Grid,
    edge: usize,
}

impl Search<'_> {
    fn this(&self) -> &Edge {
        &self.graph.edges[self.edge]
    }

    /// The route of the edge: from the start ports through each lane run
    /// to the end ports
    fn edge_cells(&self, runs: &[Run]) -> Option<Vec<(usize, usize)>> {
        let edge = self.this();
        let start_mark = edge.marks.start.then_some(edge.from);
        let end_mark = edge.marks.end.then_some(edge.to);
        let mut starts = self.ports(edge.from, edge.to, true, start_mark);
        let mut cells: Vec<(usize, usize)> = Vec::new();
        let mut used: HashSet<(usize, usize)> = HashSet::new();
        for run in runs {
            let goal = Terminal {
                cell: run.cells[0],
                dirs: vec![run.dir],
                mark: None,
                side: Side::Top,
            };
            // Most lanes keep their column from rank to rank: the route then
            // goes straight through the gap, without a search.
            let path = match (cells.last(), &starts[..]) {
                (Some(&last), [only]) if only.dirs == [run.dir] => {
                    self.straight(last, &goal, &used)
                }
                _ => None,
            };
            let path = match path {
                Some(path) => path,
                None => self.find(&starts, &[goal], &used)?,
            };
            append(&mut cells, &mut used, path);
            append(&mut cells, &mut used, run.cells.clone());
            starts = vec![Terminal {
                cell: run.cells[run.cells.len() - 1],
                dirs: vec![run.dir],
                mark: None,
                side: Side::Top,
            }];
        }
        let mut goals = self.ports(edge.to, edge.from, false, end_mark);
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
                    let starts: Vec<Terminal> =
                        starts.iter().filter(|t| t.side == side).cloned().collect();
                    let goals: Vec<Terminal> =
                        goals.iter().filter(|t| t.side != side).cloned().collect();
                    self.find(&starts, &goals, &HashSet::new())
                })
                .min_by_key(Vec::len);
        }
        let path = self.find(&starts, &goals, &used)?;
        append(&mut cells, &mut used, path);
        Some(cells)
    }

    /// The straight path from `from` to the goal, in the direction of the
    /// goal, if each cell obeys the rules
    fn straight(
        &self,
        from: (usize, usize),
        goal: &Terminal,
        used: &HashSet<(usize, usize)>,
    ) -> Option<Vec<(usize, usize)>> {
        let dir = goal.dirs[0];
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

    /// A route that ignores the rules, for an edge with no legal route:
    /// from the center of one end to the center of the other
    fn direct(&self) -> Vec<(usize, usize)> {
        let (a, b) = (
            end_rect(self.placed, self.this().from),
            end_rect(self.placed, self.this().to),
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
    fn ports(&self, end: End, other: End, start: bool, mark: Option<End>) -> Vec<Terminal> {
        let terminal = |cell, out: Dir, side: Side| Terminal {
            cell,
            dirs: vec![if start { out } else { out.opposite() }],
            mark,
            side,
        };
        let mut out = Vec::new();
        match end {
            End::Group(g) if self.graph.inside(other, g) => {
                let r = self.placed.groups[g.0].rect;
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
                    End::Node(v) => (self.placed.nodes[v.0], self.graph.nodes[v.0].ports),
                    End::Group(g) => {
                        let r = self.placed.groups[g.0].rect;
                        (r, super::Sides::inside_corners(Size::new(r.w, r.h)))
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

    /// The cheapest path from a start to a goal that obeys the rules. The
    /// path does not use a cell of `used`, except at a terminal.
    fn find(
        &self,
        starts: &[Terminal],
        goals: &[Terminal],
        used: &HashSet<(usize, usize)>,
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
        let windows = WINDOWS.iter().map(|&m| {
            let (wx, wy) = (x0.saturating_sub(m), y0.saturating_sub(m));
            let (wr, wb) = ((x1 + m + 1).min(size.w), (y1 + m + 1).min(size.h));
            Rect::new(wx, wy, wr - wx, wb - wy)
        });
        // The best path can hold a cell two times: it can pass a goal cell
        // along the side of the box, and come back to it. Then the search
        // removes that goal and runs again, for at most `GOAL_ROUNDS` rounds.
        // A path that holds another cell two times (the router turns two
        // times in one cell) fails in this window.
        for window in windows {
            let mut goals = goals.to_vec();
            for _ in 0..GOAL_ROUNDS {
                let Some(path) = self.find_in(window, starts, &goals, used) else {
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
        }
        None
    }

    fn find_in(
        &self,
        window: Rect,
        starts: &[Terminal],
        goals: &[Terminal],
        used: &HashSet<(usize, usize)>,
    ) -> Option<Vec<(usize, usize)>> {
        let fixed = self.statics.raster(window);
        let passable = |lx: usize, ly: usize, d: Dir| {
            let cell = (window.x + lx, window.y + ly);
            let kind = fixed[ly * window.w + lx];
            // A cell of the route so far is closed, except the start of this
            // search, which is the last cell of the route.
            if used.contains(&cell) && starts.iter().all(|t| t.cell != cell) {
                return Pass::Blocked;
            }
            let mut terminals = starts.iter().chain(goals).filter(|t| t.cell == cell);
            let mut ends = terminals.clone().filter(|t| t.dirs.contains(&d)).peekable();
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
            if terminals.any(|t| starts.iter().any(|s| s.cell == t.cell)) {
                return Pass::Blocked;
            }
            self.rule(cell, fixed[ly * window.w + lx], d, None)
        };
        let local = |ts: &[Terminal]| -> Vec<Endpoint> {
            ts.iter()
                .filter(|t| window.contains_point(t.cell.0, t.cell.1))
                .flat_map(|t| {
                    t.dirs.iter().map(move |&dir| Endpoint {
                        x: t.cell.0 - window.x,
                        y: t.cell.1 - window.y,
                        dir,
                        cost: 0,
                    })
                })
                .collect()
        };
        let path = router::route(window.w, window.h, &local(starts), &local(goals), &passable)?;
        Some(
            path.into_iter()
                .map(|(x, y)| (x + window.x, y + window.y))
                .collect(),
        )
    }

    /// The rules of one cell for a step in direction `d`. `terminal` is
    /// `Some(mark)` at a terminal cell, with the mark that the cell holds.
    fn rule(
        &self,
        cell: (usize, usize),
        fixed: Fixed,
        d: Dir,
        terminal: Option<Option<End>>,
    ) -> Pass {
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
            let shared = c.style == this.style.0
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
    used: &mut HashSet<(usize, usize)>,
    path: Vec<(usize, usize)>,
) {
    let skip = usize::from(!cells.is_empty());
    used.extend(path.iter().skip(skip).copied());
    cells.extend(path.into_iter().skip(skip));
}

/// The placement with `m` empty cells on each side
fn grown(mut placed: Placement, m: usize) -> Placement {
    let shift = |r: &mut Rect| {
        r.x += m;
        r.y += m;
    };
    placed.nodes.iter_mut().for_each(shift);
    for b in &mut placed.groups {
        shift(&mut b.rect);
        shift(&mut b.title);
        b.dividers.iter_mut().for_each(|x| *x += m);
    }
    placed.lanes.iter_mut().flatten().for_each(shift);
    placed.size = Size::new(placed.size.w + 2 * m, placed.size.h + 2 * m);
    placed
}

/// The layout without the empty rows and columns at its sides
fn trimmed(mut layout: Layout) -> Layout {
    let boxes = layout
        .nodes
        .iter()
        .chain(layout.groups.iter().map(|b| &b.rect))
        .filter(|r| r.w > 0 && r.h > 0)
        .map(|r| (r.x, r.y, r.right(), r.bottom()));
    let cells = layout
        .edges
        .iter()
        .flatten()
        .flat_map(|r| r.cells.iter())
        .map(|&(x, y)| (x, y, x + 1, y + 1));
    let Some((x0, y0, x1, y1)) = boxes
        .chain(cells)
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
    else {
        layout.size = Size::default();
        return layout;
    };
    let shift = |r: &mut Rect| {
        r.x = r.x.saturating_sub(x0);
        r.y = r.y.saturating_sub(y0);
    };
    layout.nodes.iter_mut().for_each(shift);
    for b in &mut layout.groups {
        shift(&mut b.rect);
        shift(&mut b.title);
        b.dividers.iter_mut().for_each(|x| *x -= x0);
    }
    for route in layout.edges.iter_mut().flatten() {
        for c in &mut route.cells {
            *c = (c.0 - x0, c.1 - y0);
        }
    }
    layout.size = Size::new(x1 - x0, y1 - y0);
    layout
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::testing::*;
    use super::super::{check, Direction, GroupId, Marks, Spacing, StyleClass};
    use super::*;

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

    fn cells(out: &Layout, e: usize) -> &[(usize, usize)] {
        &out.edges[e].as_ref().unwrap().cells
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
            start: true,
            end: true,
        };
        list[1].marks.end = true;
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
            e.marks.end = true;
        }
        let g = graph(Direction::TopDown, vec![node(3, 3, None); 5], vec![], list);
        good(&g);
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
    };

    /// Random graphs that the route stage must route without a retry: one
    /// style, an arrow at the end of each edge, and gaps of two cells
    /// The count that `few_plain_graphs_have_an_edge_without_a_route`
    /// measured when item B4 was done
    const FAILED_PLAIN_GRAPHS: usize = 2;

    const PLAIN: Shape = Shape {
        min_side: 5,
        min_gap: 2,
        styles: 1,
        marks: false,
        end_marks: true,
        invisible: false,
    };

    /// The number of graphs, of 100 plain random graphs with a fixed seed,
    /// that have an edge without a legal route. The route stage routes
    /// each edge alone, in a fixed order, so a crowded graph can leave an
    /// edge without room. Item B5 adds the retry that grows the gaps; it
    /// must bring this number to zero. A change that makes the number
    /// larger fails this test.
    #[test]
    fn few_plain_graphs_have_an_edge_without_a_route() {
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
        eprintln!("plain graphs with a failed edge: {failed} of 100");
        assert!(failed <= FAILED_PLAIN_GRAPHS, "{failed} graphs");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// The stage reports each edge that it cannot route: each broken
        /// rule names such an edge. The graphs come from two families:
        /// roomy graphs, and any graph (gaps of 0, nodes without ports,
        /// invisible edges). The second call gives the same layout (R7).
        #[test]
        fn each_broken_rule_names_a_reported_edge(
            g in prop_oneof![graphs_with(ROOMY), graphs_with(Shape::ANY)]
        ) {
            let out = layout(&g);
            let failed: Vec<Item> = out.violations.iter().map(|v| v.item).collect();
            for v in check(&g, &out) {
                let named = failed.contains(&v.item) || v.other.is_some_and(|o| failed.contains(&o));
                prop_assert!(named, "{:?}", v);
            }
            prop_assert_eq!(layout(&g), out);
        }
    }
}
