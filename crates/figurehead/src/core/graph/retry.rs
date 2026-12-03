//! The helpers of the retry in `layout`: which rank gaps grow for a
//! failure, and how a kept route moves when gaps grow.
//!
//! Only rank gaps grow. The placement keeps the ranks, the order and the
//! positions across the ranks, so a cell outside a grown gap only moves
//! along the ranks, with its rank band.

use super::labels::{Place, Unplaced};
use super::{Edge, End, GroupId, Path, Ranks, Route, Side, Stuck};

/// The first and the last rank of an end, or `None` (a note, an empty
/// group)
fn interval(ranks: &Ranks, end: End) -> Option<(usize, usize)> {
    match end {
        End::Node(v) => ranks.node[v.0],
        End::Group(g) => ranks.group[g.0],
    }
}

/// The rank gaps of segment `segment` of an edge (see `Stuck`), and true
/// if the segment has a gap of its own. A segment between two terminals in
/// one rank (a self loop, a note) has no gap of its own: it gets the gaps
/// before and after that rank.
fn gaps_of(ranks: &Ranks, edge: &Edge, lanes: &[usize], segment: usize) -> (Vec<usize>, bool) {
    let mut terminals = vec![interval(ranks, edge.from)];
    terminals.extend(lanes.iter().map(|&r| Some((r, r))));
    terminals.push(interval(ranks, edge.to));
    let a = terminals.get(segment).copied().flatten();
    let b = terminals.get(segment + 1).copied().flatten();
    let count = ranks.bands.len();
    match (a, b) {
        (Some(a), Some(b)) if a.1 < b.0 => (vec![a.1], true),
        (Some(a), Some(b)) if b.1 < a.0 => (vec![b.1], true),
        (Some(r), _) | (None, Some(r)) => {
            let before = r.0.checked_sub(1);
            let after = (r.1 + 1 < count).then_some(r.1);
            (before.into_iter().chain(after).collect(), false)
        }
        (None, None) => (Vec::new(), false),
    }
}

/// What one round of the retry grows
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Growth {
    /// More cells for each rank gap
    pub gaps: Vec<usize>,
    /// More cells for the margin around the layout
    pub margin: usize,
    /// More cells beside a node, across the ranks: `(node, cells)`
    pub room: Vec<(usize, usize)>,
    /// More cells beside each node (the node gap of the whole graph)
    pub everywhere: usize,
    /// More cells between one side of the border of a group and its
    /// members: `(group, side, cells)`. A route or a label inside a group
    /// stays inside it (R8), so the margin of the layout does not help it.
    pub pads: Vec<(usize, Side, usize)>,
}

impl Growth {
    pub fn is_empty(&self) -> bool {
        self.margin == 0
            && self.everywhere == 0
            && self.room.is_empty()
            && self.pads.is_empty()
            && self.gaps.iter().all(|&g| g == 0)
    }

    /// The growth with each amount halved (rounded up, so that a growth of
    /// 1 stays). A growth that halves from 1 goes away, so a repeated half
    /// ends with no growth.
    pub fn halved(&self) -> Self {
        let half = |a: usize| if a <= 1 { 0 } else { a.div_ceil(2) };
        Self {
            gaps: self.gaps.iter().map(|&g| half(g)).collect(),
            margin: half(self.margin),
            everywhere: half(self.everywhere),
            room: self
                .room
                .iter()
                .map(|&(v, a)| (v, half(a)))
                .filter(|r| r.1 > 0)
                .collect(),
            pads: self
                .pads
                .iter()
                .map(|&(g, side, a)| (g, side, half(a)))
                .filter(|p| p.2 > 0)
                .collect(),
        }
    }
}

