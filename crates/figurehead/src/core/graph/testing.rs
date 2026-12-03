//! Builders and random graphs for the tests of the graph core.

use proptest::prelude::*;

use super::{
    Direction, Edge, EdgeLabels, End, Graph, Group, GroupFlow, GroupId, Layout, MarkKind, Marks,
    Node, NodeId, Rect, Side, Sides, Size, Spacing, StyleClass,
};

pub(super) const SPACING: Spacing = Spacing {
    node_gap: 1,
    rank_gap: 2,
    padding: 1,
};

pub(super) fn node(w: usize, h: usize, group: Option<usize>) -> Node {
    let size = Size::new(w, h);
    Node {
        size,
        group: group.map(GroupId),
        ports: Sides::inside_corners(size),
        beside: None,
    }
}

pub(super) fn note(w: usize, h: usize, group: Option<usize>, target: End, side: Side) -> Node {
    Node {
        beside: Some((target, side)),
        ..node(w, h, group)
    }
}

pub(super) fn edge(from: End, to: End) -> Edge {
    Edge {
        from,
        to,
        labels: EdgeLabels::default(),
        style: StyleClass(0),
        marks: Marks::default(),
        visible: true,
        alone: false,
    }
}

pub(super) fn n(i: usize) -> End {
    End::Node(NodeId(i))
}

pub(super) fn group(parent: Option<usize>, title: Size) -> Group {
    Group {
        parent: parent.map(GroupId),
        title,
        flow: GroupFlow::Shared,
    }
}

pub(super) fn graph(
    direction: Direction,
    nodes: Vec<Node>,
    groups: Vec<Group>,
    edges: Vec<Edge>,
) -> Graph {
    Graph {
        direction,
        nodes,
        groups,
        edges,
        spacing: SPACING,
    }
}

pub(super) const DIRECTIONS: [Direction; 4] = [
    Direction::TopDown,
    Direction::BottomUp,
    Direction::LeftRight,
    Direction::RightLeft,
];

/// A random graph: nodes, nested groups, notes, and edges between
/// nodes, notes and groups, with self loops, parallel edges and cycles.
/// The group of a note is random: the core uses the group of its target.
pub(super) fn graphs() -> impl Strategy<Value = Graph> {
    graphs_with(Shape::ANY)
}

/// The limits of a random graph
#[derive(Debug, Clone, Copy)]
pub(super) struct Shape {
    /// The smallest width and height of a node
    pub min_side: usize,
    /// The smallest gaps and padding
    pub min_gap: usize,
    /// The number of edge styles
    pub styles: u8,
    /// Random marks at the ends of the edges
    pub marks: bool,
    /// A mark at the end of each edge, as a flowchart arrow
    pub end_marks: bool,
    /// Random invisible edges
    pub invisible: bool,
    /// Random labels at the start, the middle and the end of the edges
    pub labels: bool,
    /// Each edge shares no cell (`Edge::alone`)
    pub alone: bool,
    /// Random flows of the groups: Shared, Own (with a random direction)
    /// or Row
    pub flows: bool,
}

impl Shape {
    pub const ANY: Shape = Shape {
        min_side: 1,
        min_gap: 0,
        styles: 1,
        marks: false,
        end_marks: false,
        invisible: true,
        labels: false,
        alone: false,
        flows: false,
    };
}

/// A random graph with the limits of `shape`
pub(super) fn graphs_with(shape: Shape) -> BoxedStrategy<Graph> {
    let graphs = labelled(shape);
    if !shape.flows {
        return graphs;
    }
    // The flows come after the graph, so that the graphs without flows
    // stay the same graphs for one seed.
    graphs
        .prop_flat_map(|g| {
            let (groups, edges) = (g.groups.len(), g.edges.len());
            let index = any::<prop::sample::Index>;
            (
                Just(g),
                prop::collection::vec((0usize..6, 0usize..4), groups),
                // Some edges join two members of one group, so that a group
                // with its own layout has edges of its own (the border rule
                // makes such a group Shared for an edge that leaves it).
                prop::collection::vec((any::<bool>(), index(), index(), index()), edges),
            )
        })
        .prop_map(|(mut g, flows, inner)| {
            for (group, (kind, d)) in g.groups.iter_mut().zip(flows) {
                group.flow = match kind {
                    0..=2 => GroupFlow::Shared,
                    3 | 4 => GroupFlow::Own(DIRECTIONS[d]),
                    _ => GroupFlow::Row,
                };
            }
            if !g.groups.is_empty() {
                for (k, (join, h, a, b)) in inner.into_iter().enumerate() {
                    let h = GroupId(h.index(g.groups.len()));
                    let members: Vec<usize> = (0..g.nodes.len())
                        .filter(|&v| g.nodes[v].beside.is_none() && g.nodes[v].group == Some(h))
                        .collect();
                    if join && !members.is_empty() {
                        g.edges[k].from = n(members[a.index(members.len())]);
                        g.edges[k].to = n(members[b.index(members.len())]);
                    }
                }
            }
            g
        })
        .boxed()
}

