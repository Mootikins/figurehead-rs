//! The label stage: a rectangle for each label of each routed edge.
//!
//! A label stands on free cells (see `Occupied`): no box, border, title,
//! other route or other label. It can cover its own route, as an inline
//! flowchart label does, but not its own end cells, which hold the marks.
//!
//! - A middle label stands on its route or beside it, as near to the
//!   middle cell of the route as possible.
//! - A start or end label stands beside its route, near that end.
//!
//! A label without room goes to the retry of `layout`, which grows the gap
//! of the label.

use super::{straight_at, Axis, Edge, EdgeLabels, Occupied, Rect, Route, Size};

/// The most route cells that the stage tries for one label
const ANCHORS: usize = 64;

/// The cells near an end where a start or end label can stand
const NEAR_END: usize = 6;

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
}

/// Find a rectangle for each requested label of each routed edge.
///
/// `size` is the size of the layout. The result has the labels of each
/// edge, and each label without room.
pub(crate) fn place_labels(
    edges: &[Edge],
    routes: &[Option<Route>],
    occupied: &Occupied,
    size: Size,
) -> (Vec<EdgeLabels<Rect>>, Vec<Unplaced>) {
    let mut placed: Vec<Rect> = Vec::new();
    let mut unplaced = Vec::new();
    let mut out = vec![EdgeLabels::default(); edges.len()];
    for (e, (edge, route)) in edges.iter().zip(routes).enumerate() {
        let Some(route) = route else { continue };
        let wanted = [
            (Place::Middle, edge.labels.middle),
            (Place::Start, edge.labels.start),
            (Place::End, edge.labels.end),
        ];
        for (place, label) in wanted {
            let Some(label) = label else { continue };
            let free = |r: &Rect| {
                r.right() <= size.w
                    && r.bottom() <= size.h
                    && placed.iter().all(|p| !overlaps(p, r))
                    && cells_of(r).all(|c| {
                        c != route.cells[0]
                            && c != route.cells[route.cells.len() - 1]
                            && occupied.is_free_for(c, e)
                    })
            };
            match candidates(&route.cells, place, label).find(free) {
                Some(rect) => {
                    placed.push(rect);
                    let slot = match place {
                        Place::Start => &mut out[e].start,
                        Place::Middle => &mut out[e].middle,
                        Place::End => &mut out[e].end,
                    };
                    *slot = Some(rect);
                }
                None => unplaced.push(Unplaced {
                    edge: e,
                    place,
                    size: label,
                }),
            }
        }
    }
    (out, unplaced)
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn cells_of(r: &Rect) -> impl Iterator<Item = (usize, usize)> + '_ {
    (r.y..r.bottom()).flat_map(move |y| (r.x..r.right()).map(move |x| (x, y)))
}

/// The rectangles to try for one label, best first.
///
/// The anchors are the inner cells of the route: near the middle for a
/// middle label, near the end for a start or end label. A middle label
/// tries its route first, then the sides. A start or end label tries only
/// the sides, so that it does not hide the line next to the box.
fn candidates<'a>(
    cells: &'a [(usize, usize)],
    place: Place,
    s: Size,
) -> impl Iterator<Item = Rect> + 'a {
    let n = cells.len();
    let inner: Vec<usize> = match place {
        Place::Middle => {
            let mut k: Vec<usize> = (1..n.saturating_sub(1)).collect();
            k.sort_by_key(|&k| (k.abs_diff(n / 2), k));
            k
        }
        Place::Start => (1..n.saturating_sub(1)).take(NEAR_END).collect(),
        Place::End => (1..n.saturating_sub(1)).rev().take(NEAR_END).collect(),
    };
    inner.into_iter().take(ANCHORS).flat_map(move |k| {
        let (x, y) = cells[k];
        let half_w = (s.w.saturating_sub(1)) / 2;
        let half_h = (s.h.saturating_sub(1)) / 2;
        let on = Rect::new(x.saturating_sub(half_w), y.saturating_sub(half_h), s.w, s.h);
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
        assert_eq!(first, Some(Rect::new(6, 7, 2, 1)));
    }
}
