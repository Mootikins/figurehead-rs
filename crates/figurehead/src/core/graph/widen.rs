//! Boxes that grow for their lines: a box gets wider (or higher) when the
//! lines at one side and their end labels need more room than its text
//! gives.

use super::{
    layout, layout_with, Direction, End, Graph, Layout, MarkKind, Side, Sides, Size, Span,
};

/// Lay out the graph. If the lines at one side of a box need more room
/// than the box has (see `widen`), the box grows and the layout runs
/// again. `ports` gives the ports of box `v` at a new size.
///
/// `slack` is the room a side needs besides its lines: the two corner
/// cells and one free cell (3) for ER and class, whose labels stand beside
/// the lines; 1 for a flowchart, so that a box with one line keeps its
/// size. With `share`, the lines that can share a trunk at one side (see
/// `Edge::shares`: not alone and no label; the same style and the same
/// mark at that end) count as one line.
pub(crate) fn layout_widened(
    graph: &mut Graph,
    slack: usize,
    share: bool,
    ports: impl Fn(usize, Size) -> Sides<Span>,
) -> Layout {
    // The measure uses a layout without the trim of unused growth (see
    // `layout_with`); the result is trimmed.
    let (out, grown) = layout_with(graph, false);
    if widen(graph, &out, (slack, share), ports) || grown {
        layout(graph)
    } else {
        super::reported(out)
    }
}

/// Make each box large enough across the sides where its lines meet it:
/// for each line, the line, the wider of its two end labels and one free
/// cell before and after the label, plus the two cells beside the corners.
/// The result is true if a box grew.
fn widen(
    graph: &mut Graph,
    out: &Layout,
    (slack, share): (usize, bool),
    ports: impl Fn(usize, Size) -> Sides<Span>,
) -> bool {
    let down = matches!(graph.direction, Direction::TopDown | Direction::BottomUp);
    // The side of box `v` that faces box `w`: from their places, so that a
    // line that went around the box in this layout counts at the right side.
    let facing = |v: usize, w: usize, toward: Side| {
        let (a, b) = (out.nodes[v], out.nodes[w]);
        let (a, b) = if down { (a.y, b.y) } else { (a.x, b.x) };
        match (a.cmp(&b), down) {
            (std::cmp::Ordering::Less, true) => Side::Bottom,
            (std::cmp::Ordering::Greater, true) => Side::Top,
            (std::cmp::Ordering::Less, false) => Side::Right,
            (std::cmp::Ordering::Greater, false) => Side::Left,
            (std::cmp::Ordering::Equal, _) => toward,
        }
    };
    let mut need = vec![[0usize; 4]; graph.nodes.len()];
    let mut lines = vec![[0usize; 4]; graph.nodes.len()];
    // The trunks counted so far: node, side, style, mark and end
    let mut trunks: Vec<(usize, Side, u8, Option<MarkKind>, bool)> = Vec::new();
    for (edge, route) in graph.edges.iter().zip(&out.edges) {
        let Some(route) = route else { continue };
        let (End::Node(from), End::Node(to)) = (edge.from, edge.to) else {
            continue;
        };
        // The connector of a note needs no room: the note stands beside
        // its box.
        if graph.nodes[from.0].beside.is_some() || graph.nodes[to.0].beside.is_some() {
            continue;
        }
        // A straight line between two boxes keeps the spacing of the wider
        // of its two end labels at both ends.
        let label = match (edge.labels.start, edge.labels.end) {
            (Some(a), Some(b)) => Some(Size::new(a.w.max(b.w), a.h.max(b.h))),
            (a, b) => a.or(b),
        };
        let ends = [
            (
                from.0,
                facing(from.0, to.0, route.toward.0),
                label,
                edge.marks.start,
                true,
            ),
            (
                to.0,
                facing(to.0, from.0, route.toward.1),
                label,
                edge.marks.end,
                false,
            ),
        ];
        // Two self loops of one box never share cells (R6: the same start
        // and the same end), so each loop counts at both of its sides.
        let looped = from == to;
        for (v, side, label, mark, start) in ends {
            if share && edge.shares() && !looped {
                let trunk = (v, side, edge.style.0, mark, start);
                if trunks.contains(&trunk) {
                    continue;
                }
                trunks.push(trunk);
            }
            let across = label.map_or(0, |l| match side {
                Side::Top | Side::Bottom => l.w,
                Side::Left | Side::Right => l.h,
            });
            // A flowchart line (share) keeps two free cells beside it.
            need[v][side as usize] += if share { 3 } else { 2 } + across;
            lines[v][side as usize] += 1;
        }
    }
    // With share, one line (or trunk) at a side always has a port: no growth.
    if share {
        for (need, lines) in need.iter_mut().zip(&lines) {
            for k in 0..4 {
                if lines[k] <= 1 {
                    need[k] = 0;
                }
            }
        }
    }
    let mut grew = false;
    for (v, (node, need)) in graph.nodes.iter_mut().zip(need).enumerate() {
        let mut size = node.size;
        size.w = size
            .w
            .max(need[Side::Top as usize].max(need[Side::Bottom as usize]) + slack);
        size.h = size
            .h
            .max(need[Side::Left as usize].max(need[Side::Right as usize]) + slack);
        // A box whose ports stay the same at the new size (a choice state
        // meets its lines at its glyph) keeps its size.
        let wider = ports(v, size);
        if size != node.size && wider != ports(v, node.size) {
            node.size = size;
            node.ports = wider;
            grew = true;
        }
    }
    grew
}
