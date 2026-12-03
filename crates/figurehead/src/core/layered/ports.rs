//! Stage 6: the port cell of each edge end.
//!
//! The columns here are across the ranks, in the frame of a top-down
//! layout (see `frame`). For each node, each of its two rank sides gets
//! the edges at that side, sorted by the column of the far unit. If the
//! side has a cell for each edge, each edge gets its own cell, spread
//! along the side. If not, the edges that may share a line (the same end
//! at this node and the same look) take one cell together: one arrow
//! (decision R-D1, choice c).

use super::acyclic::Look;
use super::frame::Frame;
use super::normalize::Layered;
use super::position::Positioned;
use crate::core::graph::{Graph, Span};

/// The output of stage 6
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ported {
    pub positioned: Positioned,
    /// The port column of each dag edge at its upper end and at its lower end
    pub ends: Vec<(usize, usize)>,
    /// The dag edges that share a port cell, but may not share it: their
    /// side has too few cells (see `need`)
    pub crowded: Vec<usize>,
}

pub(crate) fn ports(positioned: Positioned, graph: &Graph) -> Ported {
    let frame = Frame::of(graph.direction);
    let l = &positioned.ordered.layered;
    let x = &positioned.x;
    let mut ends: Vec<(usize, usize)> = l.edges.iter().map(|e| (x[e.from], x[e.to])).collect();
    let mut crowded = Vec::new();
    for (v, sides) in at_sides(l).iter_mut().enumerate() {
        let left = x[v] - l.width[v] / 2;
        let [below, above] = sides;
        for (lower, items) in [(true, below), (false, above)] {
            items.sort_by_key(|&(k, far)| (x[far], k));
            let span = *graph.nodes[v]
                .ports
                .get(if lower { frame.lower } else { frame.upper });
            let cells = span.end.saturating_sub(span.start);
            // Each group of items takes one cell.
            let groups: Vec<Vec<usize>> = if items.len() <= cells {
                items.iter().map(|&(k, _)| vec![k]).collect()
            } else {
                merged(l, items, lower)
            };
            if groups.len() > cells {
                crowded.extend(items.iter().map(|&(k, _)| k));
            }
            for (g, group) in groups.iter().enumerate() {
                let column = left + offset(span, g, groups.len());
                for &k in group {
                    if lower {
                        ends[k].0 = column;
                    } else {
                        ends[k].1 = column;
                    }
                }
            }
        }
    }
    crowded.sort_unstable();
    crowded.dedup();
    Ported {
        positioned,
        ends,
        crowded,
    }
}

/// The number of cells that the lower side and the upper side of each
/// node need at least: one for each group of edges that can share a cell
pub(crate) fn need(l: &Layered) -> Vec<[usize; 2]> {
    at_sides(l)
        .iter()
        .map(|[below, above]| [merged(l, below, true).len(), merged(l, above, false).len()])
        .collect()
}

/// The visible edges at the lower side and at the upper side of each
/// node, as (dag edge, far unit)
fn at_sides(l: &Layered) -> Vec<[Vec<(usize, usize)>; 2]> {
    let mut sides = vec![[Vec::new(), Vec::new()]; l.nodes];
    for (k, (e, chain)) in l.edges.iter().zip(&l.chains).enumerate() {
        if e.visible {
            sides[e.from][0].push((k, chain[1]));
            sides[e.to][1].push((k, chain[chain.len() - 2]));
        }
    }
    sides
}

/// The items of one side in groups: the edges with the same end at this
/// node and the same look share one cell. An edge that does not share is
/// alone. A group stands at the mean place of its items, so that its
/// lines cross few others.
fn merged(l: &Layered, items: &[(usize, usize)], lower: bool) -> Vec<Vec<usize>> {
    // (key, places of the items) of each group. The key: true at the start
    // of the graph edge, and the look.
    let mut groups: Vec<(Option<Key>, Vec<usize>)> = Vec::new();
    for (i, &(k, _)) in items.iter().enumerate() {
        let e = &l.edges[k];
        // The end of the graph edge at this node: its start or its end
        let key = e.share.map(|look| (e.reversed != lower, look));
        match groups.iter_mut().find(|g| key.is_some() && g.0 == key) {
            Some(g) => g.1.push(i),
            None => groups.push((key, vec![i])),
        }
    }
    // The mean place `sum / count`, compared as integers; then the first place
    let mean = |g: &(Option<Key>, Vec<usize>)| (g.1.iter().sum::<usize>(), g.1.len());
    groups.sort_by(|a, b| {
        let ((sa, na), (sb, nb)) = (mean(a), mean(b));
        (sa * nb).cmp(&(sb * na)).then(a.1[0].cmp(&b.1[0]))
    });
    groups
        .into_iter()
        .map(|g| g.1.into_iter().map(|i| items[i].0).collect())
        .collect()
}

/// The end of an edge at a node (true: its start) and its look
type Key = (bool, Look);

/// The offset of cell `i` of `count` cells, spread along `span`. With more
/// cells than the span holds, two cells can get the same offset.
fn offset(span: Span, i: usize, count: usize) -> usize {
    let len = span.end.saturating_sub(span.start);
    span.start + ((2 * i + 1) * len) / (2 * count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cells_spread_along_the_side() {
        let span = Span { start: 2, end: 8 };
        assert_eq!(offset(span, 0, 1), 5);
        let three: Vec<_> = (0..3).map(|i| offset(span, i, 3)).collect();
        assert_eq!(three, [3, 5, 7]);
        let six: Vec<_> = (0..6).map(|i| offset(span, i, 6)).collect();
        assert_eq!(six, [2, 3, 4, 5, 6, 7]);
    }
}
