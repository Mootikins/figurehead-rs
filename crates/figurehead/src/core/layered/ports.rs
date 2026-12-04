//! Stage 6: the port cell of each edge end.
//!
//! The columns here are across the ranks, in the frame of a top-down
//! layout (see `frame`). For each node, each of its two rank sides gets
//! the edges at that side, sorted by the column of the far unit. If the
//! side has a cell for each edge, each edge gets its own cell, spread
//! along the side. If not, the edges that may share a line (the same end
//! at this node and the same look) take one cell together: one arrow
//! (decision R-D1, choice c).
//!
//! A start or an end label stands beside its port, on the side away from
//! the box, in the cells after the port column. On a side with such a
//! label, each edge has its own cell, and the cells after each port hold
//! its label: the ports and their labels stay inside the span.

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
    /// The ends of each dag edge (upper, lower) on a side of its node
    /// across the ranks (see `overflow`): (true: the side after the node,
    /// the place from the inside). Place 0 has the column after the one
    /// next to the node, and the row nearest the rank side of the end.
    pub aside: Vec<[Option<(bool, usize)>; 2]>,
}

pub(crate) fn ports(positioned: Positioned, graph: &Graph) -> Ported {
    let frame = Frame::of(graph.direction);
    let l = &positioned.ordered.layered;
    let x = &positioned.x;
    let mut ends: Vec<(usize, usize)> = l.edges.iter().map(|e| (x[e.from], x[e.to])).collect();
    let mut crowded = Vec::new();
    let mut aside = vec![[None; 2]; l.edges.len()];
    // A note takes its side of its target, and the self loops take the
    // side after the box, or before it (`loop_before`).
    let mut taken = vec![[false; 2]; l.nodes];
    for note in l.notes.iter().filter(|n| n.group.is_none()) {
        taken[note.target][usize::from(note.after)] = true;
    }
    for (v, t) in taken.iter_mut().enumerate() {
        if l.looped[v] > 0 {
            t[usize::from(!l.loop_before[v])] = true;
        }
    }
    for (v, sides) in at_sides(l).iter_mut().enumerate() {
        let left = x[v] - l.width[v] / 2;
        let [below, above] = sides;
        // The free cells of the sides before and after a graph node
        let mut room = l.cells.get(v).map_or([0, 0], |c| [c[2], c[3]]);
        for (r, &t) in room.iter_mut().zip(&taken[v]) {
            if t {
                *r = 0;
            }
        }
        for (lower, items) in [(true, below), (false, above)] {
            items.sort_by_key(|&(k, far)| (x[far], k));
            // A top or bottom unit of a group takes edges on all its cells.
            let span = match graph.nodes.get(v) {
                Some(node) => *node
                    .ports
                    .get(if lower { frame.lower } else { frame.upper }),
                None => Span {
                    start: 0,
                    end: l.width[v],
                },
            };
            // The self loops and their start labels take the last cells of
            // the lower side, or its first cells if they go around the side
            // before the box.
            let loops = if lower {
                l.looped[v] + l.loop_start[v]
            } else {
                0
            };
            let span = match l.loop_before[v] {
                true => Span {
                    start: (span.start + loops).min(span.end),
                    ..span
                },
                false => Span {
                    end: span.end.saturating_sub(loops),
                    ..span
                },
            };
            // The lines of the far notes (see `Layered::far`) take the first
            // cells and the last cells of the lower side.
            let [first, last] = if lower { l.reach[v] } else { [0, 0] };
            let start = (span.start + first).min(span.end);
            let span = Span {
                start,
                end: span.end.saturating_sub(last).max(start),
            };
            let cells = span.end.saturating_sub(span.start);
            let widths: Vec<usize> = items
                .iter()
                .map(|&(k, _)| label_width(l, k, lower))
                .collect();
            if widths.iter().any(|&w| w > 0) {
                // Each port, then its label
                let need: usize = widths.iter().map(|w| 1 + w).sum();
                if need > cells {
                    crowded.extend(items.iter().map(|&(k, _)| k));
                }
                let mut at = left + span.start + cells.saturating_sub(need) / 2;
                for (&(k, _), w) in items.iter().zip(widths) {
                    if lower {
                        ends[k].0 = at;
                    } else {
                        ends[k].1 = at;
                    }
                    at += 1 + w;
                }
                continue;
            }
            // Each group of items takes one cell.
            let mut groups: Vec<Vec<usize>> = if items.len() <= cells {
                items.iter().map(|&(k, _)| vec![k]).collect()
            } else {
                merged(l, items, lower)
            };
            // The groups without a cell go to the sides across the ranks, from
            // the ends of the row: the group with the farthest far unit first.
            let far = |group: &[usize]| {
                let k = group[0];
                items.iter().find(|i| i.0 == k).map_or(x[v], |i| x[i.1])
            };
            let mut taken: Vec<(bool, Vec<usize>)> = Vec::new();
            while groups.len() > cells && room != [0, 0] {
                let first = x[v].saturating_sub(far(&groups[0]));
                let last = far(&groups[groups.len() - 1]).saturating_sub(x[v]);
                let after = (last > first && room[1] > 0) || room[0] == 0;
                room[usize::from(after)] -= 1;
                let group = if after {
                    groups.pop()
                } else {
                    Some(groups.remove(0))
                };
                taken.extend(group.map(|g| (after, g)));
            }
            for after in [false, true] {
                let side: Vec<&Vec<usize>> = taken
                    .iter()
                    .filter(|t| t.0 == after)
                    .map(|t| &t.1)
                    .collect();
                // The first group taken goes farthest out.
                for (t, group) in side.iter().enumerate() {
                    let place = side.len() - 1 - t;
                    // A line leaves the side straight: one cell across first.
                    let column = if after {
                        left + l.width[v] + 1 + place
                    } else {
                        left - 2 - place
                    };
                    for &k in group.iter() {
                        aside[k][usize::from(!lower)] = Some((after, place));
                        if lower {
                            ends[k].0 = column;
                        } else {
                            ends[k].1 = column;
                        }
                    }
                }
            }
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
        aside,
    }
}

/// The number of cells that the lower side and the upper side of each
/// node need at least: one for each group of edges that can share a cell,
/// or a cell for each edge and each start or end label on the side, and
/// a cell for each self loop on the lower side
pub(crate) fn need(l: &Layered) -> Vec<[usize; 2]> {
    let side = |items: &[(usize, usize)], lower: bool| {
        let widths = items.iter().map(|&(k, _)| label_width(l, k, lower));
        if widths.clone().any(|w| w > 0) {
            widths.map(|w| 1 + w).sum()
        } else {
            merged(l, items, lower).len()
        }
    };
    at_sides(l)
        .iter()
        .enumerate()
        .map(|(v, [below, above])| {
            let far = l.reach[v][0] + l.reach[v][1];
            let loops = l.looped[v] + l.loop_start[v];
            [side(below, true) + loops + far, side(above, false)]
        })
        .collect()
}

/// The edges of each graph node that its lower side and its upper side
/// have no cell for. They meet the node on its sides across the ranks
/// (see `ports`), in columns beside the node.
pub(crate) fn overflow(l: &Layered) -> Vec<[usize; 2]> {
    need(l)
        .iter()
        .zip(&l.cells)
        .map(|(need, cells)| {
            [
                need[0].saturating_sub(cells[0]),
                need[1].saturating_sub(cells[1]),
            ]
        })
        .collect()
}

/// The width of the start or end label of dag edge `k` at its upper end
/// (on the lower side of its node) or at its lower end
fn label_width(l: &Layered, k: usize, lower: bool) -> usize {
    l.edges[k].label_at(lower).map_or(0, |(across, _)| across)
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
