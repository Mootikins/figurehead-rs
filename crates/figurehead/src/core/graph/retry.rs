//! The helpers of the retry in `layout`: which rank gaps grow for a
//! failure, and how a kept route moves when gaps grow.
//!
//! Only rank gaps grow. The placement keeps the ranks, the order and the
//! positions across the ranks, so a cell outside a grown gap only moves
//! along the ranks, with its rank band.

use super::labels::{Place, Unplaced};
use super::{Edge, End, Ranks, Route, Stuck};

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
    /// More cells for the gap between two boxes in one rank
    pub node_gap: usize,
}

impl Growth {
    pub fn is_empty(&self) -> bool {
        self.margin == 0 && self.node_gap == 0 && self.gaps.iter().all(|&g| g == 0)
    }
}

/// The growth for the failures of one round.
///
/// - An edge without a route grows the rank gap of its segment by 2 cells
///   (one free lane and its side).
/// - A segment with no rank gap of its own (a self loop), and an edge that
///   is stuck at the same segment as in the round before, also grow the
///   margin and the node gap by 2: such a route needs room beside the
///   boxes, which a rank gap does not give.
/// - A label without room grows the rank gap of its segment by the size of
///   the label along the ranks plus 2. A label with no rank gap of its own,
///   or without room in the round before too, also grows the node gap by
///   the size of the label across the ranks plus 2.
pub(super) fn growth(
    ranks: &Ranks,
    edges: &[Edge],
    stuck: &[Stuck],
    before: (&[Stuck], &[Unplaced]),
    unplaced: &[Unplaced],
) -> Growth {
    let mut add = vec![0; ranks.bands.len().saturating_sub(1)];
    let mut margin = 0;
    let mut node_gap = 0;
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
            node_gap = node_gap.max(2);
        }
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
        if !own || before.1.contains(u) {
            let across = if ranks.across { u.size.h } else { u.size.w };
            node_gap = node_gap.max(across + 2);
        }
        grow(gaps, along + 2);
    }
    Growth {
        gaps: add,
        margin,
        node_gap,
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
    for &(x, y) in &route.cells {
        let (along, across) = if old.across { (x, y) } else { (y, x) };
        let t = usize::try_from(flow(along as i64 - from_margin)? + to_margin).ok()?;
        let c = usize::try_from(across as i64 - from_margin + to_margin).ok()?;
        cells.push(if old.across { (t, c) } else { (c, t) });
    }
    Some(Route {
        cells,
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
}
