//! The label stage: a rectangle for each label of each routed edge.
//!
//! A label stands on free cells (see `Occupied`): no box, border, title,
//! other route or other label. It can cover its own route, as an inline
//! flowchart label does, but not its own end cells, which hold the marks,
//! and not its corners, which show where the line turns.
//!
//! - A middle label stands on its route or beside it, as near to the
//!   middle cell of the route as possible.
//! - A start or end label stands beside its route, as near to that end as
//!   possible, and at most `NEAR_END` cells from it. If no side has room,
//!   it stands on its route.
//!
//! A label without room goes to the retry of `layout`, which grows the gap
//! of the label.
//!
//! After all labels with room, a label without room gets a fallback row of
//! its own, beside its line (see `place_labels`). It stays a failure.

use std::collections::HashMap;

use super::{
    straight_at, Axis, Boxes, Edge, EdgeLabels, FastMap, Occupied, Rect, Route, Size, NEAR_END,
};

/// The most route cells that the stage tries for one label
const ANCHORS: usize = 64;

/// One of the three labels of an edge
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Start,
    Middle,
    End,
}

/// A label that has no room
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unplaced {
    pub edge: usize,
    pub place: Place,
    pub size: Size,
    /// True if the label has a fallback row of its own (see `place_labels`)
    pub row: bool,
    /// The number of its footnote, if only a marker `[n]` stands beside the
    /// route (see `place_labels`)
    pub note: Option<usize>,
}

impl Unplaced {
    /// True for the same label of the same edge
    pub fn same(&self, other: &Unplaced) -> bool {
        (self.edge, self.place) == (other.edge, other.place)
    }
}

