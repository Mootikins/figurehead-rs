//! The rules of a layout, as a test that reads only a graph and a layout.
//!
//! R7 (two calls give the same layout) is a rule of `layout()`, not of one
//! layout. A test calls `layout()` two times to check it.

use super::{
    Edge, EdgeId, EdgeLabels, End, Graph, GroupId, Item, Layout, NodeId, Rect, Route, Side, Sides,
    Size, Span, Violation,
};

/// A rule of section 2.2 of the plan
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    /// R1. No route cell is inside a node. A route ends one cell outside
    /// its nodes, so this rule has no exception for the nodes of the edge.
    RouteInNode,
    /// R2. Each label has the requested size, and shares no cell with a
    /// node, a group border, a title, another label or another route. A
    /// label can cover its own route, as an inline flowchart label does.
    Label,
    /// R3. Each node and title has the requested size. Each member is inside
    /// its group, clear of the border. The boxes of one group do not
    /// overlap. All boxes are inside the layout.
    Boxes,
    /// R4. A visible edge has a route; an invisible edge has none. A route
    /// is a connected orthogonal path inside the layout, with no cell two
    /// times. Each end cell is next to a port and leaves the side straight.
    Path,
    /// R5. No route cell is inside a group title.
    RouteInTitle,
    /// R6. Two routes share a cell only where they cross straight, or where
    /// they have the same style and the same start or the same end.
    SharedCell,
}

/// What occupies a cell of the layout
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Free,
    Node(usize),
    Title(usize),
}

/// The direction of a route through a cell where it does not turn
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Across,
    Down,
}

/// One route cell, for a search by position
#[derive(Debug, Clone, Copy)]
struct Visit {
    /// `(y, x)`: the order of a sort by row
    cell: (usize, usize),
    edge: usize,
    /// `None` at an end cell or a corner
    straight: Option<Axis>,
}

/// Find each broken rule of `layout`.
///
/// The result is empty for a good layout. The order of the result is
/// stable.
///
/// # Panics
///
/// If the lists of `layout` do not have the lengths of the lists of
/// `graph`. `layout()` makes them by construction.
pub(crate) fn check(graph: &Graph, layout: &Layout) -> Vec<Violation> {
    assert_eq!(graph.nodes.len(), layout.nodes.len(), "node count");
    assert_eq!(graph.groups.len(), layout.groups.len(), "group count");
    assert_eq!(graph.edges.len(), layout.edges.len(), "edge count");

    let mut found = Found::default();
    let grid = Grid::new(layout);
    check_boxes(graph, layout, &mut found);
    let visits = check_paths(graph, layout, &grid, &mut found);
    check_shared(graph, &visits, &mut found);
    check_labels(graph, layout, &grid, &visits, &mut found);
    found.0
}

/// The violations, each one time
#[derive(Default)]
struct Found(Vec<Violation>);

impl Found {
    fn add(&mut self, rule: Rule, item: Item, other: Option<Item>) {
        let v = Violation { rule, item, other };
        if !self.0.contains(&v) {
            self.0.push(v);
        }
    }
}

/// The nodes and titles of a layout, one cell at a time
struct Grid {
    size: Size,
    cells: Vec<Owner>,
}

impl Grid {
    fn new(layout: &Layout) -> Self {
        let size = layout.size;
        let mut grid = Self {
            size,
            cells: vec![Owner::Free; size.w * size.h],
        };
        for (i, r) in layout.nodes.iter().enumerate() {
            grid.paint(r, Owner::Node(i));
        }
        for (i, g) in layout.groups.iter().enumerate() {
            grid.paint(&g.title, Owner::Title(i));
        }
        grid
    }

    /// Mark the cells of `r` that are inside the layout. An overlap is an R3
    /// violation, and R3 reports it.
    fn paint(&mut self, r: &Rect, owner: Owner) {
        for y in r.y..r.bottom().min(self.size.h) {
            for x in r.x..r.right().min(self.size.w) {
                self.cells[y * self.size.w + x] = owner;
            }
        }
    }

