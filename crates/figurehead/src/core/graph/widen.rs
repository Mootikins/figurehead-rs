//! Boxes that grow for their lines: a box gets wider (or higher) when the
//! lines at one side and their end labels need more room than its text
//! gives.

use super::{layout, Direction, End, Graph, Layout, Side, Sides, Size, Span};

/// Lay out the graph. If the lines at one side of a box need more room
/// than the box has (see `widen`), the box grows and the layout runs
/// again. `ports` gives the ports of box `v` at a new size.
pub(crate) fn layout_widened(
    graph: &mut Graph,
    ports: impl Fn(usize, Size) -> Sides<Span>,
) -> Layout {
    let out = layout(graph);
    if widen(graph, &out, ports) {
        layout(graph)
    } else {
        out
    }
}

/// Make each box large enough across the sides where its lines meet it:
/// for each line, the line, the wider of its two end labels and one free
/// cell before and after the label, plus the two cells beside the corners.
/// The result is true if a box grew.
fn widen(graph: &mut Graph, out: &Layout, ports: impl Fn(usize, Size) -> Sides<Span>) -> bool {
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
            (from.0, facing(from.0, to.0, route.toward.0), label),
            (to.0, facing(to.0, from.0, route.toward.1), label),
        ];
        for (v, side, label) in ends {
            let across = label.map_or(0, |l| match side {
                Side::Top | Side::Bottom => l.w,
                Side::Left | Side::Right => l.h,
            });
            need[v][side as usize] += 2 + across;
        }
    }
    let mut grew = false;
    for (v, (node, need)) in graph.nodes.iter_mut().zip(need).enumerate() {
        let mut size = node.size;
        size.w = size
            .w
            .max(need[Side::Top as usize].max(need[Side::Bottom as usize]) + 3);
        size.h = size
            .h
            .max(need[Side::Left as usize].max(need[Side::Right as usize]) + 3);
        if size != node.size {
            node.size = size;
            node.ports = ports(v, size);
            grew = true;
        }
    }
    grew
}
