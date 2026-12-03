//! Obstacle-avoiding orthogonal edge router
//!
//! Shared by box-and-edge renderers (class diagrams, C4) to route
//! relationship lines around occupied cells instead of straight through
//! them. The router runs Dijkstra over `(cell, direction)` states with a
//! turn penalty, so it prefers straight lines with few corners, and lets
//! the caller decide per cell whether the route may draw there, pass
//! straight through (e.g. crossing a perpendicular line or a boundary
//! frame border), or must avoid the cell entirely.

use crate::core::Rect;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Cost added for every 90 degree turn in a route
pub const TURN_COST: u32 = 5;

/// The most that a run across the start direction adds to a step, for its
/// distance to the starts (see `route`)
const EARLY: usize = 7;

/// The cost of one step, in the units of the search (see `route`)
const STEP: u32 = 64;

/// Travel direction on the grid
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];

    /// True for `Left`/`Right`
    pub fn is_horizontal(self) -> bool {
        matches!(self, Dir::Left | Dir::Right)
    }

    /// Opposite direction
    pub fn opposite(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }

    /// One step in this direction; `None` when it would leave the grid
    pub fn step(self, x: usize, y: usize) -> Option<(usize, usize)> {
        match self {
            Dir::Up => y.checked_sub(1).map(|y| (x, y)),
            Dir::Down => Some((x, y + 1)),
            Dir::Left => x.checked_sub(1).map(|x| (x, y)),
            Dir::Right => Some((x + 1, y)),
        }
    }

    fn index(self) -> usize {
        match self {
            Dir::Up => 0,
            Dir::Down => 1,
            Dir::Left => 2,
            Dir::Right => 3,
        }
    }
}

/// What the router may do with a cell when traveling in a given direction
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// Blank cell: the route may draw a line char or turn here
    Free,
    /// Occupied cell the route may cross in a straight line without
    /// drawing (extra cost); no turns allowed here
    Cross(u32),
    /// The route must not enter this cell
    Blocked,
}

/// A candidate route endpoint.
///
/// For starts, `dir` is the outgoing travel direction (away from the box).
/// For goals, `dir` is the required arrival direction (into the box).
/// `cost` biases the search toward preferred attach points (e.g. side
/// midpoints).
#[derive(Debug, Clone, Copy)]
pub struct Endpoint {
    pub x: usize,
    pub y: usize,
    pub dir: Dir,
    pub cost: u32,
}

/// Find the cheapest orthogonal route between any start and any goal.
///
/// Returns the full cell sequence from start to goal (inclusive), or
/// `None` when no route exists within the `width` x `height` grid. Both
/// the start and goal cells must be `Pass::Free` for their directions.
pub fn route(
    width: usize,
    height: usize,
    starts: &[Endpoint],
    goals: &[Endpoint],
    passable: &dyn Fn(usize, usize, Dir) -> Pass,
) -> Option<Vec<(usize, usize)>> {
    route_turning(width, height, (starts, goals), passable, false)
}

/// As [`route`]. If `early` is true, of two paths with the same steps and
/// turns, the path that turns nearer to the starts wins (see below).
pub fn route_turning(
    width: usize,
    height: usize,
    ends: (&[Endpoint], &[Endpoint]),
    passable: &dyn Fn(usize, usize, Dir) -> Pass,
    early: bool,
) -> Option<Vec<(usize, usize)>> {
    route_in(width, height, ends, passable, early).0
}

