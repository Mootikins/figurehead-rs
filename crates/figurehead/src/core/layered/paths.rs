//! Stages 9 and 10: the rows of the ranks and the gaps, and the cells of
//! each route.
//!
//! Each rank is as high as its highest box, and each box stands in the
//! middle of its rank. Each gap has a free row, a row for each track, and
//! a free row, so that each line leaves its box straight. The route of an
//! edge goes down from its port, through its segments and the columns of
//! its dummies, to the port at its lower end.

use super::channels::Channeled;
use super::frame::Frame;
use crate::core::graph::{EdgeLabels, Graph, Item, Layout, Path, Route, Rule, Violation};
use crate::core::Rect;

pub(crate) fn paths(channeled: Channeled, graph: &Graph) -> Layout {
    let frame = Frame::of(graph.direction);
    let ported = &channeled.ported;
    let l = &ported.positioned.ordered.layered;
    let x = &ported.positioned.x;
    let along = |v: usize| frame.size(graph.nodes[v].size).1;

    // The first row of each rank, its height, and the height of the gap after it
    let mut height = vec![1; l.ranks];
    for v in 0..l.nodes {
        height[l.rank[v]] = height[l.rank[v]].max(along(v));
    }
    let mut top = vec![0; l.ranks];
    let mut row = 0;
    for r in 0..l.ranks {
        top[r] = row;
        row += height[r];
        if r + 1 < l.ranks {
            row += graph.spacing.rank_gap.max(channeled.gaps[r].tracks + 2);
        }
    }
    let rows = row;
    let node_top = |v: usize| top[l.rank[v]] + (height[l.rank[v]] - along(v)) / 2;

    // The cells of each dag edge, from its upper end to its lower end
    let mut routes: Vec<Option<Vec<(usize, usize)>>> = vec![None; l.edges.len()];
    let mut columns = 0;
    for (k, (e, chain)) in l.edges.iter().zip(&l.chains).enumerate() {
        if !e.visible {
            continue;
        }
        let mut cells = vec![(ported.ends[k].0, node_top(e.from) + along(e.from))];
        for (i, &s) in channeled.steps[k].iter().enumerate() {
            let r = l.rank[chain[i]];
            let gap_top = top[r] + height[r];
            for run in &channeled.gaps[r].segments[s].runs {
                go(&mut cells, (run.from, gap_top + 1 + run.track));
                go(&mut cells, (run.to, gap_top + 1 + run.track));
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
        routes[k] = Some(cells);
    }

    let mut nodes = vec![Rect::new(0, 0, 0, 0); graph.nodes.len()];
    for (v, rect) in nodes.iter_mut().enumerate() {
        let (wa, ha) = frame.size(graph.nodes[v].size);
        let left = x[v] - wa / 2;
        columns = columns.max(left + wa);
        let a = frame.cell((left, node_top(v)), rows);
        let b = frame.cell((left + wa - 1, node_top(v) + ha - 1), rows);
        let size = graph.nodes[v].size;
        *rect = Rect::new(a.0.min(b.0), a.1.min(b.1), size.w, size.h);
    }

    let mut edges = vec![None; graph.edges.len()];
    for (e, cells) in l.edges.iter().zip(routes) {
        let Some(cells) = cells else { continue };
        let mut cells: Vec<(usize, usize)> =
            cells.into_iter().map(|c| frame.cell(c, rows)).collect();
        let mut toward = (frame.upper, frame.lower);
        if e.reversed {
            cells.reverse();
            toward = (frame.lower, frame.upper);
        }
        edges[e.edge.0] = Some(Route {
            cells: Path::from_cells(&cells),
            labels: EdgeLabels::default(),
            reversed: e.reversed,
            fallback: false,
            toward,
        });
    }
    // The routes obey the rules by construction, except at a crowded side.
    let violations = ported
        .crowded
        .iter()
        .map(|&k| Violation {
            rule: Rule::SharedCell,
            item: Item::Edge(l.edges[k].edge),
            other: None,
        })
        .collect();
    Layout {
        size: frame.extent(columns, rows),
        nodes,
        groups: Vec::new(),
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