/// The growth for the failures of one round.
///
/// - An edge without a route grows the rank gap of its segment by 2 cells
///   (one free lane and its side).
/// - A segment with no rank gap of its own (a self loop), and an edge that
///   is stuck at the same segment as in the round before, also grow the
///   margin by 2, and the room beside its end nodes by 2 (plan rule 1.2:
///   the node gap next to that port). Such a route needs room beside the
///   boxes, which a rank gap does not give.
/// - A label without room grows the rank gap of its segment by the size of
///   the label along the ranks plus 2. A label with no rank gap of its own,
///   or without room in the round before too, also grows the room beside
///   its end nodes by the size of the label across the ranks plus 2.
/// - A failure in each of the last three rounds shows that room beside its
///   end nodes does not help: then each node gets the room (the node gap of
///   the whole graph grows one time by the largest need of such failures).
pub(super) fn growth(
    ranks: &Ranks,
    edges: &[Edge],
    stuck: &[Stuck],
    rounds: [(&[Stuck], &[Unplaced]); 2],
    unplaced: &[Unplaced],
    walls: &dyn Fn(usize, Option<Place>) -> Option<(GroupId, Side)>,
) -> Growth {
    let mut pads: Vec<(usize, Side, usize)> = Vec::new();
    // `by` cells on the side of the group nearest to the failure; `size`
    // gives the cells for a side (the label size across it)
    let mut pad = |e: usize, place: Option<Place>, by: &dyn Fn(Side) -> usize| {
        if let Some((g, side)) = walls(e, place) {
            let by = by(side);
            match pads.iter_mut().find(|p| (p.0, p.1) == (g.0, side)) {
                Some(p) => p.2 = p.2.max(by),
                None => pads.push((g.0, side, by)),
            }
        }
    };
    // A gap outside the group that holds the edge (R8) does not help it:
    // the side of the group that faces the gap grows instead. The result
    // is the gaps inside (or without) the group, and these sides.
    let (up, down) = match (ranks.across, ranks.back) {
        (false, false) => (Side::Top, Side::Bottom),
        (false, true) => (Side::Bottom, Side::Top),
        (true, false) => (Side::Left, Side::Right),
        (true, true) => (Side::Right, Side::Left),
    };
    let split = |e: usize, gaps: Vec<usize>| -> (Vec<usize>, Vec<(usize, Side)>) {
        let Some((g, _)) = walls(e, None) else {
            return (gaps, Vec::new());
        };
        let Some((first, last)) = ranks.group.get(g.0).copied().flatten() else {
            return (gaps, Vec::new());
        };
        let mut sides = Vec::new();
        let inner = gaps
            .into_iter()
            .filter(|&k| {
                if k < first {
                    sides.push((g.0, up));
                } else if k >= last {
                    sides.push((g.0, down));
                }
                first <= k && k < last
            })
            .collect();
        (inner, sides)
    };
    let mut facing: Vec<(usize, Side, usize)> = Vec::new();
    let [before, older] = rounds;
    let mut rowless = vec![0; ranks.bands.len().saturating_sub(1)];
    let mut everywhere = 0;
    let mut add = vec![0; ranks.bands.len().saturating_sub(1)];
    let mut margin = 0;
    let mut room: Vec<(usize, usize)> = Vec::new();
    // Room beside the end nodes of an edge, across the ranks
    let mut beside = |edge: &Edge, by: usize| {
        for end in [edge.from, edge.to] {
            if let End::Node(v) = end {
                match room.iter_mut().find(|r| r.0 == v.0) {
                    Some(r) => r.1 = r.1.max(by),
                    None => room.push((v.0, by)),
                }
            }
        }
    };
    let mut grow = |gaps: Vec<usize>, by: usize| {
        for g in gaps {
            if let Some(a) = add.get_mut(g) {
                *a = (*a).max(by);
            }
        }
    };
    for s in stuck {
        let e = s.edge.0;
        let (gaps, own) = gaps_of(ranks, &edges[e], &ranks.lane[e], s.segment);
        if !own || before.0.contains(s) {
            margin = 2;
            beside(&edges[e], 2);
            // In a group, the margin does not help. A self loop goes
            // around its node: each side of the group grows, as the margin
            // does around the layout. Another edge grows the side nearest
            // to its route.
            if edges[e].from == edges[e].to {
                if let Some((g, _)) = walls(e, None) {
                    facing.extend(Side::ALL.into_iter().map(|side| (g.0, side, 2)));
                }
            } else {
                pad(e, None, &|_| 2);
            }
        }
        if before.0.contains(s) && older.0.contains(s) {
            everywhere = 2;
        }
        let (gaps, sides) = split(e, gaps);
        facing.extend(sides.into_iter().map(|(g, side)| (g, side, 2)));
        grow(gaps, 2);
    }
    for u in unplaced {
        let lanes = &ranks.lane[u.edge];
        let segment = match u.place {
            Place::Start => 0,
            Place::Middle => lanes.len() / 2,
            Place::End => lanes.len(),
        };
        let along = if ranks.across { u.size.w } else { u.size.h };
        let (gaps, own) = gaps_of(ranks, &edges[u.edge], lanes, segment);
        let (gaps, sides) = split(u.edge, gaps);
        facing.extend(sides.into_iter().map(|(g, side)| (g, side, along + 2)));
        let across = if ranks.across { u.size.h } else { u.size.w };
        let again = before.1.iter().any(|b| b.same(u));
        if !own || again {
            beside(&edges[u.edge], across + 2);
        }
        if again && older.1.iter().any(|b| b.same(u)) {
            everywhere = everywhere.max(across + 2);
            // The room beside the ends did not help: the side of the
            // group nearest to the label grows by the label size.
            let size = u.size;
            pad(u.edge, Some(u.place), &|side| match side {
                Side::Left | Side::Right => size.w + 2,
                Side::Top | Side::Bottom => size.h + 2,
            });
        }
        // shortcut: a label with a fallback row still grows its gap in each
        // round, so a gap can keep a few empty rows (5 in b7-parallel.mmd);
        // stop that growth once the row of the label stays, if it matters.
        grow(gaps.clone(), along + 2);
        // The labels without a fallback row of their own need a row each
        // (their height along the ranks).
        // In TB the fallback rows of one gap stack along the ranks, so their
        // heights add up. In LR the rows go across the ranks: the gap needs
        // only the widest label, not the sum (the sum made a gap of 14
        // labels 200 columns wide).
        if !u.row {
            for g in gaps {
                if let Some(r) = rowless.get_mut(g) {
                    *r = if ranks.across {
                        (*r).max(along)
                    } else {
                        *r + along
                    };
                }
            }
        }
    }
    add.iter_mut()
        .zip(&rowless)
        .for_each(|(a, r)| *a = (*a).max(*r));
    for (g, side, by) in facing {
        match pads.iter_mut().find(|p| (p.0, p.1) == (g, side)) {
            Some(p) => p.2 = p.2.max(by),
            None => pads.push((g, side, by)),
        }
    }
    room.sort_unstable();
    pads.sort_unstable_by_key(|p| (p.0, p.1 as u8, p.2));
    Growth {
        gaps: add,
        margin,
        room,
        everywhere,
        pads,
    }
}