/// As [`route_turning`], and true if the search went to a state at the
/// border of the window (or the work budget stopped it). If not, a search
/// in a larger window has the same result: it visits the same states.
pub fn route_in(
    width: usize,
    height: usize,
    (starts, goals): (&[Endpoint], &[Endpoint]),
    passable: &dyn Fn(usize, usize, Dir) -> Pass,
    early: bool,
) -> (Option<Vec<(usize, usize)>>, bool) {
    if width == 0 || height == 0 {
        return (None, false);
    }
    let border = |x: usize, y: usize| x == 0 || y == 0 || x + 1 == width || y + 1 == height;
    let mut touched = false;
    let state = |x: usize, y: usize, d: Dir| (y * width + x) * 4 + d.index();

    // Dense arrays over the states of the window: a search visits many of
    // them, and a hash map per state was the cost of the route stage.
    let states = width * height * 4;
    // The arrays live from search to search (no allocation for each edge);
    // a stamp tells which entries belong to this search.
    let mut sc = SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
    sc.begin(states);
    let gen = sc.gen;
    let mut any_goal = false;
    // The box of the goals, for the lower bound of the cost to a goal
    let mut gbox = (usize::MAX, 0, usize::MAX, 0);
    for g in goals {
        if g.x < width && g.y < height && passable(g.x, g.y, g.dir) == Pass::Free {
            sc.goal[state(g.x, g.y, g.dir)] = gen;
            any_goal = true;
            gbox = (
                gbox.0.min(g.x),
                gbox.1.max(g.x),
                gbox.2.min(g.y),
                gbox.3.max(g.y),
            );
        }
    }
    if !any_goal {
        SCRATCH.with(|s| *s.borrow_mut() = sc);
        return (None, false);
    }

    // Costs are in 1/64 of a step. Of two paths with the same steps and
    // turns, the one whose runs across the start direction are nearer to
    // the starts costs less: the route turns early. In a fan from one box,
    // the route stage routes the outer edges first; they turn early, and
    // the inner routes turn below them, without a crossing.
    let down = starts.first().is_some_and(|s| !s.dir.is_horizontal());
    let mut near: Vec<usize> = starts
        .iter()
        .map(|s| if down { s.y } else { s.x })
        .collect();
    near.sort_unstable();
    near.dedup();
    let bias = early;
    let early = |x: usize, y: usize, d: Dir| -> u32 {
        if !bias || d.is_horizontal() != down {
            return 0;
        }
        let at = if down { y } else { x };
        let k = near.partition_point(|&v| v < at);
        let gap = [k.checked_sub(1), Some(k)]
            .into_iter()
            .flatten()
            .filter_map(|i| near.get(i))
            .map(|&v| v.abs_diff(at))
            .min()
            .unwrap_or(0);
        gap.min(EARLY) as u32
    };

    // A* search: the heap orders states by their cost plus a lower bound of
    // the rest (one step for each cell to the box of the goals), so that a
    // search does not visit the whole window.
    let bound = |id: usize| -> u32 {
        let (x, y) = ((id / 4) % width, id / 4 / width);
        let dx = gbox.0.saturating_sub(x) + x.saturating_sub(gbox.1);
        let dy = gbox.2.saturating_sub(y) + y.saturating_sub(gbox.3);
        (dx + dy) as u32 * STEP
    };
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();

    for s in starts {
        if s.x >= width || s.y >= height || passable(s.x, s.y, s.dir) != Pass::Free {
            continue;
        }
        let id = state(s.x, s.y, s.dir);
        let cost = s.cost * STEP;
        if cost < sc.dist(id) {
            sc.set(id, cost, u32::MAX);
            heap.push(Reverse((cost + bound(id), id)));
        }
    }

    let mut found: Option<usize> = None;
    while let Some(Reverse((f, id))) = heap.pop() {
        // The work budget of the layout (see `budget`): a search stops when
        // it is spent, and the edge gets its fallback.
        if !spend() {
            touched = true;
            break;
        }
        let cost = sc.dist(id);
        if f > cost + bound(id) {
            continue;
        }
        if sc.goal[id] == gen {
            found = Some(id);
            break;
        }
        let d = Dir::ALL[id % 4];
        let (x, y) = ((id / 4) % width, id / 4 / width);
        touched |= border(x, y);

        // Straight step
        if let Some((nx, ny)) = d.step(x, y) {
            if nx < width && ny < height {
                let step_cost = match passable(nx, ny, d) {
                    Pass::Free => Some(STEP + early(nx, ny, d)),
                    Pass::Cross(k) => Some((1 + k) * STEP + early(nx, ny, d)),
                    Pass::Blocked => None,
                };
                if let Some(k) = step_cost {
                    let nid = state(nx, ny, d);
                    let nc = cost + k;
                    if nc < sc.dist(nid) {
                        sc.set(nid, nc, id as u32);
                        heap.push(Reverse((nc + bound(nid), nid)));
                    }
                }
            }
        }

        // Turn in place (only on cells free in both orientations)
        if passable(x, y, d) == Pass::Free {
            for nd in Dir::ALL {
                if nd.is_horizontal() == d.is_horizontal() {
                    continue;
                }
                if passable(x, y, nd) != Pass::Free {
                    continue;
                }
                let nid = state(x, y, nd);
                // Goals must be reached by movement, not by rotating in
                // place on the goal cell (the line must visibly enter it)
                if sc.goal[nid] == gen {
                    continue;
                }
                let nc = cost + TURN_COST * STEP;
                if nc < sc.dist(nid) {
                    sc.set(nid, nc, id as u32);
                    heap.push(Reverse((nc + bound(nid), nid)));
                }
            }
        }
    }

    let cells = found.map(|mut id| {
        let mut cells: Vec<(usize, usize)> = Vec::new();
        loop {
            let (x, y) = ((id / 4) % width, id / 4 / width);
            if cells.last() != Some(&(x, y)) {
                cells.push((x, y));
            }
            match sc.prev[id] {
                u32::MAX => break,
                p => id = p as usize,
            }
        }
        cells.reverse();
        cells
    });
    SCRATCH.with(|s| *s.borrow_mut() = sc);
    (cells, touched)
}

