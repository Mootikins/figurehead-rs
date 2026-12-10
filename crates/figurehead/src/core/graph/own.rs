//! Groups with a direction of their own (`GroupFlow::Own`).
//!
//! The border rule (plan section 2.1, as `externalConnections` in
//! Mermaid): an edge between a member of an `Own` group and an end outside
//! it makes the group `Shared`. An edge to the group itself ends at its
//! border, and keeps the group `Own`.
//!
//! The core lays out each `Own` group alone, in its direction, from the
//! innermost groups out. The parent layout then holds the group as one
//! box of that size. A work list replaces the recursion, so that a deep
//! nesting does not need a deep stack.

use std::cmp::Reverse;

use super::tree::Tree;
use super::{
    Direction, Edge, EdgeId, End, Fallback, Graph, Group, GroupBox, GroupFlow, GroupId, Item,
    Layout, Node, NodeId, Rect, Route, Sides, Size, Span,
};

/// The direction of each group that keeps its own layout after the border
/// rule; `None` for the other groups
pub(crate) fn flows(graph: &Graph) -> Vec<Option<Direction>> {
    flows_in(graph, &Tree::new(graph))
}

fn flows_in(graph: &Graph, tree: &Tree) -> Vec<Option<Direction>> {
    let mut flows: Vec<Option<Direction>> = graph
        .groups
        .iter()
        .map(|g| match g.flow {
            GroupFlow::Own(d) => Some(d),
            _ => None,
        })
        .collect();
    if flows.iter().all(Option::is_none) {
        return flows;
    }
    // The groups that hold an end, without the end itself
    let holders = |end: End| -> Vec<usize> {
        let start = match end {
            End::Node(v) => container(graph, tree, v),
            End::Group(h) => tree.parent[h.0],
        };
        tree.up(start).take_while(|&c| c != tree.top()).collect()
    };
    for e in &graph.edges {
        let (a, b) = (holders(e.from), holders(e.to));
        let one_side = a
            .iter()
            .filter(|g| !b.contains(g))
            .chain(b.iter().filter(|g| !a.contains(g)));
        for &g in one_side {
            if e.from != End::Group(GroupId(g)) && e.to != End::Group(GroupId(g)) {
                flows[g] = None;
            }
        }
    }
    flows
}

/// The container (a group, or `tree.top()`) of node `v`
fn container(graph: &Graph, tree: &Tree, v: NodeId) -> usize {
    graph
        .group_of(v)
        .map_or(tree.top(), |g| g.0)
        .min(tree.top())
}

/// One layout of the work list: the members of one `Own` group, or of the
/// top level
struct Part {
    layout: Layout,
    /// The node of the graph for each node of the part; `Err(g)` for the
    /// box of the `Own` group `g`
    nodes: Vec<Result<usize, usize>>,
    /// The group of the graph for each group of the part
    groups: Vec<usize>,
    /// The edge of the graph for each edge of the part
    edges: Vec<usize>,
}

/// A flat layout of one part (see `layout`): the layered layout gives it
pub(crate) type Flat<'a> = dyn Fn(&Graph, usize, &[Option<usize>]) -> Layout + 'a;

