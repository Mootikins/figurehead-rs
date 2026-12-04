//! Stages 9 and 10: the rows of the ranks and the gaps, and the cells of
//! each route.
//!
//! Each rank is as high as its highest box or middle label, and each box
//! and label stands in the middle of its rank. A rank of dummies only has
//! no row. Each gap has a free row, a row for each track, and a free row,
//! so that each line leaves its box straight. A start or end label stands
//! next to its port, under (or over) its box: the free rows of the gap
//! grow to hold it. The route of an edge goes down from its port, through
//! its segments and the columns of its dummies, to the port at its lower
//! end. A middle label covers its own line, in the middle of its rank.

use super::channels::Channeled;
use super::frame::Frame;
use crate::core::graph::{
    EdgeId, EdgeLabels, Graph, GroupBox, Item, Layout, Path, Route, Rule, Side, Size, Violation,
};
use crate::core::Rect;

pub(crate) fn paths(channeled: Channeled, graph: &Graph) -> Layout {
    let frame = Frame::of(graph.direction);
    let ported = &channeled.ported;
    let l = &ported.positioned.ordered.layered;
    let x = &ported.positioned.x;
    let nest = &l.nest;
    // The size along the ranks of a rank node. The border of a group with
    // its title: the title rows, or the title along the left wall.
    let along = |v: usize| match nest.border(v) {
        Some((g, _)) if v == nest.title_unit(g) => {
            let title = nest.title[g];
            if nest.title_on_wall {
                1 + title.w
            } else {
                title.h.max(1)
            }
        }
        Some(_) => 1,
        None => frame.size(graph.nodes[v].size).1,
    };

    // Each rank has three parts: the bottom borders of groups in its first
    // row, then its boxes and middle labels, then the top borders of
    // groups (and their titles). Thus a label never covers a border.
    let mut bottoms = vec![0; l.ranks];
    let mut middle = vec![0; l.ranks];
    let mut tops = vec![0; l.ranks];
    let mut boxes = vec![false; l.ranks];
    for v in 0..l.nodes {
        let r = l.rank[v];
        match nest.border(v) {
            Some((_, true)) => tops[r] = tops[r].max(along(v)),
            Some((_, false)) => bottoms[r] = bottoms[r].max(along(v)),
            None => middle[r] = middle[r].max(along(v)),
        }
        boxes[r] |= v < nest.nodes;
    }
    for (e, unit) in l.edges.iter().zip(&l.labels) {
        if let (Some(u), Some((_, h))) = (*unit, e.labels.middle) {
            middle[l.rank[u]] = middle[l.rank[u]].max(h);
        }
    }
    let height: Vec<usize> = (0..l.ranks)
        .map(|r| bottoms[r] + middle[r] + tops[r])
        .collect();
    // The offset of a box or a middle label of `h` rows in its rank
    let offset = |r: usize, h: usize| bottoms[r] + (middle[r] - h) / 2;
    // The offset of a rank node in its rank: a top border stands at the
    // end of its rank, next to the members, and a bottom border at its start.
    let inset = |v: usize| {
        let r = l.rank[v];
        match nest.border(v) {
            Some((_, true)) => height[r] - along(v),
            Some((_, false)) => 0,
            None => offset(r, along(v)),
        }
    };
    // The free rows at the top and at the bottom of each gap, at least 1:
    // a start or end label needs its rows below (or above) its box, less
    // the free rows of the rank there.
    let mut above = vec![1; l.ranks];
    let mut below = vec![1; l.ranks];
    for e in l.edges.iter().filter(|e| e.visible) {
        let free = inset;
        if let Some((_, h)) = e.label_at(true) {
            let lower_free = height[l.rank[e.from]] - along(e.from) - free(e.from);
            let r = l.rank[e.from];
            above[r] = above[r].max(h.saturating_sub(lower_free));
        }
        if let Some((_, h)) = e.label_at(false) {
            let r = l.rank[e.to] - 1;
            below[r] = below[r].max(h.saturating_sub(free(e.to)));
        }
    }
    // The self loops of a node go down below it, one row for each loop,
    // and one more. After the last rank, these rows end the layout.
    let mut tail = 0;
    for v in 0..l.nodes {
        if l.looped[v] > 0 {
            let r = l.rank[v];
            let lower_free = height[r] - along(v) - inset(v);
            let rows = (1 + l.looped[v]).saturating_sub(lower_free);
            above[r] = above[r].max(rows);
            if r + 1 == l.ranks {
                tail = tail.max(rows);
            }
        }
    }
    // The first row of each rank and of the tracks of each gap
    let mut top = vec![0; l.ranks];
    let mut first_track = vec![0; l.ranks];
    let mut row = 0;
    for r in 0..l.ranks {
        top[r] = row;
        row += height[r];
        if r + 1 < l.ranks {
            first_track[r] = row + above[r];
            // At least one row between the two free parts, so that a start
            // label and an end label keep a free cell between them
            let rows = above[r] + channeled.gaps[r].tracks.max(1) + below[r];
            // A rank without a node (labels and dummies only) is half of a
            // gap: the gaps on its two sides take half of the rank gap.
            let gap = if boxes[r] && boxes[r + 1] {
                graph.spacing.rank_gap
            } else {
                graph.spacing.rank_gap / 2
            };
            row += gap.max(rows);
        }
    }
    let rows = row + tail;
    let node_top = |v: usize| top[l.rank[v]] + inset(v);
    // A frame rectangle in the drawing: `size` is the size in the drawing
    let rect = |(left, row): (usize, usize), size: Size| {
        let (wa, ha) = frame.size(size);
        let a = frame.cell((left, row), rows);
        let b = frame.cell((left + wa - 1, row + ha - 1), rows);
        Rect::new(a.0.min(b.0), a.1.min(b.1), size.w, size.h)
    };

    // The route of each dag edge. The cells of one route at a time exist:
    // the routes keep only their corners.
    let mut edges = vec![None; graph.edges.len()];
    let mut columns = 0;
    let mut cells = Vec::new();
    for (k, (e, chain)) in l.edges.iter().zip(&l.chains).enumerate() {
        if !e.visible {
            continue;
        }
        // From the upper end to the lower end
        cells.clear();
        cells.push((ported.ends[k].0, node_top(e.from) + along(e.from)));
        for (i, &s) in channeled.steps[k].iter().enumerate() {
            let r = l.rank[chain[i]];
            for run in &channeled.gaps[r].segments[s].runs {
                go(&mut cells, (run.from, first_track[r] + run.track));
                go(&mut cells, (run.to, first_track[r] + run.track));
            }
            let next = chain[i + 1];
            let end = if next < l.nodes {
                node_top(next) - 1
            } else {
                top[r + 1] + height[r + 1] - 1
            };
            go(&mut cells, (ported.column(k, i + 1), end));
        }
        columns = cells.iter().fold(columns, |c, &(x, _)| c.max(x + 1));
        cells.iter_mut().for_each(|c| *c = frame.cell(*c, rows));
        let mut toward = (frame.upper, frame.lower);
        if e.reversed {
            cells.reverse();
            toward = (frame.lower, frame.upper);
        }
        // The labels: beside the port, under the upper box or over the
        // lower box; the middle label on its dummy
        let sizes = &graph.edges[e.edge.0].labels;
        let beside = |upper: bool, size: Size| {
            if upper {
                let row = node_top(e.from) + along(e.from);
                rect((ported.ends[k].0 + 1, row), size)
            } else {
                let row = node_top(e.to) - frame.size(size).1;
                rect((ported.ends[k].1 + 1, row), size)
            }
        };
        let labels = EdgeLabels {
            start: sizes.start.map(|size| beside(!e.reversed, size)),
            middle: sizes.middle.zip(l.labels[k]).map(|(size, u)| {
                let (wa, ha) = frame.size(size);
                let r = l.rank[u];
                rect((x[u] - wa / 2, top[r] + offset(r, ha)), size)
            }),
            end: sizes.end.map(|size| beside(e.reversed, size)),
        };
        edges[e.edge.0] = Some(Route {
            cells: Path::from_cells(&cells),
            labels,
            reversed: e.reversed,
            fallback: false,
            toward,
        });
    }

    let nodes: Vec<Rect> = (0..graph.nodes.len())
        .map(|v| {
            let wa = frame.size(graph.nodes[v].size).0;
            columns = columns.max(x[v] - wa / 2 + wa);
            rect((x[v] - wa / 2, node_top(v)), graph.nodes[v].size)
        })
        .collect();
    // The labels stay inside the columns of their units, except a start
    // or end label, which stays inside the columns of its box.
    for u in l.labels.iter().flatten() {
        columns = columns.max(x[*u] - l.width[*u] / 2 + l.width[*u]);
    }
    // The frame of each group: its walls, the border row of its top unit
    // and of its bottom unit. The title stands after the top left corner
    // in the drawing.
    let mut walls = vec![(0, 0); nest.parent.len()];
    for (k, &(g, right)) in l.wall.iter().enumerate() {
        let column = x[l.walls + k];
        if right {
            walls[g].1 = column;
        } else {
            walls[g].0 = column;
        }
    }
    let groups: Vec<GroupBox> = walls
        .iter()
        .enumerate()
        .map(|(g, &(left, right))| {
            columns = columns.max(right + 1);
            let first = node_top(nest.top(g));
            let last = node_top(nest.bottom(g)) + along(nest.bottom(g)) - 1;
            let rect = rect(
                (left, first),
                frame.extent(right + 1 - left, last + 1 - first),
            );
            let title = nest.title[g];
            let title = if title.w == 0 {
                Rect::new(rect.x, rect.y, 0, 0)
            } else {
                Rect::new(rect.x + 1, rect.y, title.w, title.h)
            };
            GroupBox {
                rect,
                title,
                dividers: Vec::new(),
            }
        })
        .collect();

    // The line of each note: across, from the note to its target, in a
    // row where both boxes have a port. The rows of the rank where both
    // boxes are, from the middle out
    let mut unplaced = Vec::new();
    for note in &l.notes {
        let side = |v: usize, after: bool| *graph.nodes[v].ports.get(frame.across_side(after));
        let (first, last) = if note.after {
            (note.target, note.node)
        } else {
            (note.node, note.target)
        };
        let from = x[first] - l.width[first] / 2 + l.width[first];
        let to = x[last] - l.width[last] / 2;
        let rows_of = |v: usize| node_top(v)..node_top(v) + along(v);
        let (a, b) = (rows_of(note.node), rows_of(note.target));
        let (lo, hi) = (a.start.max(b.start), a.end.min(b.end));
        // The offset of a frame row along the side of box `v` in the drawing
        let offset = |v: usize, row: usize, after: bool| {
            let cell = frame.cell((if after { from } else { to - 1 }, row), rows);
            let r = nodes[v];
            match frame.across_side(after) {
                Side::Left | Side::Right => cell.1.wrapping_sub(r.y),
                Side::Top | Side::Bottom => cell.0.wrapping_sub(r.x),
            }
        };
        let fits = |row: usize| {
            side(first, true).contains(offset(first, row, true))
                && side(last, false).contains(offset(last, row, false))
        };
        let middle = (lo + hi) / 2;
        let row = (0..hi.saturating_sub(lo))
            .flat_map(|d| [middle.checked_sub(d), Some(middle + d)])
            .flatten()
            .find(|&r| (lo..hi).contains(&r) && fits(r));
        let Some(row) = row.filter(|_| to > from) else {
            unplaced.push(note.edge);
            continue;
        };
        let mut cells: Vec<(usize, usize)> =
            (from..to).map(|c| frame.cell((c, row), rows)).collect();
        let mut toward = (frame.across_side(false), frame.across_side(true));
        if note.after {
            cells.reverse();
            toward = (toward.1, toward.0);
        }
        edges[note.edge.0] = Some(Route {
            cells: Path::from_cells(&cells),
            labels: EdgeLabels::default(),
            reversed: false,
            fallback: false,
            toward,
        });
    }

    // The self loops of each node, the innermost first: down from the last
    // port of the lower side, across after the box, and back in at the
    // lowest free port of its side after it
    let mut nth = vec![0; l.nodes];
    for &(v, edge) in l.loops.iter().filter(|e| graph.edges[e.1 .0].visible) {
        let i = nth[v];
        nth[v] += 1;
        let (wa, ha) = frame.size(graph.nodes[v].size);
        let (left, top) = (x[v] - wa / 2, node_top(v));
        let (right, bottom) = (left + wa - 1, top + ha - 1);
        let lower = graph.nodes[v].ports.get(frame.lower);
        let Some(port) = (lower.end.checked_sub(1 + i))
            .filter(|&p| p >= lower.start)
            .map(|p| left + p)
        else {
            unplaced.push(edge);
            continue;
        };
        // The frame rows of the ports of the side after the box, from the
        // lower side up
        let side = frame.across_side(true);
        let r = nodes[v];
        let span = *graph.nodes[v].ports.get(side);
        let mut backs: Vec<usize> = (span.start..span.end)
            .map(|o| {
                let cell = match side {
                    Side::Right => (r.right(), r.y + o),
                    _ => (r.x + o, r.bottom()),
                };
                frame.uncell(cell, rows).1
            })
            .collect();
        backs.sort_unstable_by(|a, b| b.cmp(a));
        let Some(&back) = backs.get(i) else {
            unplaced.push(edge);
            continue;
        };
        let column = right + 2 + i;
        let below = bottom + 2 + i;
        let mut cells = vec![(port, bottom + 1)];
        go(&mut cells, (port, below));
        go(&mut cells, (column, below));
        go(&mut cells, (column, back));
        go(&mut cells, (right + 1, back));
        columns = columns.max(column + 1);
        let cells: Vec<(usize, usize)> = cells.into_iter().map(|c| frame.cell(c, rows)).collect();
        edges[edge.0] = Some(Route {
            cells: Path::from_cells(&cells),
            labels: EdgeLabels::default(),
            reversed: false,
            fallback: false,
            toward: (frame.lower, side),
        });
    }

    // The routes obey the rules by construction, except at a crowded side
    // and for an edge without a route.
    let violation = |rule: Rule, edge: EdgeId| Violation {
        rule,
        item: Item::Edge(edge),
        other: None,
    };
    let crowded = ported
        .crowded
        .iter()
        .map(|&k| violation(Rule::SharedCell, l.edges[k].edge));
    let lost = l
        .unranked
        .iter()
        .chain(&unplaced)
        .map(|&e| violation(Rule::Path, e));
    let violations = crowded.chain(lost).collect();
    Layout {
        size: frame.extent(columns, rows),
        nodes,
        groups,
        edges,
        violations,
        fallbacks: Vec::new(),
    }
}

/// Add the cells from the last cell of `cells` to `to`, on one axis
fn go(cells: &mut Vec<(usize, usize)>, to: (usize, usize)) {
    let mut at = *cells.last().expect("a route starts with one cell");
    debug_assert!(at.0 == to.0 || at.1 == to.1, "a step on one axis");
    while at != to {
        at = (step(at.0, to.0), step(at.1, to.1));
        cells.push(at);
    }
}

fn step(from: usize, to: usize) -> usize {
    match from.cmp(&to) {
        std::cmp::Ordering::Less => from + 1,
        std::cmp::Ordering::Equal => from,
        std::cmp::Ordering::Greater => from - 1,
    }
}