    fn get(&self, (x, y): (usize, usize)) -> Owner {
        if x < self.size.w && y < self.size.h {
            self.cells[y * self.size.w + x]
        } else {
            Owner::Free
        }
    }
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// The cells inside the border of `r`
fn interior(r: &Rect) -> Rect {
    Rect::new(
        r.x + 1,
        r.y + 1,
        r.w.saturating_sub(2),
        r.h.saturating_sub(2),
    )
}

fn has_size(r: &Rect, size: Size) -> bool {
    r.w == size.w && r.h == size.h
}

/// R3: sizes, containment, and no overlap between the boxes of one group.
fn check_boxes(graph: &Graph, layout: &Layout, found: &mut Found) {
    let whole = Rect::new(0, 0, layout.size.w, layout.size.h);
    // The direct members of each group; the last list is the top level.
    let top = graph.groups.len();
    let mut members: Vec<Vec<(Rect, Item)>> = vec![Vec::new(); top + 1];

    for (i, (node, r)) in graph.nodes.iter().zip(&layout.nodes).enumerate() {
        let item = Item::Node(NodeId(i));
        if !has_size(r, node.size) || !whole.contains(r) {
            found.add(Rule::Boxes, item, None);
        }
        members[node.group.map_or(top, |g| g.0)].push((*r, item));
    }
    for (i, (group, b)) in graph.groups.iter().zip(&layout.groups).enumerate() {
        let item = Item::Group(GroupId(i));
        if !has_size(&b.title, group.title)
            || !b.rect.contains(&b.title)
            || !whole.contains(&b.rect)
        {
            found.add(Rule::Boxes, item, None);
        }
        members[group.parent.map_or(top, |g| g.0)].push((b.rect, item));
        members[i].push((b.title, item));
    }

    for (container, list) in members.iter_mut().enumerate() {
        if let Some(b) = layout.groups.get(container) {
            let inside = interior(&b.rect);
            for (r, item) in list.iter() {
                // The title of the group itself is on the border.
                if *item != Item::Group(GroupId(container)) && !inside.contains(r) {
                    found.add(Rule::Boxes, *item, Some(Item::Group(GroupId(container))));
                }
            }
        }
        // A sweep from left to right: compare each box only with the boxes
        // that start before its right side.
        list.sort_by_key(|(r, _)| (r.x, r.y));
        for (i, (a, item_a)) in list.iter().enumerate() {
            for (b, item_b) in &list[i + 1..] {
                if b.x >= a.right() {
                    break;
                }
                if item_a != item_b && overlaps(a, b) {
                    found.add(Rule::Boxes, *item_a, Some(*item_b));
                }
            }
        }
    }
}

/// The rectangle and the ports of one end of an edge
fn end_box(graph: &Graph, layout: &Layout, end: End) -> (Rect, Sides<Span>) {
    match end {
        End::Node(id) => (layout.nodes[id.0], graph.nodes[id.0].ports),
        End::Group(id) => {
            let rect = layout.groups[id.0].rect;
            (rect, Sides::inside_corners(Size::new(rect.w, rect.h)))
        }
    }
}

/// The side of `r` that `cell` is next to, from outside, if the cell is
/// next to a port of that side
fn port_side(r: &Rect, ports: &Sides<Span>, (x, y): (usize, usize)) -> Option<Side> {
    let across = (r.x..r.right()).contains(&x);
    let down = (r.y..r.bottom()).contains(&y);
    let (side, offset) = if across && y + 1 == r.y {
        (Side::Top, x - r.x)
    } else if across && y == r.bottom() {
        (Side::Bottom, x - r.x)
    } else if down && x + 1 == r.x {
        (Side::Left, y - r.y)
    } else if down && x == r.right() {
        (Side::Right, y - r.y)
    } else {
        return None;
    };
    ports.get(side).contains(offset).then_some(side)
}

/// The next cell away from `side`
fn outward((x, y): (usize, usize), side: Side) -> Option<(usize, usize)> {
    match side {
        Side::Top => y.checked_sub(1).map(|y| (x, y)),
        Side::Bottom => Some((x, y + 1)),
        Side::Left => x.checked_sub(1).map(|x| (x, y)),
        Side::Right => Some((x + 1, y)),
    }
}

/// True if the end cell `cells[0]` is next to a port of `end`, and the route
/// leaves that side straight
fn end_is_good(graph: &Graph, layout: &Layout, end: End, cells: &[(usize, usize)]) -> bool {
    let (rect, ports) = end_box(graph, layout, end);
    port_side(&rect, &ports, cells[0])
        .is_some_and(|side| cells.len() == 1 || outward(cells[0], side) == Some(cells[1]))
}

fn adjacent(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1
}

/// R1, R4 and R5. Returns each route cell, sorted by position, for R2 and
/// R6.
fn check_paths(graph: &Graph, layout: &Layout, grid: &Grid, found: &mut Found) -> Vec<Visit> {
    let mut visits = Vec::new();
    for (i, (edge, route)) in graph.edges.iter().zip(&layout.edges).enumerate() {
        let item = Item::Edge(EdgeId(i));
        let cells = match (edge.visible, route) {
            (true, Some(Route { cells, .. })) if !cells.is_empty() => cells,
            (false, None) => continue,
            _ => {
                found.add(Rule::Path, item, None);
                continue;
            }
        };

        let reversed: Vec<_> = cells.iter().rev().copied().collect();
        let mut sorted = cells.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != cells.len()
            || !cells.windows(2).all(|w| adjacent(w[0], w[1]))
            || cells
                .iter()
                .any(|&(x, y)| x >= grid.size.w || y >= grid.size.h)
            || !end_is_good(graph, layout, edge.from, cells)
            || !end_is_good(graph, layout, edge.to, &reversed)
        {
            found.add(Rule::Path, item, None);
        }

        for (k, &cell) in cells.iter().enumerate() {
            match grid.get(cell) {
                Owner::Node(n) => found.add(Rule::RouteInNode, item, Some(Item::Node(NodeId(n)))),
                Owner::Title(g) => {
                    found.add(Rule::RouteInTitle, item, Some(Item::Group(GroupId(g))))
                }
                Owner::Free => {}
            }
            let straight = match (k.checked_sub(1).map(|p| cells[p]), cells.get(k + 1)) {
                (Some(p), Some(n)) if p.1 == cell.1 && n.1 == cell.1 => Some(Axis::Across),
                (Some(p), Some(n)) if p.0 == cell.0 && n.0 == cell.0 => Some(Axis::Down),
                _ => None,
            };
            visits.push(Visit {
                cell: (cell.1, cell.0),
                edge: i,
                straight,
            });
        }
    }
    // Sort by row, then column, then edge, so that a search finds all the
    // visits of one cell side by side.
    visits.sort_by_key(|v| (v.cell, v.edge));
    visits
}

/// True if two edges can share a trunk under the shared-cells rule
fn may_share(a: &Edge, b: &Edge) -> bool {
    a.style == b.style && (a.from == b.from || a.to == b.to)
}

/// R6
fn check_shared(graph: &Graph, visits: &[Visit], found: &mut Found) {
    for same_cell in visits.chunk_by(|a, b| a.cell == b.cell) {
        for (k, a) in same_cell.iter().enumerate() {
            for b in &same_cell[k + 1..] {
                let crossing = matches!((a.straight, b.straight), (Some(x), Some(y)) if x != y);
                if a.edge != b.edge
                    && !crossing
                    && !may_share(&graph.edges[a.edge], &graph.edges[b.edge])
                {
                    found.add(
                        Rule::SharedCell,
                        Item::Edge(EdgeId(a.edge)),
                        Some(Item::Edge(EdgeId(b.edge))),
                    );
                }
            }
        }
    }
}

/// The label rectangles of a route, with the edge of each
fn label_rects(layout: &Layout) -> Vec<(Rect, usize)> {
    layout
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, route)| route.as_ref().map(|r| (i, r)))
        .flat_map(|(i, r)| {
            r.labels
                .places()
                .into_iter()
                .flatten()
                .map(move |l| (*l, i))
        })
        .collect()
}