/// A random graph with the limits of `shape`, with labels if it asks
fn labelled(shape: Shape) -> BoxedStrategy<Graph> {
    let graphs = unlabelled(shape);
    if !shape.labels {
        return graphs.boxed();
    }
    // The labels come after the graph, so that the graphs without labels
    // stay the same graphs for one seed.
    graphs
        .prop_flat_map(|g| {
            let count = g.edges.len();
            let size = prop::option::of((1usize..6, 1usize..3));
            (
                Just(g),
                prop::collection::vec(prop::array::uniform3(size), count),
            )
        })
        .prop_map(|(mut g, texts)| {
            let size = |t: Option<(usize, usize)>| t.map(|(w, h)| Size::new(w, h));
            for (edge, t) in g.edges.iter_mut().zip(texts) {
                edge.labels = EdgeLabels {
                    start: size(t[0]),
                    middle: size(t[1]),
                    end: size(t[2]),
                };
            }
            g
        })
        .boxed()
}

/// A random graph with the limits of `shape`, without labels
fn unlabelled(shape: Shape) -> impl Strategy<Value = Graph> {
    let low = shape.min_side.max(1);
    let sizes = (low..9.max(low + 1), low..5.max(low + 1));
    let index = any::<prop::sample::Index>;
    let maybe = any::<Option<prop::sample::Index>>;
    (
        prop::collection::vec((sizes.clone(), maybe()), 1..12),
        prop::collection::vec((maybe(), (0usize..7, 0usize..3)), 0..6),
        prop::collection::vec((sizes, index(), any::<bool>(), 0usize..4, maybe()), 0..4),
        prop::collection::vec(
            (
                index(),
                index(),
                0u8..10,
                any::<u8>(),
                any::<(bool, bool, bool)>(),
            ),
            0..16,
        ),
        (0usize..4, 0usize..3, 0usize..4, 0usize..3),
    )
        .prop_map(
            move |(raw_nodes, raw_groups, raw_notes, raw_edges, (d, gap, rank_gap, pad))| {
                // A parent always has a smaller index, so the tree has no cycle.
                let groups: Vec<Group> = raw_groups
                    .iter()
                    .enumerate()
                    .map(|(i, (parent, title))| {
                        let parent = parent.filter(|_| i > 0).map(|p| p.index(i));
                        group(parent, Size::new(title.0, title.1))
                    })
                    .collect();
                let pick = |g: Option<prop::sample::Index>| {
                    g.filter(|_| !groups.is_empty())
                        .map(|g| g.index(groups.len()))
                };
                let mut nodes: Vec<Node> = raw_nodes
                    .iter()
                    .map(|((w, h), g)| node(*w, *h, pick(*g)))
                    .collect();
                let base = nodes.len();
                for ((w, h), target, on_group, side, g) in raw_notes {
                    let target = if on_group && !groups.is_empty() {
                        End::Group(GroupId(target.index(groups.len())))
                    } else {
                        n(target.index(base))
                    };
                    nodes.push(note(w, h, pick(g), target, Side::ALL[side]));
                }
                let end = |i: prop::sample::Index, kind: u8| {
                    if kind == 0 && !groups.is_empty() {
                        End::Group(GroupId(i.index(groups.len())))
                    } else {
                        n(i.index(nodes.len()))
                    }
                };
                let edges = raw_edges
                    .into_iter()
                    .map(|(a, b, kind, style, (start, end_mark, hidden))| Edge {
                        style: StyleClass(style % shape.styles.max(1)),
                        marks: Marks {
                            start: (shape.marks && start).then_some(MarkKind(0)),
                            end: (shape.end_marks || (shape.marks && end_mark))
                                .then_some(MarkKind(0)),
                        },
                        visible: !(shape.invisible && hidden),
                        alone: shape.alone,
                        ..edge(end(a, kind), end(b, kind % 5))
                    })
                    .collect();
                Graph {
                    direction: DIRECTIONS[d],
                    nodes,
                    groups,
                    edges,
                    spacing: Spacing {
                        node_gap: gap + shape.min_gap,
                        rank_gap: rank_gap + shape.min_gap,
                        padding: pad + shape.min_gap,
                    },
                }
            },
        )
}