/// Set the work budget of a layout: the number of search states that all
/// route searches together may visit. `u64::MAX` is no limit.
pub fn set_budget(states: u64) {
    BUDGET.with(|b| b.set(states));
}

/// The work budget of one layout: `set_budget` while it lives, and no
/// limit after it, also after a panic
pub struct Budget;

impl Budget {
    pub fn new(states: u64) -> Self {
        set_budget(states);
        Budget
    }
}

impl Drop for Budget {
    fn drop(&mut self) {
        set_budget(u64::MAX);
    }
}

/// True if the budget still has room for one more state (and spend it)
pub fn spend() -> bool {
    BUDGET.with(|b| {
        let left = b.get();
        if left == 0 {
            return false;
        }
        b.set(left - 1);
        true
    })
}

/// True if the work budget is spent
pub fn spent() -> bool {
    BUDGET.with(|b| b.get() == 0)
}

/// The arrays of a search, kept from search to search
#[derive(Default)]
struct Scratch {
    /// The search that wrote each entry
    gen: u32,
    stamp: Vec<u32>,
    dist: Vec<u32>,
    prev: Vec<u32>,
    /// `gen` for each goal state of this search
    goal: Vec<u32>,
}

impl Scratch {
    /// Start a search over `states` states
    fn begin(&mut self, states: usize) {
        if self.stamp.len() < states {
            self.stamp.resize(states, 0);
            self.dist.resize(states, 0);
            self.prev.resize(states, 0);
            self.goal.resize(states, 0);
        }
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.stamp.fill(0);
            self.goal.fill(0);
            self.gen = 1;
        }
    }

    fn dist(&self, id: usize) -> u32 {
        if self.stamp[id] == self.gen {
            self.dist[id]
        } else {
            u32::MAX
        }
    }

    fn set(&mut self, id: usize, dist: u32, prev: u32) {
        self.stamp[id] = self.gen;
        self.dist[id] = dist;
        self.prev[id] = prev;
    }
}

thread_local! {
    /// The search states that the layout may still visit
    static BUDGET: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
}