/// Find a rectangle for each requested label of each routed edge.
///
/// `size` is the size of the layout. The result has the labels of each
/// edge, and each label without room. The footnotes count on from
/// `notes_before` (the footnotes of the parts laid out before this one, see
/// `own`), so that each marker has the width of its final number.
pub(crate) fn place_labels(
    edges: &[Edge],
    routes: &[Option<Route>],
    occupied: &Occupied,
    boxes: &Boxes,
    notes_before: usize,
) -> (Vec<EdgeLabels<Rect>>, Vec<Unplaced>) {
    let size = boxes.size;
    // The labels of an edge inside a group stay inside its border (R8).
    let walls: Vec<Option<Rect>> = edges.iter().map(|e| boxes.wall(e)).collect();
    let within = |e: usize, r: &Rect| {
        walls[e].is_none_or(|w| {
            r.x > w.x && r.y > w.y && r.right() < w.right() && r.bottom() < w.bottom()
        })
    };
    let mut placed = Placed::default();
    let mut unplaced = Vec::new();
    let mut out = vec![EdgeLabels::default(); edges.len()];
    for (e, (edge, route)) in edges.iter().zip(routes).enumerate() {
        let Some(route) = route else { continue };
        // The corners of the route: a label does not hide them
        let cells = route.cells.to_vec();
        let corners: Vec<(usize, usize)> = (1..cells.len().saturating_sub(1))
            .filter(|&k| straight_at(&cells, k).is_none())
            .map(|k| cells[k])
            .collect();
        let wanted = [
            (Place::Middle, edge.labels.middle),
            (Place::Start, edge.labels.start),
            (Place::End, edge.labels.end),
        ];
        for (place, label) in wanted {
            let Some(label) = label else { continue };
            let free = |r: &Rect| {
                within(e, r)
                    && r.right() <= size.w
                    && r.bottom() <= size.h
                    && !placed.near(r)
                    && cells_of(r).all(|c| {
                        c != cells[0]
                            && c != cells[cells.len() - 1]
                            && !corners.contains(&c)
                            && occupied.is_free_for(c, e)
                    })
            };
            match candidates(&cells, place, label).find(free) {
                Some(rect) => {
                    placed.add(rect);
                    *out[e].at_mut(place) = Some(rect);
                }
                None => unplaced.push(Unplaced {
                    edge: e,
                    place,
                    size: label,
                    row: false,
                    note: None,
                }),
            }
        }
    }
    // After all labels with room, a label without room gets a fallback:
    // beside its own line (or centered on it), in a row with no other
    // fallback label near it (`near_in_row`). It can cover other routes,
    // but not a box or a label. The rows go from the start of the route,
    // so their order follows the order of the edges. A label without such
    // a row gets a footnote marker, and the retry grows its gap.
    // The fallback rectangles so far. A row is taken only near them.
    let mut rows: Vec<Rect> = Vec::new();
    let mut notes = notes_before;
    for u in &mut unplaced {
        let Some(route) = &routes[u.edge] else {
            continue;
        };
        let cells = &route.cells.to_vec();
        let ends = [cells[0], cells[cells.len() - 1]];
        let s = u.size;
        let anchors: Vec<usize> = match u.place {
            Place::Middle => (0..cells.len()).collect(),
            Place::Start => (0..cells.len().min(NEAR_END + 1)).collect(),
            Place::End => (cells.len().saturating_sub(NEAR_END + 1)..cells.len())
                .rev()
                .collect(),
        };
        // After the line, before it (ending next to it), or centered on it
        let beside = |&(x, y): &(usize, usize)| {
            let top = y.saturating_sub((s.h.saturating_sub(1)) / 2);
            [
                Some(Rect::new(x + 1, top, s.w, s.h)),
                x.checked_sub(s.w).map(|x| Rect::new(x, top, s.w, s.h)),
                Some(on_route((x, y), s)),
            ]
        };
        // A fallback can stand outside the layout, which then grows.
        let fits = |r: &Rect| {
            within(u.edge, r)
                && !placed.near(r)
                && !rows.iter().any(|o| near_in_row(o, r))
                && cells_of(r).all(|c| {
                    c.0 >= size.w || c.1 >= size.h || (!ends.contains(&c) && occupied.is_open(c))
                })
        };
        let found = anchors
            .iter()
            .flat_map(|&k| beside(&cells[k]))
            .flatten()
            .find(fits);
        u.row = found.is_some();
        // Without such a row: a footnote marker `[n]` beside the route, on
        // free cells (it covers no route), and the text in a list below
        // the drawing (the plugin draws the list).
        // `strict`: inside the group of the edge (R8). A marker outside it
        // is better than a label on a box, so the last try leaves it.
        let marker = |strict: bool| {
            let within = |e: usize, r: &Rect| !strict || within(e, r);
            let m = Size::new((notes + 1).to_string().len() + 2, 1);
            // A marker can stand outside the layout, which then grows. It
            // takes free cells; if none are free, cells of other routes.
            let outside = |c: (usize, usize)| c.0 >= size.w || c.1 >= size.h;
            let free = |r: &Rect| {
                within(u.edge, r)
                    && !placed.near(r)
                    && cells_of(r).all(|c| outside(c) || occupied.is_free(c))
            };
            let open = |r: &Rect| {
                within(u.edge, r)
                    && !placed.near(r)
                    && cells_of(r)
                        .all(|c| outside(c) || (!ends.contains(&c) && occupied.is_open(c)))
            };
            // The spots beside the route first, then farther away, until
            // the spots leave the layout (where they are free).
            let spot = |d: usize| -> Vec<Rect> {
                (0..cells.len())
                    .flat_map(|k| {
                        let (x, y) = cells[k];
                        [
                            Some(Rect::new(x + d, y, m.w, 1)),
                            (x + 1)
                                .checked_sub(m.w + d)
                                .map(|x| Rect::new(x, y, m.w, 1)),
                            y.checked_sub(d).map(|y| Rect::new(x, y, m.w, 1)),
                            Some(Rect::new(x, y + d, m.w, 1)),
                        ]
                    })
                    .flatten()
                    .collect()
            };
            let near = spot(1);
            near.iter()
                .find(|r| free(r))
                .or_else(|| near.iter().find(|r| open(r)))
                .copied()
                .or_else(|| {
                    (2..=size.w.max(size.h) + 1).find_map(|d| spot(d).into_iter().find(|r| free(r)))
                })
        };
        let found = match found {
            Some(rect) => Some(rect),
            None => marker(true).or_else(|| marker(false)).inspect(|_| {
                notes += 1;
                u.note = Some(notes);
            }),
        };
        let rect = found.unwrap_or_else(|| {
            let (x, y) = cells[cells.len() / 2];
            Rect::new(
                (x + 1).min(size.w.saturating_sub(s.w)),
                y.min(size.h.saturating_sub(s.h)),
                s.w,
                s.h,
            )
        });
        if u.row {
            rows.push(rect);
        }
        placed.add(rect);
        *out[u.edge].at_mut(u.place) = Some(rect);
    }
    (out, unplaced)
}

/// True if two rectangles share a row and stand less than 2 columns apart
/// (or overlap) in it: two fallback labels so near need rows of their own.
fn near_in_row(a: &Rect, b: &Rect) -> bool {
    a.y < b.bottom() && b.y < a.bottom() && a.x < b.right() + 2 && b.x < a.right() + 2
}

/// The side of a tile of the label index
const TILE: usize = 16;

/// The placed labels, in tiles of `TILE` x `TILE` cells, so that a test
/// reads only the labels near a rectangle (a fan of n labelled edges was
/// quadratic)
#[derive(Default)]
struct Placed {
    rects: Vec<Rect>,
    tiles: FastMap<(usize, usize), Vec<usize>>,
}

impl Placed {
    /// The tiles that `r` touches
    fn tiles_of(r: &Rect) -> impl Iterator<Item = (usize, usize)> {
        let (x0, x1) = (r.x / TILE, (r.right().max(1) - 1) / TILE);
        let (y0, y1) = (r.y / TILE, (r.bottom().max(1) - 1) / TILE);
        (y0..=y1).flat_map(move |ty| (x0..=x1).map(move |tx| (tx, ty)))
    }