/// True if each requested label has a rectangle of its size, and no other
/// label exists
fn labels_match(want: &EdgeLabels<Size>, got: &EdgeLabels<Rect>) -> bool {
    want.places()
        .into_iter()
        .zip(got.places())
        .all(|pair| match pair {
            (Some(size), Some(rect)) => has_size(rect, *size),
            (None, None) => true,
            _ => false,
        })
}

/// R2
fn check_labels(graph: &Graph, layout: &Layout, grid: &Grid, visits: &[Visit], found: &mut Found) {
    for (i, (edge, route)) in graph.edges.iter().zip(&layout.edges).enumerate() {
        if let Some(route) = route {
            if !labels_match(&edge.labels, &route.labels) {
                found.add(Rule::Label, Item::Edge(EdgeId(i)), None);
            }
        }
    }

    let labels = label_rects(layout);
    for (k, &(label, edge)) in labels.iter().enumerate() {
        let item = Item::Edge(EdgeId(edge));
        for y in label.y..label.bottom() {
            for x in label.x..label.right() {
                match grid.get((x, y)) {
                    Owner::Node(n) => found.add(Rule::Label, item, Some(Item::Node(NodeId(n)))),
                    Owner::Title(g) => found.add(Rule::Label, item, Some(Item::Group(GroupId(g)))),
                    Owner::Free => {}
                }
                let start = visits.partition_point(|v| v.cell < (y, x));
                for v in visits[start..].iter().take_while(|v| v.cell == (y, x)) {
                    if v.edge != edge {
                        found.add(Rule::Label, item, Some(Item::Edge(EdgeId(v.edge))));
                    }
                }
            }
        }
        for (g, b) in layout.groups.iter().enumerate() {
            if overlaps(&label, &b.rect) && !interior(&b.rect).contains(&label) {
                found.add(Rule::Label, item, Some(Item::Group(GroupId(g))));
            }
        }
        for &(other, other_edge) in &labels[k + 1..] {
            if overlaps(&label, &other) {
                found.add(Rule::Label, item, Some(Item::Edge(EdgeId(other_edge))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Direction, Edge, EdgeLabels, Graph, Group, GroupBox, GroupFlow, Marks, Node, Spacing,
        StyleClass,
    };
    use super::*;

    fn node(w: usize, h: usize, group: Option<usize>) -> Node {
        let size = Size::new(w, h);
        Node {
            size,
            group: group.map(GroupId),
            ports: Sides::inside_corners(size),
            beside: None,
        }
    }

    fn edge(from: End, to: End, style: u8) -> Edge {
        Edge {
            from,
            to,
            labels: EdgeLabels::default(),
            style: StyleClass(style),
            marks: Marks {
                start: false,
                end: true,
            },
            visible: true,
        }
    }

    fn n(i: usize) -> End {
        End::Node(NodeId(i))
    }

    fn route(cells: &[(usize, usize)]) -> Option<Route> {
        Some(Route {
            cells: cells.to_vec(),
            labels: EdgeLabels::default(),
            reversed: false,
        })
    }

    /// The cells from `a` to `b` on one row or one column, both included
    fn line(a: (usize, usize), b: (usize, usize)) -> Vec<(usize, usize)> {
        if a.1 == b.1 {
            let xs: Vec<_> = if a.0 <= b.0 {
                (a.0..=b.0).collect()
            } else {
                (b.0..=a.0).rev().collect()
            };
            xs.into_iter().map(|x| (x, a.1)).collect()
        } else {
            let ys: Vec<_> = if a.1 <= b.1 {
                (a.1..=b.1).collect()
            } else {
                (b.1..=a.1).rev().collect()
            };
            ys.into_iter().map(|y| (a.0, y)).collect()
        }
    }

    /// A path through the corner points, without a cell two times
    fn path(points: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut cells = vec![points[0]];
        for w in points.windows(2) {
            cells.extend(line(w[0], w[1]).into_iter().skip(1));
        }
        cells
    }

    fn rules(graph: &Graph, layout: &Layout) -> Vec<Rule> {
        let mut rules: Vec<_> = check(graph, layout).iter().map(|v| v.rule).collect();
        rules.sort();
        rules.dedup();
        rules
    }

    const SPACING: Spacing = Spacing {
        node_gap: 3,
        rank_gap: 3,
        padding: 1,
    };

    /// Four nodes of 5 x 3 in two columns: A (0) above B (1), C (2) above
    /// D (3). Edge 0 is A to B. Edge 1 is C to D.
    ///
    /// ```text
    ///  0   5  8   13
    ///  A────┐ C────┐   rows 0 to 2
    ///    │      │      rows 3 to 5: the routes in columns 2 and 10
    ///  B────┐ D────┐   rows 6 to 8
    /// ```
    fn columns() -> (Graph, Layout) {
        let graph = Graph {
            direction: Direction::TopDown,
            nodes: (0..4).map(|_| node(5, 3, None)).collect(),
            groups: Vec::new(),
            edges: vec![edge(n(0), n(1), 0), edge(n(2), n(3), 0)],
            spacing: SPACING,
        };
        let layout = Layout {
            size: Size::new(13, 9),
            nodes: vec![
                Rect::new(0, 0, 5, 3),
                Rect::new(0, 6, 5, 3),
                Rect::new(8, 0, 5, 3),
                Rect::new(8, 6, 5, 3),
            ],
            groups: Vec::new(),
            edges: vec![route(&line((2, 3), (2, 5))), route(&line((10, 3), (10, 5)))],
            violations: Vec::new(),
        };
        (graph, layout)
    }

    /// Group 0 (columns 0 to 8, rows 0 to 13, title "abc" on the top
    /// border) holds A (0) above B (1). C (2) is outside, on the right.
    /// Edge 0 is A to B. Edge 1 goes from C to the border of group 0.
    fn group() -> (Graph, Layout) {
        let graph = Graph {
            direction: Direction::TopDown,
            nodes: vec![node(5, 3, Some(0)), node(5, 3, Some(0)), node(5, 3, None)],
            groups: vec![Group {
                parent: None,
                title: Size::new(3, 1),
                flow: GroupFlow::Shared,
            }],
            edges: vec![edge(n(0), n(1), 0), edge(n(2), End::Group(GroupId(0)), 0)],
            spacing: SPACING,
        };
        let layout = Layout {
            size: Size::new(17, 14),
            nodes: vec![
                Rect::new(2, 2, 5, 3),
                Rect::new(2, 9, 5, 3),
                Rect::new(12, 2, 5, 3),
            ],
            groups: vec![GroupBox {
                rect: Rect::new(0, 0, 9, 14),
                title: Rect::new(2, 0, 3, 1),
                dividers: Vec::new(),
            }],
            edges: vec![route(&line((4, 5), (4, 8))), route(&line((11, 3), (9, 3)))],
            violations: Vec::new(),
        };
        (graph, layout)
    }

    fn middle_label(graph: &mut Graph, layout: &mut Layout, edge: usize, want: Size, got: Rect) {
        graph.edges[edge].labels.middle = Some(want);
        layout.edges[edge].as_mut().unwrap().labels.middle = Some(got);
    }

    // Good layouts

    #[test]
    fn an_empty_graph_is_good() {
        let graph = Graph {
            direction: Direction::LeftRight,
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: Vec::new(),
            spacing: SPACING,
        };
        let layout = Layout {
            size: Size::default(),
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: Vec::new(),
            violations: Vec::new(),
        };
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn two_columns_are_good() {
        let (graph, layout) = columns();
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn a_group_and_an_edge_to_its_border_are_good() {
        let (graph, layout) = group();
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn a_label_beside_its_route_and_one_on_its_route_are_good() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(3, 4, 3, 1),
        );
        middle_label(
            &mut graph,
            &mut layout,
            1,
            Size::new(3, 1),
            Rect::new(9, 4, 3, 1),
        );
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn a_label_inside_a_group_is_good() {
        let (mut graph, mut layout) = group();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(2, 1),
            Rect::new(5, 6, 2, 1),
        );
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn routes_with_one_style_share_a_start_or_an_end() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is A to D: it shares its start with edge 0 and its end with
        // edge 1.
        graph.edges.push(edge(n(0), n(3), 0));
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (10, 4), (10, 5)])));
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn routes_of_two_styles_can_cross() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is A to D, dotted. It crosses edge 1 at (10, 4).
        graph.edges.push(edge(n(0), n(3), 1));
        layout
            .edges
            .push(route(&path(&[(5, 1), (6, 1), (6, 4), (11, 4), (11, 5)])));
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    #[test]
    fn an_invisible_edge_has_no_route() {
        let (mut graph, mut layout) = columns();
        graph.edges[1].visible = false;
        layout.edges[1] = None;
        assert_eq!(check(&graph, &layout), Vec::new());
    }

    // R1

    #[test]
    fn r1_a_route_through_a_node() {
        let (mut graph, mut layout) = columns();
        graph.nodes.push(node(3, 3, None));
        layout.nodes.push(Rect::new(1, 3, 3, 3));
        assert_eq!(rules(&graph, &layout), [Rule::RouteInNode]);
        assert!(check(&graph, &layout).contains(&Violation {
            rule: Rule::RouteInNode,
            item: Item::Edge(EdgeId(0)),
            other: Some(Item::Node(NodeId(4))),
        }));
    }

    // R2

    #[test]
    fn r2_a_label_of_the_wrong_size() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(3, 4, 2, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_missing_label() {
        let (mut graph, layout) = columns();
        graph.edges[0].labels.end = Some(Size::new(1, 1));
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_a_node() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(1, 1, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_another_route() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(9, 4, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_two_labels_on_each_other() {
        let (mut graph, mut layout) = columns();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(3, 1),
            Rect::new(3, 4, 3, 1),
        );
        middle_label(
            &mut graph,
            &mut layout,
            1,
            Size::new(3, 1),
            Rect::new(5, 4, 3, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    #[test]
    fn r2_a_label_on_a_group_border() {
        let (mut graph, mut layout) = group();
        middle_label(
            &mut graph,
            &mut layout,
            0,
            Size::new(2, 1),
            Rect::new(7, 6, 2, 1),
        );
        assert_eq!(rules(&graph, &layout), [Rule::Label]);
    }

    // R3

    #[test]
    fn r3_a_node_of_the_wrong_size() {
        let (graph, mut layout) = columns();
        layout.nodes[0].w = 6;
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_two_nodes_on_each_other() {
        let (mut graph, mut layout) = columns();
        graph.nodes.push(node(3, 2, None));
        layout.nodes.push(Rect::new(1, 0, 3, 2));
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_a_member_outside_its_group() {
        let (mut graph, layout) = group();
        graph.nodes[2].group = Some(GroupId(0));
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_a_group_on_a_node_that_is_not_a_member() {
        let (mut graph, mut layout) = group();
        graph.nodes.push(node(3, 3, None));
        layout.nodes.push(Rect::new(8, 10, 3, 3));
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    #[test]
    fn r3_a_node_outside_the_layout() {
        let (graph, mut layout) = columns();
        layout.size.h = 8;
        // The routes stay inside the smaller layout.
        assert_eq!(rules(&graph, &layout), [Rule::Boxes]);
    }

    // R4

    #[test]
    fn r4_a_gap_in_a_route() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&[(2, 3), (2, 5)]);
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_route_that_ends_next_to_a_corner() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&line((0, 3), (0, 5)));
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_route_that_leaves_its_side_at_an_angle() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&path(&[(2, 3), (3, 3), (3, 5)]));
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_visible_edge_without_a_route() {
        let (graph, mut layout) = columns();
        layout.edges[0] = None;
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_an_invisible_edge_with_a_route() {
        let (mut graph, layout) = columns();
        graph.edges[0].visible = false;
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    #[test]
    fn r4_a_route_with_a_cell_two_times() {
        let (graph, mut layout) = columns();
        layout.edges[0] = route(&[(2, 3), (2, 4), (3, 4), (2, 4), (2, 5)]);
        assert_eq!(rules(&graph, &layout), [Rule::Path]);
    }

    // R5

    #[test]
    fn r5_a_route_through_a_title() {
        let (mut graph, mut layout) = group();
        // Edge 2 goes from C over the top border of group 0, through the
        // title, and down to A.
        graph.edges.push(edge(n(2), n(0), 1));
        layout
            .edges
            .push(route(&path(&[(14, 1), (14, 0), (4, 0), (4, 1)])));
        assert_eq!(rules(&graph, &layout), [Rule::RouteInTitle]);
    }

    // R6

    #[test]
    fn r6_routes_of_two_styles_on_one_trunk() {
        let (mut graph, mut layout) = columns();
        graph.edges.push(edge(n(0), n(3), 1));
        layout
            .edges
            .push(route(&path(&[(2, 3), (2, 4), (10, 4), (10, 5)])));
        assert_eq!(rules(&graph, &layout), [Rule::SharedCell]);
    }

    #[test]
    fn r6_routes_without_a_common_end_on_one_trunk() {
        let (mut graph, mut layout) = columns();
        // Edge 2 is B to A, with the style of edge 0, on the cells of edge 0.
        graph.edges.push(edge(n(1), n(0), 0));
        layout.edges.push(route(&line((2, 5), (2, 3))));
        assert_eq!(rules(&graph, &layout), [Rule::SharedCell]);
    }
}