/// Candidate attach cells around a box's perimeter.
///
/// Returns endpoints one cell outside each side, skipping corners, with
/// cost increasing with the distance from each side's midpoint. When
/// `outward` is true directions point away from the box (route starts);
/// otherwise they point into the box (route goals / arrowheads).
pub fn perimeter(x: usize, y: usize, w: usize, h: usize, outward: bool) -> Vec<Endpoint> {
    let mut out = Vec::new();
    if w < 3 || h == 0 {
        return out;
    }
    let xs = x + 1..x + w - 1;
    let mid_x = x + w / 2;
    // Top side
    if let Some(ty) = y.checked_sub(1) {
        for cx in xs.clone() {
            out.push(Endpoint {
                x: cx,
                y: ty,
                dir: if outward { Dir::Up } else { Dir::Down },
                cost: cx.abs_diff(mid_x) as u32,
            });
        }
    }
    // Bottom side
    for cx in xs {
        out.push(Endpoint {
            x: cx,
            y: y + h,
            dir: if outward { Dir::Down } else { Dir::Up },
            cost: cx.abs_diff(mid_x) as u32,
        });
    }
    if h >= 3 {
        let ys = y + 1..y + h - 1;
        let mid_y = y + h / 2;
        // Left side
        if let Some(lx) = x.checked_sub(1) {
            for cy in ys.clone() {
                out.push(Endpoint {
                    x: lx,
                    y: cy,
                    dir: if outward { Dir::Left } else { Dir::Right },
                    cost: cy.abs_diff(mid_y) as u32,
                });
            }
        }
        // Right side
        for cy in ys {
            out.push(Endpoint {
                x: x + w,
                y: cy,
                dir: if outward { Dir::Right } else { Dir::Left },
                cost: cy.abs_diff(mid_y) as u32,
            });
        }
    }
    out
}

/// The cells of a set of rectangles. A route search checks many cells, and a
/// scan of all the rectangles for each cell makes large diagrams slow.
pub struct RectMask {
    width: usize,
    cells: Vec<bool>,
}

impl RectMask {
    pub fn new(rects: impl IntoIterator<Item = Rect> + Clone) -> Self {
        let width = rects
            .clone()
            .into_iter()
            .map(|r| r.right())
            .max()
            .unwrap_or(0);
        let height = rects
            .clone()
            .into_iter()
            .map(|r| r.bottom())
            .max()
            .unwrap_or(0);
        let mut cells = vec![false; width * height];
        for r in rects {
            for y in r.y..r.bottom() {
                cells[y * width + r.x..][..r.w].fill(true);
            }
        }
        Self { width, cells }
    }

    /// True if a rectangle contains the cell
    pub fn contains(&self, x: usize, y: usize) -> bool {
        x < self.width && self.cells.get(y * self.width + x) == Some(&true)
    }
}

/// Direction of travel between two adjacent cells
pub fn dir_between(from: (usize, usize), to: (usize, usize)) -> Dir {
    if to.0 > from.0 {
        Dir::Right
    } else if to.0 < from.0 {
        Dir::Left
    } else if to.1 > from.1 {
        Dir::Down
    } else {
        Dir::Up
    }
}

