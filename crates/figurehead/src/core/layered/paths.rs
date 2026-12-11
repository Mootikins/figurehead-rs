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

use super::acyclic::{between, under, Loop, Nest};
use super::channels::Channeled;
use super::frame::Frame;
use crate::core::graph::{
    check, EdgeId, EdgeLabels, Graph, GroupBox, Item, Layout, Path, Route, Rule, Side, Size,
    Violation,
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
    for (v, &r) in l.rank.iter().enumerate().take(l.nodes) {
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
    // The loops of a group come back in the last rank inside its frame,
    // and their labels stand there, one over the other (an empty group:
    // in the gap, see `below`). Two labels in one row keep a free cell
    // between them (LR, RL).
    let space = usize::from(frame.across_y);
    let mut stacked = vec![0; l.nodes];
    for (v, h) in l.loops.iter().filter_map(|l| Some((l.0, l.2.middle?.1))) {
        stacked[v] += if stacked[v] > 0 { space + h } else { h };
    }
    for (v, &h) in stacked.iter().enumerate() {
        if let Some((g, _)) = nest.border(v).filter(|_| l.looped[v] > 0) {
            let r = l.rank[v] - 1;
            // A row for each loop to come back in, and the labels
            if r > l.rank[nest.top(g)] {
                middle[r] = middle[r].max(h).max(l.looped[v]);
            }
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
    let mut has_start_label = vec![false; l.ranks];
    let mut has_end_label = vec![false; l.ranks];
    let mut has_two_marks = vec![false; l.ranks];
    for e in l.edges.iter().filter(|e| e.visible) {
        let free = inset;
        if let Some((_, h)) = e.label_at(true) {
            let lower_free = height[l.rank[e.from]] - along(e.from) - free(e.from);
            let r = l.rank[e.from];
            has_start_label[r] = true;
            above[r] = above[r].max(h.saturating_sub(lower_free));
        }
        if let Some((_, h)) = e.label_at(false) {
            let r = l.rank[e.to] - 1;
            has_end_label[r] = true;
            below[r] = below[r].max(h.saturating_sub(free(e.to)));
        }
        // A 1-cell route cannot carry both a start mark and an end mark (R4).
        let marks = &graph.edges[e.edge.0].marks;
        if marks.start.is_some() && marks.end.is_some() && l.rank[e.from] + 1 == l.rank[e.to] {
            has_two_marks[l.rank[e.from]] = true;
        }
    }
    // The self loops of a node go down below it, under the start labels
    // of the loops (at least one row), one row for each loop. After the
    // last rank, these rows end the layout.
    let mut tail = 0;
    let mut drop = vec![1; l.nodes];
    // The end and middle labels of the loops of a node stand one under
    // the other after the loops, from the row where the outermost comes
    // back.
    let mut label_rows = vec![0; l.nodes];
    // A loop under its node has all its labels under the box.
    let under = under(&l.loops, nest.nodes, &l.notes);
    for ((v, _, labels), &under) in l.loops.iter().zip(&under).filter(|l| l.0 .0 < nest.nodes) {
        let rows = |l: Option<(usize, usize)>| l.map_or(0, |l| l.1 + space);
        let along = |l: Option<(usize, usize)>| l.map_or(0, |l| l.1);
        drop[*v] = drop[*v].max(along(labels.start));
        match under {
            true => {
                drop[*v] = drop[*v].max(along(labels.end)).max(along(labels.middle));
            }
            false => label_rows[*v] += rows(labels.end) + rows(labels.middle),
        }
    }
    // The loops of an empty group come back in the gap inside its frame:
    // a row for each loop, and the rows of the label.
    for (v, &h) in stacked.iter().enumerate() {
        if let Some((g, _)) = nest.border(v).filter(|_| l.looped[v] > 0) {
            let t = l.rank[nest.top(g)];
            if l.rank[v] == t + 1 {
                below[t] = below[t].max(l.looped[v] + 1).max(h + 1);
            }
        }
    }
    for (v, &labels) in label_rows.iter().enumerate() {
        if l.looped[v] > 0 {
            let r = l.rank[v];
            // A loop of a group goes across below the rank of its bottom
            // border: other parts of that rank can stand under the border.
            let lower_free = match nest.border(v) {
                Some(_) => 0,
                None => height[r] - along(v) - inset(v),
            };
            let rows = (drop[v] + l.looped[v])
                .max(labels)
                .saturating_sub(lower_free);
            above[r] = above[r].max(rows);
            if r + 1 == l.ranks {
                tail = tail.max(rows);
            }
        }
    }
    // The lines of the far notes go across in the first rows of the gap
    // after their rank, one row for each, and one more.
    for (v, reach) in l.reach.iter().enumerate() {
        let r = l.rank[v];
        let rows = reach[0].max(reach[1]);
        if rows > 0 {
            above[r] = above[r].max(rows + 1);
            if r + 1 == l.ranks {
                tail = tail.max(rows + 1);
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
            // At least one row between the two free parts when both sides hold
            // labels, or in default (non-compact) spacing. In compact mode
            // (`rank_gap <= 2`) with no horizontal tracks, straight edges only
            // need `above + below` (2 rows between boxes, or 1 row on each side
            // of a middle-label rank).
            let compact_straight = channeled.gaps[r].tracks == 0
                && graph.spacing.rank_gap <= 2
                && !(has_start_label[r] && has_end_label[r]);
            let rows = if compact_straight {
                if graph.spacing.rank_gap <= 1
                    && !has_two_marks[r]
                    && !has_start_label[r]
                    && !has_end_label[r]
                    && above[r] == 1
                    && below[r] == 1
                {
                    1
                } else {
                    let above_need = if !boxes[r] && !has_start_label[r] && above[r] == 1 {
                        0
                    } else {
                        above[r]
                    };
                    let below_need = if !boxes[r + 1] && !has_end_label[r] && below[r] == 1 {
                        0
                    } else {
                        below[r]
                    };
                    (above_need + below_need).max(1)
                }
            } else {
                above[r] + channeled.gaps[r].tracks.max(1) + below[r]
            };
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
    let top_row = |r: usize| top[r];
    // A frame rectangle in the drawing: `size` is the size in the drawing
    let rect = |(left, row): (usize, usize), size: Size| {
        let (wa, ha) = frame.size(size);
        let a = frame.cell((left, row), rows);
        let b = frame.cell((left + wa - 1, row + ha - 1), rows);
        Rect::new(a.0.min(b.0), a.1.min(b.1), size.w, size.h)
    };

    // The walls of each group
    let mut walls = vec![(0, 0); nest.parent.len()];
    for (k, &(g, right)) in l.wall.iter().enumerate() {
        let column = x[l.walls + k];
        if right {
            walls[g].1 = column;
        } else {
            walls[g].0 = column;
        }
    }
    // The frame of group `g`: (left, right, top row, bottom row)
    let frame_of = |g: usize| {
        let (b, t) = (nest.bottom(g), nest.top(g));
        (
            walls[g].0,
            walls[g].1,
            node_top(t),
            node_top(b) + along(b) - 1,
        )
    };

    // The rows (along the ranks) of the port cells of node `v` on its side
    // before or after it, from the upper side to the lower side, and the
    // column next to that side
    let across = |v: usize, after: bool| {
        let size = graph.nodes[v].size;
        let wa = frame.size(size).0;
        let left = x[v] - wa / 2;
        let r = rect((left, node_top(v)), size);
        let side = frame.across_side(after);
        let span = *graph.nodes[v].ports.get(side);
        let mut rows: Vec<usize> = (span.start..span.end)
            .map(|o| {
                // Only the row along the ranks counts here.
                let cell = match side {
                    Side::Right | Side::Left => (r.x, r.y + o),
                    Side::Top | Side::Bottom => (r.x + o, r.y),
                };
                frame.uncell(cell, rows).1
            })
            .collect();
        rows.sort_unstable();
        (rows, if after { left + wa } else { left - 1 })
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
        // An inner edge starts inside the top border, in its title rows.
        let start = match nest.border(e.from) {
            Some((_, true)) => node_top(e.from) + 1,
            _ => node_top(e.from) + along(e.from),
        };
        let mut toward = (frame.upper, frame.lower);
        // An end on a side across the ranks: from the cell next to the box,
        // across to the column of the end, then along it (see `ports`)
        match ported.aside[k][0] {
            Some((after, place)) => {
                let (rows, next_to) = across(e.from, after);
                let row = rows[rows.len() - 1 - place];
                cells.push((next_to, row));
                go(&mut cells, (ported.ends[k].0, row));
                go(&mut cells, (ported.ends[k].0, start));
                toward.0 = frame.across_side(!after);
            }
            None => cells.push((ported.ends[k].0, start)),
        }
        for (i, &s) in channeled.steps[k].iter().enumerate() {
            let r = l.rank[chain[i]];
            for run in &channeled.gaps[r].segments[s].runs {
                go(&mut cells, (run.from, first_track[r] + run.track));
                go(&mut cells, (run.to, first_track[r] + run.track));
            }
            let next = chain[i + 1];
            let end = if matches!(nest.border(next), Some((_, false))) {
                // Inside the bottom border, in its title rows
                node_top(next) + along(next) - 2
            } else if next < l.nodes {
                node_top(next) - 1
            } else {
                top[r + 1] + height[r + 1] - 1
            };
            go(&mut cells, (ported.column(k, i + 1), end));
        }
        if let Some((after, place)) = ported.aside[k][1] {
            let (rows, next_to) = across(e.to, after);
            go(&mut cells, (ported.ends[k].1, rows[place]));
            go(&mut cells, (next_to, rows[place]));
            toward.1 = frame.across_side(!after);
        }
        // A route to a member in place of its group stops at the frame: at
        // the last cell outside it, from the end outside the group.
        let mut ends_cut = None;
        if let Some(g) = e.cut {
            let (left, right, first, last) = frame_of(g);
            let on_frame = |&(c, r): &(usize, usize)| {
                ((c == left || c == right) && (first..=last).contains(&r))
                    || ((r == first || r == last) && (left..=right).contains(&c))
            };
            // The member is the lower end of the dag edge unless the upper
            // end is in the group: then the route leaves the group first.
            let member_below = !nest.within(l.home[e.from], g);
            if member_below {
                let at = cells.iter().position(on_frame).unwrap_or(cells.len());
                ends_cut = Some((cells[at.saturating_sub(1)], cells.get(at).copied(), false));
                cells.truncate(at);
            } else {
                let at = cells.iter().rposition(on_frame).map_or(0, |a| a + 1);
                ends_cut = Some((
                    cells[at.min(cells.len() - 1)],
                    at.checked_sub(1).map(|a| cells[a]),
                    true,
                ));
                cells.drain(..at);
            }
        }
        columns = cells.iter().fold(columns, |c, &(x, _)| c.max(x + 1));
        cells.iter_mut().for_each(|c| *c = frame.cell(*c, rows));
        // At a cut end, the frame is on the side of the cell that the route
        // left out.
        if let Some((end, Some(out), start)) = ends_cut {
            let side = if out.1 > end.1 {
                frame.lower
            } else if out.1 < end.1 {
                frame.upper
            } else {
                frame.across_side(out.0 > end.0)
            };
            if start {
                toward.0 = side;
            } else {
                toward.1 = side;
            }
        }
        if e.reversed {
            cells.reverse();
            toward = (toward.1, toward.0);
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

    // The line of each note: across, from the note to its target
    let mut unplaced = Vec::new();
    for (note, far) in l.notes.iter().zip(&l.far) {
        if let Some(i) = *far {
            // Down from the lower side of the note, across in row `i` of
            // the gap after the rank, and up to the lower side of the target
            let lower = |v: usize| *graph.nodes[v].ports.get(frame.lower);
            let left = |v: usize| x[v] - l.width[v] / 2;
            let (t, n) = (lower(note.target), lower(note.node));
            let port = match note.after {
                true => t.end.checked_sub(1 + i).filter(|&p| p >= t.start),
                false => Some(t.start + i).filter(|&p| p < t.end),
            };
            let Some(port) = port.filter(|_| n.end > n.start) else {
                unplaced.push(note.edge);
                continue;
            };
            let (from, to) = (
                left(note.node) + (n.start + n.end) / 2,
                left(note.target) + port,
            );
            let r = l.rank[note.target];
            let row = top_row(r) + height[r] + 1 + i;
            let mut cells = vec![(from, node_top(note.node) + along(note.node))];
            go(&mut cells, (from, row));
            go(&mut cells, (to, row));
            go(&mut cells, (to, node_top(note.target) + along(note.target)));
            let cells: Vec<(usize, usize)> =
                cells.into_iter().map(|c| frame.cell(c, rows)).collect();
            edges[note.edge.0] = Some(Route {
                cells: Path::from_cells(&cells),
                labels: EdgeLabels::default(),
                reversed: false,
                fallback: false,
                // Each box is above its end cell.
                toward: (frame.upper, frame.upper),
            });
            continue;
        }
        let side = |v: usize, after: bool| *graph.nodes[v].ports.get(frame.across_side(after));
        let (first, last) = if note.after {
            (note.target, note.node)
        } else {
            (note.node, note.target)
        };
        let from = x[first] - l.width[first] / 2 + l.width[first];
        let to = x[last] - l.width[last] / 2;
        // A wall of a group (the target of a note beside the group) takes
        // the rows of its rank, with a port in each.
        let wall = |v: usize| v >= l.walls;
        let rows_of = |v: usize| match wall(v) {
            true => top_row(l.rank[v])..top_row(l.rank[v]) + height[l.rank[v]],
            false => node_top(v)..node_top(v) + along(v),
        };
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
        // The rows of box `v` with a port on its side toward the other box
        let ports_of = |v: usize, after: bool| -> Vec<usize> {
            rows_of(v)
                .filter(|&r| wall(v) || side(v, after).contains(offset(v, r, after)))
                .collect()
        };
        let (firsts, lasts) = (ports_of(first, true), ports_of(last, false));
        // A row where both boxes have a port, from the middle of the rows
        // that they share out; else a jog: across from the port of the
        // first box nearest the other box, down or up in the middle column,
        // and across to the port of the last box nearest it
        let middle = (lo + hi) / 2;
        let common = (0..hi.saturating_sub(lo))
            .flat_map(|d| [middle.checked_sub(d), Some(middle + d)])
            .flatten()
            .find(|&r| (lo..hi).contains(&r) && firsts.contains(&r) && lasts.contains(&r));
        let nearest =
            |rows: &[usize], to: usize| rows.iter().copied().min_by_key(|&r| (r.abs_diff(to), r));
        let ends = match common {
            Some(row) => Some((row, row)),
            None => nearest(&firsts, middle).zip(nearest(&lasts, middle)),
        };
        let Some((row_a, row_b)) = ends.filter(|e| to > from && (e.0 == e.1 || to - from >= 3))
        else {
            unplaced.push(note.edge);
            continue;
        };
        let column = (from + to) / 2;
        let mut cells = vec![(from, row_a)];
        go(&mut cells, (column, row_a));
        go(&mut cells, (column, row_b));
        go(&mut cells, (to - 1, row_b));
        let mut cells: Vec<(usize, usize)> =
            cells.into_iter().map(|c| frame.cell(c, rows)).collect();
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
    // The right column, the bottom row, the port and the row back in of
    // loop `i` of node `v`. The row back in: the ports of the side after
    // the box, from the lower side up.
    let node_loop = |v: usize, i: usize, used: usize| {
        let (wa, ha) = frame.size(graph.nodes[v].size);
        let (left, top) = (x[v] - wa / 2, node_top(v));
        let (right, bottom) = (left + wa - 1, top + ha - 1);
        let lower = graph.nodes[v].ports.get(frame.lower);
        let before = l.loop_before[v];
        // The loops before this one take `used` cells: a port, and the
        // cells of its start label.
        let port = match before {
            true => Some(lower.start + used).filter(|&p| p < lower.end),
            false => (lower.end.checked_sub(1 + used)).filter(|&p| p >= lower.start),
        }
        .map(|p| left + p)?;
        let side = frame.across_side(!before);
        let r = nodes[v];
        let span = *graph.nodes[v].ports.get(side);
        let mut backs: Vec<usize> = (span.start..span.end)
            .map(|o| {
                // Only the row along the ranks counts here.
                let cell = match side {
                    Side::Right | Side::Left => (r.x, r.y + o),
                    Side::Top | Side::Bottom => (r.x + o, r.y),
                };
                frame.uncell(cell, rows).1
            })
            .collect();
        backs.sort_unstable_by(|a, b| b.cmp(a));
        let back = *backs.get(i)?;
        // The column beside the box on the side of the loops
        let beside = if before { left - 1 } else { right + 1 };
        Some((beside, bottom, port, back))
    };
    let visible: Vec<(&Loop, bool)> = l
        .loops
        .iter()
        .zip(under)
        .filter(|e| graph.edges[e.0 .1 .0].visible)
        .collect();
    // The visible loops around the side of each unit, and the rows of the
    // end label of its outermost loop
    let mut count = vec![0; l.nodes];
    let mut end_rows = vec![0; l.nodes];
    for ((v, _, labels), _) in visible.iter().filter(|e| !e.1) {
        count[*v] += 1;
        end_rows[*v] = labels.end.map_or(0, |s| s.1 + space);
    }
    let mut nth = vec![0; l.nodes];
    let mut used = vec![0; l.nodes];
    // The rows that the labels of the loops of each group take
    let mut group_rows = vec![0; l.nodes];
    // The next row of the middle labels after the loops of each node
    let mut cursor: Vec<Option<usize>> = vec![None; l.nodes];
    for &(&(v, edge, ref sizes), under) in &visible {
        let at = used[v];
        used[v] += 1 + sizes.start.map_or(0, |s| s.0 + 1);
        if under {
            // Down from port `a`, across under the box, and up into port
            // `b`. The end label stands between the two ports, the start
            // label before `a`: each beside its port, under the box.
            let wb = sizes.end.map_or(0, |s| s.0);
            let slot = between(wb, sizes.middle.map(|s| s.0));
            used[v] += slot + 2;
            let (wa, ha) = frame.size(graph.nodes[v].size);
            let left = x[v] - wa / 2;
            let bottom = node_top(v) + ha - 1;
            let lower = graph.nodes[v].ports.get(frame.lower);
            let before = l.loop_before[v];
            let ports = match before {
                true => Some((lower.start + at, lower.start + at + slot + 2)),
                false => (lower.end.checked_sub(1 + at)).map(|b| (b, b.wrapping_sub(slot + 2))),
            }
            .filter(|&(b, a)| (lower.start..lower.end).contains(&a) && b < lower.end);
            let Some((b, a)) = ports.map(|(b, a)| (left + b, left + a)) else {
                unplaced.push(edge);
                continue;
            };
            let first = bottom + 1 + drop[v];
            let mut cells = vec![(a, bottom + 1)];
            go(&mut cells, (a, first));
            go(&mut cells, (b, first));
            go(&mut cells, (b, bottom + 1));
            let cells: Vec<(usize, usize)> =
                cells.into_iter().map(|c| frame.cell(c, rows)).collect();
            let labels = &graph.edges[edge.0].labels;
            // A label beside a cell under the box, away from the side of
            // the loops
            let beside = |port: usize, size: Size| {
                let w = frame.size(size).0;
                let x = if before { port + 1 } else { port - w };
                rect((x, bottom + 1), size)
            };
            // The middle label stands before the end label, a free cell
            // between them.
            let mid = if before { b + wb + 1 } else { b - wb - 1 };
            edges[edge.0] = Some(Route {
                cells: Path::from_cells(&cells),
                labels: EdgeLabels {
                    start: labels.start.map(|s| beside(a, s)),
                    middle: labels.middle.map(|s| beside(mid, s)),
                    end: labels.end.map(|s| beside(b, s)),
                },
                reversed: false,
                fallback: false,
                // The box is above each end cell.
                toward: (frame.upper, frame.upper),
            });
            continue;
        }
        let i = nth[v];
        nth[v] += 1;
        // The right column, the bottom row, the port and the row back in
        let place = match nest.border(v) {
            // A group: the frame, with ports off its corners
            Some((g, _)) => {
                // The column after the right wall, or before the left wall
                // if a note stands after the group (`loop_before`)
                let right = match l.loop_before[v] {
                    true => walls[g].0 - 1,
                    false => walls[g].1 + 1,
                };
                let (top, bottom) = (node_top(nest.top(g)), node_top(v) + along(v) - 1);
                // The last cells of the bottom unit (or its first cells): no
                // line crosses the border there.
                let port = match l.loop_before[v] {
                    true => Some(x[v] - l.width[v] / 2 + i),
                    false => (x[v] + l.width[v] - l.width[v] / 2).checked_sub(1 + i),
                };
                // The line comes back in a row of the last rank inside the
                // frame: a row of a gap can hold a track.
                let last = l.rank[v]
                    .checked_sub(1)
                    .filter(|&r| r > l.rank[nest.top(g)]);
                // An empty group: the rows of the gap inside its frame
                let empty = l.rank[v] == l.rank[nest.top(g)] + 1;
                let back = match last {
                    _ if empty => Some(top_row(l.rank[v]) - 1 - i),
                    Some(r) => (height[r] > i).then(|| top_row(r) + height[r] - 1 - i),
                    None => None,
                }
                .filter(|&r| r > top);
                // The line leaves the border straight: one row down first.
                let below = (top_row(l.rank[v]) + height[l.rank[v]]).max(bottom + 2);
                port.zip(back).map(|(p, b)| (right, bottom, p, b, below))
            }
            None => node_loop(v, i, at).map(|(r, b, p, back)| (r, b, p, back, b + 1 + drop[v])),
        };
        let Some((right, bottom, port, back, first)) = place else {
            unplaced.push(edge);
            continue;
        };
        // `right`: the column beside the frame or the box on the side of
        // the loops.
        let before = l.loop_before[v];
        let column = if before { right - 1 - i } else { right + 1 + i };
        let below = first + i;
        let mut cells = vec![(port, bottom + 1)];
        go(&mut cells, (port, below));
        go(&mut cells, (column, below));
        go(&mut cells, (column, back));
        go(&mut cells, (right, back));
        columns = columns.max(column + 1);
        let cells: Vec<(usize, usize)> = cells.into_iter().map(|c| frame.cell(c, rows)).collect();
        // The labels of a node. A start label stands under the box, beside
        // the port. The end label of the outermost loop stands after it,
        // from the row where it comes back; the middle labels stand under
        // it, one under the other.
        let labels = &graph.edges[edge.0].labels;
        let mut placed = EdgeLabels::default();
        if nest.border(v).is_none() {
            let outer = if before {
                right - count[v]
            } else {
                right + count[v]
            };
            let top = node_loop(v, count[v] - 1, 0).map_or(back, |p| p.3);
            let row = cursor[v].get_or_insert(top + end_rows[v]);
            let mut lost = false;
            if let Some(size) = labels.start {
                let w = frame.size(size).0;
                let x = if before { port + 1 } else { port - w };
                placed.start = Some(rect((x, bottom + 1), size));
            }
            if let Some(size) = labels.end {
                // Only the outermost loop has room next to its end.
                lost |= i + 1 != count[v];
                let w = frame.size(size).0;
                let x = if before { outer - w } else { outer + 1 };
                columns = columns.max(x + w);
                placed.end = Some(rect((x, top), size));
            }
            if let Some(size) = labels.middle {
                let (w, h) = frame.size(size);
                let x = if before { outer - 1 - w } else { outer + 2 };
                columns = columns.max(x + w);
                placed.middle = Some(rect((x, *row), size));
                *row += h + space;
            }
            if lost {
                unplaced.push(edge);
                continue;
            }
        }
        // The label of a group loop stands after the loop, in the rows of
        // its last rank, with its last row at the end of the rank (the rows
        // of a gap can hold a track).
        let mut label = placed.middle;
        if let Some(size) = labels.middle.filter(|_| nest.border(v).is_some()) {
            let h = frame.size(size).1;
            // The rows that the labels of the loops before take
            let taken = group_rows[v];
            group_rows[v] += h + space;
            let row = match nest.border(v) {
                // An empty group: in the gap inside its frame
                Some((g, _)) if l.rank[v] == l.rank[nest.top(g)] + 1 => {
                    let row = (top_row(l.rank[v]) - h).checked_sub(taken);
                    row.filter(|&row| row > node_top(nest.top(g)))
                }
                Some(_) => {
                    let r = l.rank[v] - 1;
                    (height[r] >= taken + h).then(|| top_row(r) + height[r] - taken - h)
                }
                None => Some(back),
            };
            let Some(row) = row else {
                unplaced.push(edge);
                continue;
            };
            // After the outermost loop
            let w = frame.size(size).0;
            let x = match before {
                true => right - count[v] - 1 - w,
                false => right + count[v] + 2,
            };
            columns = columns.max(x + w);
            label = Some(rect((x, row), size));
        }
        edges[edge.0] = Some(Route {
            cells: Path::from_cells(&cells),
            labels: EdgeLabels {
                middle: label,
                ..placed
            },
            reversed: false,
            fallback: false,
            // The box is above the first cell and beside the last cell.
            toward: (frame.upper, frame.across_side(before)),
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
    let mut groups = groups;
    if !frame.across_y {
        dividers(&mut groups, &walls, nest, &edges);
    }
    let mut out = Layout {
        size: frame.extent(columns, rows),
        nodes,
        groups,
        edges,
        violations,
        fallbacks: Vec::new(),
    };
    // A line on a side across the ranks (see `ports::overflow`) can meet
    // a note or a self loop there: such a line is not legal by
    // construction, so the full check reports it.
    let aside: Vec<Item> = (ported.aside.iter().zip(&l.edges))
        .filter(|(a, _)| a.iter().any(Option::is_some))
        .map(|(_, e)| Item::Edge(e.edge))
        .collect();
    if !aside.is_empty() {
        let broken = check(graph, &out)
            .into_iter()
            .filter(|v| aside.contains(&v.item) || v.other.is_some_and(|o| aside.contains(&o)));
        out.violations.extend(broken);
    }
    out
}

/// The divider columns of each `Row` group: in the middle of the gap
/// between two regions side by side. The regions have the same ranks (see
/// `rank`), and a dogleg keeps away from a wall, so that a line crosses a
/// divider only straight. A divider that a line runs along, or that a
/// label covers, is left out.
// shortcut: no divider rows in a left-right layout, as in the current
// core; add them when a diagram needs regions in a horizontal composite.
fn dividers(
    groups: &mut [GroupBox],
    walls: &[(usize, usize)],
    nest: &Nest,
    edges: &[Option<Route>],
) {
    for g in (0..groups.len()).filter(|&g| nest.row[g]) {
        let mut regions: Vec<usize> = (0..groups.len())
            .filter(|&h| nest.parent[h] == Some(g))
            .collect();
        regions.sort_by_key(|&h| walls[h].0);
        let b = &groups[g];
        let top = b.rect.y + b.title.h.max(1);
        let bottom = b.rect.bottom().saturating_sub(1);
        let clear = |d: usize| {
            edges.iter().flatten().all(|route| {
                let along = top < bottom
                    && route.cells.segments().any(|(a, b)| {
                        if a.0 != d || b.0 != d {
                            return false;
                        }
                        let lo = a.1.min(b.1).max(top);
                        let hi = a.1.max(b.1).min(bottom - 1);
                        lo < hi
                    });
                let covered = route
                    .labels
                    .places()
                    .into_iter()
                    .flatten()
                    .any(|r| r.x <= d && d < r.right() && r.y < bottom && top < r.bottom());
                !along && !covered
            })
        };
        let found: Vec<usize> = regions
            .windows(2)
            .filter(|w| walls[w[0]].1 + 1 < walls[w[1]].0)
            .map(|w| walls[w[0]].1 + (walls[w[1]].0 - walls[w[0]].1) / 2)
            .filter(|&d| clear(d))
            .collect();
        groups[g].dividers = found;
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