    fn add(&mut self, r: Rect) {
        let k = self.rects.len();
        self.rects.push(r);
        for t in Self::tiles_of(&r) {
            self.tiles.entry(t).or_default().push(k);
        }
    }

    /// True if `r` overlaps a placed label, or stands in its row with no
    /// free cell between them (R2)
    fn near(&self, r: &Rect) -> bool {
        self.overlaps(&Rect::new(r.x.saturating_sub(1), r.y, r.w + 2, r.h))
    }

    fn overlaps(&self, r: &Rect) -> bool {
        Self::tiles_of(r)
            .filter_map(|t| self.tiles.get(&t))
            .flatten()
            .any(|&k| overlaps(&self.rects[k], r))
    }
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn cells_of(r: &Rect) -> impl Iterator<Item = (usize, usize)> + '_ {
    (r.y..r.bottom()).flat_map(move |y| (r.x..r.right()).map(move |x| (x, y)))
}

/// The rectangles to try for one label, best first.
///
/// The anchors are the cells of the route: near the middle for a
/// middle label, near the end for a start or end label. A middle label
/// tries its route first, then the sides. A start or end label tries the
/// sides first, so that it does not hide the line next to the box, and its
/// route last.
fn candidates<'a>(
    cells: &'a [(usize, usize)],
    place: Place,
    s: Size,
) -> impl Iterator<Item = Rect> + 'a {
    let n = cells.len();
    // Each cell of the route is an anchor: a label beside an end cell does
    // not cover it. A label on an end cell fails the test of free cells.
    let inner: Vec<usize> = match place {
        Place::Middle => {
            let mut k: Vec<usize> = (0..n).collect();
            k.sort_by_key(|&k| (k.abs_diff(n / 2), k));
            k
        }
        Place::Start => (0..n.min(NEAR_END + 1)).collect(),
        Place::End => (n.saturating_sub(NEAR_END + 1)..n).rev().collect(),
    };
    // A start or end label tries its route too, after all the sides.
    let last: Vec<Rect> = match place {
        Place::Middle => Vec::new(),
        _ => inner.iter().map(|&k| on_route(cells[k], s)).collect(),
    };
    let anchors = inner.into_iter().take(ANCHORS);
    anchors
        .flat_map(move |k| {
            let (x, y) = cells[k];
            let half_w = (s.w.saturating_sub(1)) / 2;
            let half_h = (s.h.saturating_sub(1)) / 2;
            let on = on_route((x, y), s);
            let right = Rect::new(x + 1, y.saturating_sub(half_h), s.w, s.h);
            let left = x
                .checked_sub(s.w)
                .map(|lx| Rect::new(lx, y.saturating_sub(half_h), s.w, s.h));
            let below = Rect::new(x.saturating_sub(half_w), y + 1, s.w, s.h);
            let above = y
                .checked_sub(s.h)
                .map(|ay| Rect::new(x.saturating_sub(half_w), ay, s.w, s.h));
            // The sides across the line first: beside a vertical line, a label
            // stands at the right or left; beside a horizontal line, below or
            // above.
            let sides: Vec<Option<Rect>> = match straight_at(cells, k) {
                Some(Axis::Down) => vec![Some(right), left],
                Some(Axis::Across) => vec![Some(below), above],
                None => vec![Some(right), left, Some(below), above],
            };
            let first = (place == Place::Middle).then_some(on);
            first.into_iter().chain(sides.into_iter().flatten())
        })
        .chain(last)
}

/// The rectangle of size `s` centered on route cell `(x, y)`
fn on_route((x, y): (usize, usize), s: Size) -> Rect {
    let half_w = (s.w.saturating_sub(1)) / 2;
    let half_h = (s.h.saturating_sub(1)) / 2;
    Rect::new(x.saturating_sub(half_w), y.saturating_sub(half_h), s.w, s.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_middle_label_tries_the_middle_of_the_route_first() {
        let cells: Vec<(usize, usize)> = (0..9).map(|y| (5, y)).collect();
        let first = candidates(&cells, Place::Middle, Size::new(3, 1)).next();
        assert_eq!(first, Some(Rect::new(4, 4, 3, 1)));
    }

    #[test]
    fn an_end_label_stands_beside_the_route_near_the_end() {
        let cells: Vec<(usize, usize)> = (0..9).map(|y| (5, y)).collect();
        let first = candidates(&cells, Place::End, Size::new(2, 1)).next();
        assert_eq!(first, Some(Rect::new(6, 8, 2, 1)));
    }

    #[test]
    fn an_end_label_stays_near_its_end() {
        let cells: Vec<(usize, usize)> = (0..40).map(|y| (5, y)).collect();
        let end = &cells[40 - (NEAR_END + 1)..];
        for r in candidates(&cells, Place::End, Size::new(2, 1)) {
            assert!(end.iter().any(|&c| super::super::touches(&r, c)), "{r:?}");
        }
    }
}