/// True if no window larger than this one has a path from a start to a
/// goal: the states from which [`route_turning`] can reach a goal do not
/// meet the border of this window.
pub fn closed(
    width: usize,
    height: usize,
    goals: &[Endpoint],
    passable: &dyn Fn(usize, usize, Dir) -> Pass,
) -> bool {
    let state = |x: usize, y: usize, d: Dir| (y * width + x) * 4 + d.index();
    let border = |x: usize, y: usize| x == 0 || y == 0 || x + 1 == width || y + 1 == height;
    let ends = |ts: &[Endpoint]| -> Vec<usize> {
        ts.iter()
            .filter(|e| e.x < width && e.y < height && passable(e.x, e.y, e.dir) == Pass::Free)
            .map(|e| state(e.x, e.y, e.dir))
            .collect()
    };
    let goals = ends(goals);
    let mut is_goal = vec![false; width * height * 4];
    for &g in &goals {
        is_goal[g] = true;
    }
    // A flood over the states; `next` gives the states after (or before)
    // one state. False if the flood meets the border.
    let flood = |from: &[usize], next: &dyn Fn(usize, &mut Vec<usize>)| -> bool {
        let mut seen = vec![false; width * height * 4];
        let mut stack: Vec<usize> = from.to_vec();
        for &s in from {
            seen[s] = true;
        }
        let mut out = Vec::new();
        while let Some(id) = stack.pop() {
            let (x, y) = ((id / 4) % width, id / 4 / width);
            // The flood is work of the budget too; a spent budget gives no
            // answer.
            if border(x, y) || !spend() {
                return false;
            }
            out.clear();
            next(id, &mut out);
            for &n in &out {
                if !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        true
    };
    // The states before one state: a straight step into a cell that is not
    // blocked, and a turn on a cell that is free in both directions, not
    // into a goal state.
    let before = |id: usize, out: &mut Vec<usize>| {
        let d = Dir::ALL[id % 4];
        let (x, y) = ((id / 4) % width, id / 4 / width);
        if passable(x, y, d) != Pass::Blocked {
            if let Some((px, py)) = d.opposite().step(x, y) {
                if px < width && py < height {
                    out.push(state(px, py, d));
                }
            }
        }
        if !is_goal[id] && passable(x, y, d) == Pass::Free {
            for pd in Dir::ALL {
                if pd.is_horizontal() != d.is_horizontal() && passable(x, y, pd) == Pass::Free {
                    out.push(state(x, y, pd));
                }
            }
        }
    };
    flood(&goals, &before)
}

/// The most start and goal pairs that `simple` tries
const SIMPLE_PAIRS: usize = 24;
/// The most turn places of a Z path that `simple` tries for one pair
const SIMPLE_TURNS: usize = 8;

/// A cheap path before the search: a straight path, an L path (one turn)
/// or a Z path (two turns, the middle run near the start),
/// from a start to a goal, under the same rules as [`route_turning`]. The
/// first legal one wins. `None` if none is legal; then the caller runs the
/// search.
///
/// Without `cross`, the path takes free cells only: a path with a
/// crossing goes to the search, which weighs the crossing. With `cross`
/// (after a spent work budget, when no search runs), the path can cross a
/// line in a straight run, which is better than a fallback route.
pub fn simple(
    width: usize,
    height: usize,
    (starts, goals): (&[Endpoint], &[Endpoint]),
    passable: &dyn Fn(usize, usize, Dir) -> Pass,
    cross: bool,
) -> Option<Vec<(usize, usize)>> {
    let inside = |e: &&Endpoint| e.x < width && e.y < height;
    let starts: Vec<&Endpoint> = starts
        .iter()
        .filter(inside)
        .filter(|s| passable(s.x, s.y, s.dir) == Pass::Free)
        .collect();
    let goals: Vec<&Endpoint> = goals
        .iter()
        .filter(inside)
        .filter(|g| passable(g.x, g.y, g.dir) == Pass::Free)
        .collect();
    let mut pairs: Vec<(usize, &Endpoint, &Endpoint)> = starts
        .iter()
        .flat_map(|&s| {
            goals
                .iter()
                .map(move |&g| (s.x.abs_diff(g.x) + s.y.abs_diff(g.y), s, g))
        })
        .collect();
    pairs.sort_by_key(|p| (p.0, p.1.x, p.1.y, p.2.x, p.2.y));
    // Walk the runs from the start; true if the walk is legal and ends on
    // the goal, moving in the goal direction.
    let walk = |s: &Endpoint, g: &Endpoint, runs: &[(Dir, usize)]| -> Option<Vec<(usize, usize)>> {
        let mut at = (s.x, s.y);
        let mut cells = vec![at];
        let mut last = s.dir;
        for (i, &(d, len)) in runs.iter().enumerate() {
            if len == 0 {
                return None;
            }
            if i > 0 {
                // A turn: free in both directions, and not on the start
                if at == (s.x, s.y)
                    || passable(at.0, at.1, last) != Pass::Free
                    || passable(at.0, at.1, d) != Pass::Free
                {
                    return None;
                }
            }
            for _ in 0..len {
                let next = d.step(at.0, at.1)?;
                let pass = passable(next.0, next.1, d);
                let legal = pass == Pass::Free || (cross && pass != Pass::Blocked);
                if next.0 >= width || next.1 >= height || !legal {
                    return None;
                }
                at = next;
                cells.push(at);
            }
            last = d;
        }
        if at != (g.x, g.y) || last != g.dir {
            return None;
        }
        let mut seen = cells.clone();
        seen.sort_unstable();
        seen.dedup();
        (seen.len() == cells.len()).then_some(cells)
    };
    let toward = |from: usize, to: usize, low: Dir, high: Dir| if to < from { low } else { high };
    for &(_, s, g) in pairs.iter().take(SIMPLE_PAIRS) {
        let (dx, dy) = (s.x.abs_diff(g.x), s.y.abs_diff(g.y));
        let along_x = s.dir.is_horizontal();
        let (along, across) = if along_x { (dx, dy) } else { (dy, dx) };
        // The goal must lie ahead in the start direction.
        let ahead = match s.dir {
            Dir::Right => g.x > s.x,
            Dir::Left => g.x < s.x,
            Dir::Down => g.y > s.y,
            Dir::Up => g.y < s.y,
        };
        if g.dir == s.dir {
            if !ahead {
                continue;
            }
            if across == 0 {
                if let Some(p) = walk(s, g, &[(s.dir, along)]) {
                    return Some(p);
                }
                continue;
            }
            let side = if along_x {
                toward(s.y, g.y, Dir::Up, Dir::Down)
            } else {
                toward(s.x, g.x, Dir::Left, Dir::Right)
            };
            // The turn places, from the start on: a route turns early, as
            // the search prefers (see `route_turning`), so that a fan from
            // one box does not cross itself.
            for k in (1..along).take(SIMPLE_TURNS) {
                if let Some(p) = walk(s, g, &[(s.dir, k), (side, across), (s.dir, along - k)]) {
                    return Some(p);
                }
            }
        } else if g.dir.is_horizontal() != s.dir.is_horizontal() {
            // An L path: along the start direction to the corner, then
            // along the goal direction
            let (first, second) = if along_x { (dx, dy) } else { (dy, dx) };
            let goal_ahead = match g.dir {
                Dir::Right => g.x > s.x,
                Dir::Left => g.x < s.x,
                Dir::Down => g.y > s.y,
                Dir::Up => g.y < s.y,
            };
            if ahead && goal_ahead {
                if let Some(p) = walk(s, g, &[(s.dir, first), (g.dir, second)]) {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free_grid(_: usize, _: usize, _: Dir) -> Pass {
        Pass::Free
    }

    /// A ring of blocked cells around (4, 4) in a 9 x 9 window, with a gap
    /// in its right side if `open`
    fn ring(open: bool) -> impl Fn(usize, usize, Dir) -> Pass {
        move |x, y, _| {
            let on_ring = (2..=6).contains(&x)
                && (2..=6).contains(&y)
                && (x == 2 || x == 6 || y == 2 || y == 6);
            if on_ring && !(open && (x, y) == (6, 4)) {
                Pass::Blocked
            } else {
                Pass::Free
            }
        }
    }

    /// A panic in a layout does not leave its budget for the next one.
    #[test]
    fn the_budget_ends_with_its_guard() {
        let caught = std::panic::catch_unwind(|| {
            let _budget = Budget::new(0);
            assert!(spent());
            panic!("a layout fails");
        });
        assert!(caught.is_err());
        assert!(!spent());
    }

    #[test]
    fn a_goal_in_a_walled_pocket_is_closed() {
        let goal = [Endpoint {
            x: 4,
            y: 4,
            dir: Dir::Right,
            cost: 0,
        }];
        assert!(closed(9, 9, &goal, &ring(false)));
        assert!(!closed(9, 9, &goal, &ring(true)));
    }

    #[test]
    fn a_path_through_the_border_touches_the_window() {
        // A wall at column 5 from row 1 down: the only way passes row 0,
        // the border of the window.
        let wall = |x: usize, y: usize, _: Dir| {
            if x == 5 && y >= 1 {
                Pass::Blocked
            } else {
                Pass::Free
            }
        };
        let end = |x, dir| Endpoint {
            x,
            y: 2,
            dir,
            cost: 0,
        };
        let ends = ([end(1, Dir::Right)], [end(8, Dir::Right)]);
        let (path, touched) = route_in(10, 5, (&ends.0, &ends.1), &wall, true);
        assert!(path.is_some_and(|p| p.iter().any(|&(_, y)| y == 0)));
        assert!(touched);
        // Without the wall, the search stays inside.
        let (path, touched) = route_in(10, 5, (&ends.0, &ends.1), &free_grid, true);
        assert!(path.is_some());
        assert!(!touched);
    }

    #[test]
    fn straight_route_preferred() {
        let starts = [Endpoint {
            x: 2,
            y: 5,
            dir: Dir::Right,
            cost: 0,
        }];
        let goals = [Endpoint {
            x: 8,
            y: 5,
            dir: Dir::Right,
            cost: 0,
        }];
        let path = route(20, 10, &starts, &goals, &free_grid).unwrap();
        assert_eq!(path.first(), Some(&(2, 5)));
        assert_eq!(path.last(), Some(&(8, 5)));
        assert!(path.iter().all(|&(_, y)| y == 5), "no detour: {:?}", path);
    }

    #[test]
    fn routes_around_obstacle() {
        // Wall at x=5, y=0..8 with a gap at y=9
        let passable = |x: usize, y: usize, _: Dir| {
            if x == 5 && y < 9 {
                Pass::Blocked
            } else {
                Pass::Free
            }
        };
        let starts = [Endpoint {
            x: 2,
            y: 2,
            dir: Dir::Right,
            cost: 0,
        }];
        let goals = [Endpoint {
            x: 8,
            y: 2,
            dir: Dir::Right,
            cost: 0,
        }];
        let path = route(20, 12, &starts, &goals, &passable).unwrap();
        assert!(
            path.contains(&(4, 9)) || path.contains(&(5, 9)),
            "{:?}",
            path
        );
        assert!(!path.iter().any(|&(x, y)| x == 5 && y < 9));
    }

    #[test]
    fn crossing_allowed_but_no_turn() {
        // A crossable column at x=5
        let passable = |x: usize, _: usize, d: Dir| {
            if x == 5 {
                if d.is_horizontal() {
                    Pass::Cross(2)
                } else {
                    Pass::Blocked
                }
            } else {
                Pass::Free
            }
        };
        let starts = [Endpoint {
            x: 2,
            y: 2,
            dir: Dir::Right,
            cost: 0,
        }];
        let goals = [Endpoint {
            x: 8,
            y: 2,
            dir: Dir::Right,
            cost: 0,
        }];
        let path = route(20, 10, &starts, &goals, &passable).unwrap();
        assert!(path.iter().all(|&(_, y)| y == 2), "straight: {:?}", path);
    }

    #[test]
    fn no_route_when_fully_walled() {
        let passable = |x: usize, _: usize, _: Dir| {
            if x == 5 {
                Pass::Blocked
            } else {
                Pass::Free
            }
        };
        let starts = [Endpoint {
            x: 2,
            y: 2,
            dir: Dir::Right,
            cost: 0,
        }];
        let goals = [Endpoint {
            x: 8,
            y: 2,
            dir: Dir::Right,
            cost: 0,
        }];
        assert!(route(20, 10, &starts, &goals, &passable).is_none());
    }

    #[test]
    fn perimeter_prefers_midpoints() {
        let pts = perimeter(0, 0, 10, 3, true);
        let mid = pts
            .iter()
            .find(|p| p.x == 5 && p.y == 3 && p.dir == Dir::Down)
            .unwrap();
        assert_eq!(mid.cost, 0);
        // No top-side endpoints when the box touches the grid edge
        assert!(pts.iter().all(|p| p.dir != Dir::Up));
    }

    #[test]
    fn rect_mask_matches_the_rectangles() {
        let rects = [
            Rect::new(1, 1, 3, 2),
            Rect::new(2, 2, 4, 3),
            Rect::new(7, 0, 0, 4),
            Rect::new(0, 6, 2, 1),
        ];
        let mask = RectMask::new(rects);
        for y in 0..10 {
            for x in 0..10 {
                let expected = rects.iter().any(|r| r.contains_point(x, y));
                assert_eq!(mask.contains(x, y), expected, "({x}, {y})");
            }
        }
        assert!(!RectMask::new([]).contains(0, 0));
    }
}