/// The layout of a graph with `Own` groups (see the module text); `None`
/// if no group keeps its own layout. `flat` lays out one part, with the
/// number of footnotes before it, and the node of the graph for each node
/// of the part (`None` for the box of an `Own` group).
pub(crate) fn layout(graph: &Graph, flat: &Flat) -> Option<Layout> {
    let tree = Tree::new(graph);
    let top = tree.top();
    let flows = flows_in(graph, &tree);
    if flows.iter().all(Option::is_none) {
        return None;
    }
    // The part of each container: the innermost `Own` group that holds
    // it (not itself), or the top level
    let mut part_of = vec![top; top + 1];
    for &g in &tree.down {
        let p = tree.parent[g];
        part_of[g] = if p != top && flows[p].is_some() {
            p
        } else {
            part_of[p]
        };
    }
    let home = |c: usize| {
        if c != top && flows[c].is_some() {
            c
        } else {
            part_of[c]
        }
    };
    let node_part: Vec<usize> = (0..graph.nodes.len())
        .map(|v| home(container(graph, &tree, NodeId(v))))
        .collect();
    // The part of each edge: the outer part that both ends can be in. An
    // end at an `Own` group can be in the group (from inside) or in its
    // parent part (from outside).
    let parts_of = |end: End| -> [Option<usize>; 2] {
        match end {
            End::Node(v) => [Some(node_part[v.0]), None],
            End::Group(h) if flows[h.0].is_some() => [Some(part_of[h.0]), Some(h.0)],
            End::Group(h) => [Some(part_of[h.0]), None],
        }
    };
    let mut edge_part = Vec::with_capacity(graph.edges.len());
    for e in &graph.edges {
        let to = parts_of(e.to);
        let common = parts_of(e.from)
            .into_iter()
            .flatten()
            .find(|p| to.contains(&Some(*p)));
        // The border rule makes this impossible; the flat layout is safe.
        edge_part.push(common?);
    }

    // The work list: the `Own` groups from the deepest, then the top level
    let mut order: Vec<usize> = (0..top).filter(|&g| flows[g].is_some()).collect();
    order.sort_by_key(|&g| Reverse(tree.depth[g]));
    order.push(top);

    // The members of each part, in order: plain groups (each parent before
    // its children), nodes, the boxes of `Own` groups, and edges
    let mut member_groups = vec![Vec::new(); top + 1];
    let mut boxes = vec![Vec::new(); top + 1];
    for &g in &tree.down {
        if flows[g].is_none() {
            member_groups[part_of[g]].push(g);
        }
    }
    for g in 0..top {
        if flows[g].is_some() {
            boxes[part_of[g]].push(g);
        }
    }
    let mut member_nodes = vec![Vec::new(); top + 1];
    for (v, &p) in node_part.iter().enumerate() {
        member_nodes[p].push(v);
    }
    let mut member_edges = vec![Vec::new(); top + 1];
    for (e, &p) in edge_part.iter().enumerate() {
        member_edges[p].push(e);
    }
    // The index of each node, group and `Own` box in its part. Each one is
    // in one part only, so one list serves all parts.
    let mut node_index = vec![usize::MAX; graph.nodes.len()];
    let mut index = vec![usize::MAX; top];
    let mut boxed = vec![usize::MAX; top];

    // The number of line ends of the parent part at each `Own` group, and
    // the groups with a self loop (it goes around the box)
    let mut met = vec![0usize; top];
    let mut looped = vec![false; top];
    for (e, edge) in graph.edges.iter().enumerate() {
        for end in [edge.from, edge.to] {
            if let End::Group(h) = end {
                if flows[h.0].is_some() && edge_part[e] == part_of[h.0] {
                    met[h.0] += 1;
                    looped[h.0] |= edge.from == edge.to;
                }
            }
        }
    }
    let mut parts: Vec<Option<Part>> = (0..=top).map(|_| None).collect();
    let mut notes = 0;
    for &c in &order {
        let direction = if c == top {
            graph.direction
        } else {
            flows[c].unwrap_or(graph.direction)
        };
        // The groups: the `Own` group itself first (as a plain group), then
        // the plain groups of the part, each parent before its children
        let mut groups: Vec<usize> = Vec::new();
        if c != top {
            groups.push(c);
        }
        groups.extend(&member_groups[c]);
        for (k, &g) in groups.iter().enumerate() {
            index[g] = k;
        }
        let group_in = |container: usize| -> Option<GroupId> {
            (container != top && index[container] != usize::MAX).then(|| GroupId(index[container]))
        };
        let nodes: Vec<Result<usize, usize>> = member_nodes[c]
            .iter()
            .map(|&v| Ok(v))
            .chain(boxes[c].iter().map(|&g| Err(g)))
            .collect();
        for (k, n) in nodes.iter().enumerate() {
            match *n {
                Ok(v) => node_index[v] = k,
                Err(g) => boxed[g] = k,
            }
        }
        let end_in = |end: End| match end {
            End::Node(v) => End::Node(NodeId(node_index[v.0])),
            End::Group(h) if h.0 == c => End::Group(GroupId(0)),
            End::Group(h) if flows[h.0].is_some() => End::Node(NodeId(boxed[h.0])),
            End::Group(h) => End::Group(GroupId(index[h.0])),
        };
        let sub_nodes: Vec<Node> = nodes
            .iter()
            .map(|n| match *n {
                Ok(v) => {
                    let node = &graph.nodes[v];
                    Node {
                        group: group_in(container(graph, &tree, NodeId(v))),
                        beside: graph.note(NodeId(v)).map(|(t, side)| (end_in(t), side)),
                        ..node.clone()
                    }
                }
                Err(g) => {
                    let inner = parts[g].as_ref().map(|p| &p.layout);
                    let size = inner.map_or(Size::default(), |l| l.size);
                    let b = inner.and_then(|l| l.groups.first());
                    let rect = b.map_or(Rect::new(0, 0, size.w, size.h), |b| b.rect);
                    // A line to the group meets its border on the sides that
                    // face the ranks (all sides for a self loop or a note),
                    // but not on the title or the space before it.
                    let inside = Size::new(rect.w, rect.h);
                    let noted = (0..graph.nodes.len()).any(|v| {
                        graph
                            .note(NodeId(v))
                            .is_some_and(|n| n.0 == End::Group(GroupId(g)))
                    });
                    let mut on = if looped[g] || noted {
                        Sides::off_corners(inside)
                    } else {
                        Sides::rank_sides(inside, direction)
                    };
                    if let Some(b) = b.filter(|b| b.title.w > 0 && b.title.y == b.rect.y) {
                        on.top.start = on.top.start.max(b.title.right() + 1 - b.rect.x);
                        on.top.end = on.top.end.max(on.top.start);
                    }
                    // The box is the full part. A fallback route of the
                    // part can stand outside the group; then a side of the
                    // box is not the border, and it has no ports.
                    let shift = |s: Span, by: usize, keep: bool| {
                        if keep {
                            Span {
                                start: s.start + by,
                                end: s.end + by,
                            }
                        } else {
                            Span { start: 0, end: 0 }
                        }
                    };
                    let ports = Sides {
                        top: shift(on.top, rect.x, rect.y == 0),
                        bottom: shift(on.bottom, rect.x, rect.bottom() == size.h),
                        left: shift(on.left, rect.y, rect.x == 0),
                        right: shift(on.right, rect.y, rect.right() == size.w),
                    };
                    Node {
                        size,
                        group: group_in(tree.parent[g]),
                        ports,
                        beside: None,
                    }
                }
            })
            .collect();
        let sub_groups: Vec<Group> = groups
            .iter()
            .map(|&g| Group {
                parent: if g == c {
                    None
                } else {
                    group_in(tree.parent[g])
                },
                // A group that a line of the parent meets gets 3 more title
                // columns, or a column for each line end and one more, so
                // that its top border has free cells beside the title (plan
                // rule 1.2). In a left-right parent, the lines meet the
                // walls: the title gets the rows, so that the frame grows.
                // The title gets its size back below.
                title: if g == c && met[c] > 0 && graph.groups[g].title.w > 0 {
                    let more = 3.max(met[c] + 1);
                    let t = graph.groups[g].title;
                    let parent = match part_of[c] {
                        p if p == top => graph.direction,
                        p => flows[p].unwrap_or(graph.direction),
                    };
                    match parent {
                        Direction::LeftRight | Direction::RightLeft => {
                            Size::new(t.w + 3, t.h.max(met[c] + 1))
                        }
                        _ => Size::new(t.w + more, t.h),
                    }
                } else {
                    graph.groups[g].title
                },
                // A Row group keeps its dividers in the part.
                flow: match graph.groups[g].flow {
                    GroupFlow::Row => GroupFlow::Row,
                    _ => GroupFlow::Shared,
                },
            })
            .collect();
        let edges = std::mem::take(&mut member_edges[c]);
        let sub_edges: Vec<Edge> = edges
            .iter()
            .map(|&e| {
                let edge = &graph.edges[e];
                Edge {
                    from: end_in(edge.from),
                    to: end_in(edge.to),
                    ..edge.clone()
                }
            })
            .collect();
        let sub = Graph {
            direction,
            nodes: sub_nodes,
            groups: sub_groups,
            edges: sub_edges,
            spacing: graph.spacing,
        };
        // The footnotes count on over the parts, in the order of the work
        // list, so that each marker has its final width when its part
        // finds room for it.
        let map: Vec<Option<usize>> = nodes.iter().map(|n| n.ok()).collect();
        let mut layout = flat(&sub, notes, &map);
        if c != top {
            if let Some(b) = layout.groups.first_mut() {
                b.title.w = b.title.w.min(graph.groups[c].title.w);
                b.title.h = b.title.h.min(graph.groups[c].title.h);
            }
        }
        notes += layout.fallbacks.iter().filter(|f| f.note.is_some()).count();
        parts[c] = Some(Part {
            layout,
            nodes,
            groups,
            edges,
        });
    }

    // Each part at its place: the top level at (0, 0), and each `Own`
    // group at the box of its node in the part of its parent
    let mut offset = vec![(0usize, 0usize); top + 1];
    for &c in order.iter().rev().skip(1) {
        let p = part_of[c];
        let at = parts[p].as_ref().map(|part| part.layout.nodes[boxed[c]])?;
        offset[c] = (at.x + offset[p].0, at.y + offset[p].1);
    }
    let main = parts[top].as_ref()?;
    let mut out = Layout {
        size: main.layout.size,
        nodes: vec![Rect::new(0, 0, 0, 0); graph.nodes.len()],
        groups: vec![
            GroupBox {
                rect: Rect::new(0, 0, 0, 0),
                title: Rect::new(0, 0, 0, 0),
                dividers: Vec::new(),
            };
            top
        ],
        edges: vec![None; graph.edges.len()],
        violations: Vec::new(),
        fallbacks: Vec::new(),
    };
    for &c in &order {
        let part = parts[c].as_ref()?;
        let (dx, dy) = offset[c];
        let shift = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
        let item = |i: Item| match i {
            Item::Node(v) => match part.nodes[v.0] {
                Ok(v) => Item::Node(NodeId(v)),
                Err(g) => Item::Group(GroupId(g)),
            },
            Item::Group(g) => Item::Group(GroupId(part.groups[g.0])),
            Item::Edge(e) => Item::Edge(EdgeId(part.edges[e.0])),
        };
        for (k, n) in part.nodes.iter().enumerate() {
            if let Ok(v) = *n {
                out.nodes[v] = shift(part.layout.nodes[k]);
            }
        }
        for (k, &g) in part.groups.iter().enumerate() {
            let b = &part.layout.groups[k];
            out.groups[g] = GroupBox {
                rect: shift(b.rect),
                title: shift(b.title),
                dividers: b.dividers.iter().map(|d| d + dx).collect(),
            };
        }
        for (k, &e) in part.edges.iter().enumerate() {
            out.edges[e] = part.layout.edges[k].as_ref().map(|r| Route {
                cells: r.cells.translate(dx, dy),
                labels: super::EdgeLabels {
                    start: r.labels.start.map(shift),
                    middle: r.labels.middle.map(shift),
                    end: r.labels.end.map(shift),
                },
                ..r.clone()
            });
        }
        out.violations
            .extend(part.layout.violations.iter().map(|v| super::Violation {
                rule: v.rule,
                item: item(v.item),
                other: v.other.map(item),
            }));
        out.fallbacks
            .extend(part.layout.fallbacks.iter().map(|f| Fallback {
                edge: EdgeId(part.edges[f.edge.0]),
                ..*f
            }));
    }
    out.fallbacks.sort_by_key(|f| (f.edge, f.place as u8));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::{check, Direction, End, GroupFlow, GroupId, Size};
    use super::*;
    use crate::core::layered::layout;

    fn own(parent: Option<usize>, d: Direction) -> super::super::Group {
        super::super::Group {
            flow: GroupFlow::Own(d),
            ..group(parent, Size::new(3, 1))
        }
    }

    #[test]
    fn an_edge_across_the_border_makes_the_group_shared() {
        // Node 0 is in the LR group 0, node 1 is outside.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)), node(5, 3, None)],
            vec![own(None, Direction::LeftRight)],
            vec![edge(n(0), n(1))],
        );
        assert_eq!(flows(&g), [None]);
        // An edge to the group itself keeps it.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)), node(5, 3, None)],
            vec![own(None, Direction::LeftRight)],
            vec![edge(n(1), End::Group(GroupId(0)))],
        );
        assert_eq!(flows(&g), [Some(Direction::LeftRight)]);
    }

    #[test]
    fn a_row_group_keeps_its_divider_with_own_groups() {
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(3)), node(5, 3, Some(2))],
            vec![
                super::super::Group {
                    flow: GroupFlow::Row,
                    ..group(None, Size::new(3, 1))
                },
                group(Some(0), Size::default()),
                group(Some(0), Size::default()),
                own(Some(1), Direction::TopDown),
            ],
            vec![],
        );
        let out = layout(&g);
        assert_eq!(out.groups[0].dividers.len(), 1, "{:?}", out.groups);
    }

    #[test]
    fn an_own_group_has_its_direction() {
        // A chain of three nodes in an LR group, in a TB graph: the nodes
        // stand in one row, left to right.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)); 3],
            vec![own(None, Direction::LeftRight)],
            vec![edge(n(0), n(1)), edge(n(1), n(2))],
        );
        let out = layout(&g);
        assert_eq!(check(&g, &out), []);
        let [a, b, c] = [out.nodes[0], out.nodes[1], out.nodes[2]];
        assert_eq!((a.y, b.y), (b.y, c.y), "{:?}", out.nodes);
        assert!(a.right() <= b.x && b.right() <= c.x, "{:?}", out.nodes);
        let r = out.groups[0].rect;
        assert!(out.nodes.iter().all(|n| r.contains_point(n.x, n.y)));
    }

    #[test]
    fn an_edge_to_an_own_group_ends_at_its_border() {
        // Node 3 above the LR group points to the group.
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)), node(5, 3, Some(0)), node(5, 3, None)],
            vec![own(None, Direction::LeftRight)],
            vec![edge(n(0), n(1)), edge(n(2), End::Group(GroupId(0)))],
        );
        let out = layout(&g);
        assert_eq!(check(&g, &out), []);
        assert_eq!(out.nodes[0].y, out.nodes[1].y);
        assert!(out.violations.is_empty(), "{:?}", out.violations);
    }

    /// Review b4, item I3 (b12-border.mmd): X above a Shared group S with
    /// a title; the edge X -> a enters a from the top, straight, not
    /// beside the title and around a.
    #[test]
    fn a_line_into_a_member_under_the_title_enters_from_the_top() {
        // The ports face the ranks, as in a flowchart.
        let ranked = |group| super::super::Node {
            ports: super::super::Sides::rank_sides(Size::new(5, 3), Direction::TopDown),
            ..node(5, 3, group)
        };
        let g = graph(
            Direction::TopDown,
            vec![ranked(Some(0)), ranked(Some(0)), ranked(None)],
            vec![group(None, Size::new(4, 1))],
            vec![edge(n(0), n(1)), edge(n(2), n(0))],
        );
        let out = layout(&g);
        assert_eq!(check(&g, &out), []);
        let route = out.edges[1].as_ref().expect("a route");
        let last = route.cells.last().unwrap();
        assert_eq!(
            last.1 + 1,
            out.nodes[0].y,
            "{:?} {:?}",
            route.cells.to_vec(),
            out.nodes
        );
    }

    /// Review b4, item I3 (b12-owntitle.mmd): a line to an Own group with
    /// a long title meets its top border, beside the title.
    #[test]
    fn a_line_to_an_own_group_with_a_long_title_meets_the_top() {
        let mut s = own(None, Direction::LeftRight);
        s.title = Size::new(26, 1);
        let g = graph(
            Direction::TopDown,
            vec![node(5, 3, Some(0)), node(5, 3, Some(0)), node(5, 3, None)],
            vec![s],
            vec![edge(n(0), n(1)), edge(n(2), End::Group(GroupId(0)))],
        );
        let out = layout(&g);
        assert_eq!(check(&g, &out), []);
        let route = out.edges[1].as_ref().expect("a route");
        let last = route.cells.last().unwrap();
        assert_eq!(
            last.1 + 1,
            out.groups[0].rect.y,
            "{:?} {:?}",
            route.cells.to_vec(),
            out.groups
        );
    }

    /// Review b4, item I3 (docs/flowchart.md#96): in a TB group, a line
    /// from the Own group B1 to the Own group B2 below it meets B2 on its
    /// top border, not on its left side.
    #[test]
    fn a_line_between_own_groups_meets_the_rank_side() {
        let g = graph(
            Direction::LeftRight,
            vec![
                node(4, 3, Some(1)),
                node(4, 3, Some(1)),
                node(4, 3, Some(2)),
                node(4, 3, Some(2)),
            ],
            vec![
                own(None, Direction::TopDown),
                own(Some(0), Direction::RightLeft),
                own(Some(0), Direction::BottomUp),
            ],
            vec![
                edge(n(0), n(1)),
                edge(n(2), n(3)),
                edge(End::Group(GroupId(1)), End::Group(GroupId(2))),
            ],
        );
        let out = layout(&g);
        assert_eq!(check(&g, &out), []);
        let route = out.edges[2].as_ref().expect("a route");
        let last = route.cells.last().unwrap();
        assert_eq!(
            last.1 + 1,
            out.groups[2].rect.y,
            "{:?} {:?}",
            route.cells.to_vec(),
            out.groups
        );
    }

    /// `depth` groups, each in the one before, each with one node. The
    /// directions alternate (TB, LR) if `alternate`.
    fn nested(depth: usize, alternate: bool) -> super::super::Graph {
        let groups = (0..depth)
            .map(|k| {
                let d = if alternate && k % 2 == 1 {
                    Direction::LeftRight
                } else {
                    Direction::TopDown
                };
                let parent = k.checked_sub(1);
                if alternate {
                    own(parent, d)
                } else {
                    group(parent, Size::new(3, 1))
                }
            })
            .collect();
        let nodes = (0..depth).map(|k| node(5, 3, Some(k))).collect();
        graph(Direction::TopDown, nodes, groups, vec![])
    }

    /// Lay out `graph` with the layered layout on a thread with a stack
    /// of 256 KiB, in `limit`
    fn layout_on_a_small_stack(mut graph: super::super::Graph, limit: std::time::Duration) {
        let (done, wait) = std::sync::mpsc::channel();
        let start = std::time::Instant::now();
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let ports = |_: usize, size: Size| super::super::Sides::off_corners(size);
                let out = crate::core::layered::try_layout(&mut graph, ports, |_| None);
                let _ = done.send(out.nodes.len());
            })
            .expect("a thread");
        let got = wait.recv_timeout(limit);
        assert!(got.is_ok(), "no layout in {:?}", start.elapsed());
    }

    fn limit() -> std::time::Duration {
        if cfg!(debug_assertions) {
            std::time::Duration::from_secs(30)
        } else {
            std::time::Duration::from_millis(500)
        }
    }

    #[test]
    fn nested_own_groups_need_no_deep_stack() {
        layout_on_a_small_stack(nested(64, true), limit());
    }

    #[test]
    fn nested_shared_groups_need_no_deep_stack() {
        layout_on_a_small_stack(nested(64, false), limit());
    }

    #[test]
    #[ignore = "stress test: 5000 nested groups"]
    fn deep_own_groups_need_no_deep_stack() {
        layout_on_a_small_stack(nested(5000, true), limit());
    }

    #[test]
    #[ignore = "stress test: 5000 nested groups"]
    fn deep_shared_groups_need_no_deep_stack() {
        layout_on_a_small_stack(nested(5000, false), limit());
    }
}