/// True for each gap whose size changed between two placements
pub(super) fn changed_gaps(old: &Ranks, new: &Ranks) -> Vec<bool> {
    let size = |r: &Ranks, k: usize| {
        let (y, thick) = r.bands[k];
        r.bands.get(k + 1).map_or(0, |next| next.0 - y - thick)
    };
    (0..old.bands.len().saturating_sub(1))
        .map(|k| new.bands.len() != old.bands.len() || size(old, k) != size(new, k))
        .collect()
}

/// True if a gap between the ranks of the two ends of `edge` changed. The
/// route can cross such a gap with no cell in it (a gap of size 0), so the
/// edge must be routed again.
pub(super) fn crosses_change(ranks: &Ranks, edge: &Edge, changed: &[bool]) -> bool {
    let (Some(a), Some(b)) = (interval(ranks, edge.from), interval(ranks, edge.to)) else {
        return false;
    };
    let gaps = if a.1 < b.0 {
        a.1..b.0
    } else if b.1 < a.0 {
        b.1..a.0
    } else {
        return false;
    };
    gaps.into_iter()
        .any(|g| changed.get(g).copied().unwrap_or(false))
}

/// The route at its place after the gaps grew, or `None` if a cell of it is
/// in a region that changed its size: a gap that grew, or a gap or end
/// room that the placement changed for a group (its title or its notes).
/// Then the edge must be routed again. The cells are in the coordinates of
/// the grown boxes, with the margins `margins` (old, new).
pub(super) fn moved(
    route: &Route,
    old: &Ranks,
    new: &Ranks,
    margins: (usize, usize),
    shift: i64,
) -> Option<Route> {
    // The regions along the ranks, in the frame where the ranks go down:
    // the room before rank 0, then each rank band and the gap after it,
    // and the room after the last rank. Each region starts at `starts[k]`
    // and moves by the change of its start, if its size did not change.
    fn regions(r: &Ranks) -> Vec<i64> {
        let mut starts = vec![i64::MIN];
        for &(y, thick) in &r.bands {
            starts.push(y as i64);
            starts.push((y + thick) as i64);
        }
        starts
    }
    let (a, b) = (regions(old), regions(new));
    if a.len() != b.len() {
        return None;
    }
    let end = |starts: &[i64], k: usize, length: usize| {
        starts.get(k + 1).copied().unwrap_or(length as i64)
    };
    let (from_margin, to_margin) = (margins.0 as i64, margins.1 as i64);
    let flow = |old_t: i64| -> Option<i64> {
        // A cell in the margin can be before the first rank or after the
        // last one.
        let f = if old.back {
            old.length as i64 - 1 - old_t
        } else {
            old_t
        };
        let k = a.partition_point(|&s| s <= f) - 1;
        let f = if k == 0 {
            // Before the first rank: the region ends at the same place.
            if a.get(1) != b.get(1) {
                return None;
            }
            f
        } else {
            let same = end(&a, k, old.length) - a[k] == end(&b, k, new.length) - b[k];
            if !same {
                return None;
            }
            f - a[k] + b[k]
        };
        Some(if new.back {
            new.length as i64 - 1 - f
        } else {
            f
        })
    };
    let mut cells = Vec::with_capacity(route.cells.len());
    for (x, y) in route.cells.iter() {
        let (along, across) = if old.across { (x, y) } else { (y, x) };
        let t = usize::try_from(flow(along as i64 - from_margin)? + to_margin).ok()?;
        let c = usize::try_from(across as i64 - from_margin + to_margin + shift).ok()?;
        cells.push(if old.across { (t, c) } else { (c, t) });
    }
    Some(Route {
        cells: Path::from_cells(&cells),
        ..route.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::{
        check, layout, Direction, EdgeId, EdgeLabels, Graph, Item, Layout, Rule, Size,
    };

    /// Lay out `g`, and check that no rule is broken
    fn good(g: &Graph) -> Layout {
        let out = layout(g);
        assert_eq!(out.violations, []);
        assert_eq!(check(g, &out), []);
        out
    }

    fn two_nodes(labels: EdgeLabels<Size>) -> Graph {
        let mut g = graph(
            Direction::TopDown,
            vec![node(5, 3, None), node(5, 3, None)],
            vec![],
            vec![Edge {
                labels,
                ..edge(n(0), n(1))
            }],
        );
        g.spacing.rank_gap = 0;
        g
    }

    use super::super::Edge;

    #[test]
    fn a_middle_label_grows_its_gap() {
        let g = two_nodes(EdgeLabels {
            middle: Some(Size::new(7, 2)),
            ..EdgeLabels::default()
        });
        let out = good(&g);
        let label = out.edges[0].as_ref().unwrap().labels.middle.unwrap();
        assert_eq!((label.w, label.h), (7, 2));
        assert!(out.nodes[1].y - out.nodes[0].bottom() >= 2);
    }

    #[test]
    fn start_and_end_labels_grow_their_gaps() {
        let g = two_nodes(EdgeLabels {
            start: Some(Size::new(3, 1)),
            end: Some(Size::new(4, 1)),
            ..EdgeLabels::default()
        });
        let out = good(&g);
        let labels = out.edges[0].as_ref().unwrap().labels;
        assert!(labels.start.is_some() && labels.end.is_some());
    }

    #[test]
    fn self_loops_grow_the_margin() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 5, None)],
            vec![],
            (0..3).map(|_| edge(n(0), n(0))).collect(),
        );
        good(&g);
    }

    #[test]
    fn a_failure_that_room_cannot_fix_ends_the_retry() {
        // A node of 1 x 1 has no port: no room helps its edge.
        let g = graph(
            Direction::TopDown,
            vec![node(1, 1, None), node(5, 3, None)],
            vec![],
            vec![edge(n(0), n(1))],
        );
        let out = layout(&g);
        assert_eq!(out.violations.len(), 1);
        assert_eq!(out.violations[0].rule, Rule::Path);
        assert_eq!(out.violations[0].item, Item::Edge(EdgeId(0)));
        assert!(out.edges[0].as_ref().unwrap().fallback);
    }

    /// An ER-like graph: LR, 33 nodes of 9 x 5, 80 edges with a middle
    /// label of width 4 to 15, two of them self loops. Its failures move
    /// from edge to edge in each round, so the retry must stop on its
    /// other rules (found by a review of item B6: 131 s for round 35).
    fn er_like() -> Graph {
        let mut seed: u64 = 19;
        let mut next = |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        let mut g = graph(
            Direction::LeftRight,
            vec![node(9, 5, None); 33],
            vec![],
            vec![],
        );
        for k in 0..80 {
            let a = next(33) as usize;
            let b = if k < 2 {
                a
            } else {
                let b = next(33) as usize;
                if b == a {
                    (b + 1) % 33
                } else {
                    b
                }
            };
            let w = 4 + next(12) as usize;
            g.edges.push(Edge {
                labels: EdgeLabels {
                    middle: Some(Size::new(w, 1)),
                    ..EdgeLabels::default()
                },
                ..edge(n(a), n(b))
            });
        }
        g.spacing.node_gap = 1;
        g
    }

    #[test]
    fn a_retry_whose_failures_move_stops_in_time() {
        let g = er_like();
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let out = layout(&g);
            let _ = done.send((check(&g, &out).is_empty(), out.violations.len()));
        });
        let (_, failures) = wait
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the retry stops in 60 s");
        assert!(failures < 10, "{failures} failures");
    }

    /// Twelve ER-like graphs of the review of item B6: 4 to 33 nodes of
    /// 9 x 5, more edges than nodes, a middle label of width 4 to 15 on each
    /// edge, TB or LR. Graph 6 is the graph of `er_like`.
    fn er_like_set() -> Vec<Graph> {
        let mut seed = 12345u64;
        let mut rnd = |m: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % m as u64) as usize
        };
        (0..12)
            .map(|_| {
                let count = 4 + rnd(30);
                let m = count + rnd(count * 2);
                let mut list = Vec::new();
                for _ in 0..m {
                    let (a, b) = (rnd(count), rnd(count));
                    list.push(Edge {
                        labels: EdgeLabels {
                            middle: Some(Size::new(4 + rnd(12), 1)),
                            ..EdgeLabels::default()
                        },
                        ..edge(n(a), n(b))
                    });
                }
                let direction = if rnd(2) == 0 {
                    Direction::TopDown
                } else {
                    Direction::LeftRight
                };
                graph(direction, vec![node(9, 5, None); count], vec![], list)
            })
            .collect()
    }

    /// The labels without room on the twelve ER-like graphs: at most this
    /// number (a ratchet), in a time limit. The measured value is 14: the
    /// cheap path before the search takes no crossing (review b4), one
    /// label lost its room, and a line with a label shares no trunk
    /// (review of B16, item I1).
    const ER_LIKE_MISSES: usize = 14;

    #[test]
    fn er_like_graphs_have_room_for_their_labels() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let misses: Vec<usize> = er_like_set()
                .iter()
                .map(|g| {
                    let out = layout(g);
                    assert_eq!(super::super::hidden_labels(g, &out), 0);
                    // No label is a footnote here.
                    assert!(out.fallbacks.iter().all(|f| f.note.is_none()));
                    // A label without room has a fallback rectangle too. A
                    // label with room hides no corner of its route.
                    for (k, (e, route)) in g.edges.iter().zip(&out.edges).enumerate() {
                        let route = route.as_ref().expect("a route");
                        assert_eq!(route.labels.middle.is_some(), e.labels.middle.is_some());
                        let item = Item::Edge(EdgeId(k));
                        if out.violations.iter().any(|v| v.item == item) {
                            continue;
                        }
                        let rect = route.labels.middle.expect("a label");
                        let cells = route.cells.to_vec();
                        let corner = (1..cells.len() - 1)
                            .filter(|&c| super::super::straight_at(&cells, c).is_none())
                            .any(|c| rect.contains_point(cells[c].0, cells[c].1));
                        assert!(!corner, "edge {k}: {rect:?}");
                    }
                    let misses = out.violations.iter().filter(|v| v.rule == Rule::Label);
                    let misses = misses.count();
                    eprintln!("ER-like {:?}: {misses} labels without room", out.size);
                    misses
                })
                .collect();
            let _ = done.send(misses);
        });
        let misses = wait
            .recv_timeout(std::time::Duration::from_secs(120))
            .expect("the twelve graphs take less than 120 s");
        eprintln!("ER-like label misses {misses:?}");
        assert!(misses.iter().sum::<usize>() <= ER_LIKE_MISSES, "{misses:?}");
    }
}
