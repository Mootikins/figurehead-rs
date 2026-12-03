//! State diagram layout on the graph core (plan item B14).
//!
//! The state tree becomes one `Graph`: each state is a node, each
//! composite state is a group with its own layout (`GroupFlow::Own`), and
//! each concurrent region is a group in its composite. A work list, not a
//! recursion, walks the nested databases, so a deep nest needs no deep
//! stack. A note is a node beside its state, with a dotted connector.

use std::collections::HashMap;

use tracing::{debug, span, Level};

use super::database::{
    NotePosition, StateDatabase, StateKind, StateScope, END_TERMINAL, START_TERMINAL,
};
use crate::core::graph::{
    self, Edge, EdgeLabels, End, Graph, Group, GroupFlow, GroupId, Item, Layout, MarkKind, Marks,
    Node, NodeId, Side, Sides, Size, Spacing, Span, StyleClass,
};
use crate::core::{text_cells, wrap_label, Direction, NodeShape};

/// The width of a choice diamond
const CHOICE_WIDTH: usize = 5;
/// The width of a fork or join bar
const BAR_WIDTH: usize = 9;
/// The smallest width of a state box
const MIN_STATE_WIDTH: usize = 8;
/// The most text columns in a note before it wraps
const NOTE_WRAP_WIDTH: usize = 28;

/// What a node of the graph draws
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A state box with its label
    State(String),
    /// The start or the end terminal
    Terminal {
        start: bool,
    },
    Choice,
    /// A fork or a join bar
    Bar,
    /// A note box with its lines
    Note(Vec<String>),
}

/// The line style of an edge
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Line {
    /// A transition, with an arrow at its end
    Transition,
    /// The dotted connector of a note
    Note,
}

/// The layout of a state diagram, ready to draw
#[derive(Debug, Default)]
pub(crate) struct StateLayout {
    pub layout: Option<Layout>,
    /// What each node of the layout draws
    pub shapes: Vec<Shape>,
    /// The title of each group (empty for a region) and its depth
    pub groups: Vec<(String, usize)>,
    /// The line style of each edge
    pub lines: Vec<Line>,
    /// The label texts at their cells
    pub texts: Vec<(String, usize, usize)>,
    pub footnotes: Vec<String>,
    pub problems: Vec<(String, String)>,
    /// The lines of each floating note (a note without a state): it
    /// stands below the diagram
    pub floating: Vec<Vec<String>>,
}

/// The direction of a `direction` statement; `None` for no statement
fn direction_of(text: Option<&str>) -> Option<Direction> {
    match text? {
        "BT" => Some(Direction::BottomUp),
        "LR" => Some(Direction::LeftRight),
        "RL" => Some(Direction::RightLeft),
        "TB" | "TD" => Some(Direction::TopDown),
        _ => None,
    }
}

/// The size of a state box for `label`
fn state_size(label: &str) -> Size {
    Size::new((text_cells(label) + 4).max(MIN_STATE_WIDTH), 3)
}

/// One nested database on the work list
struct Work<'a> {
    db: StateScope<'a>,
    /// The group of its states (`None` at the top level)
    group: Option<GroupId>,
    direction: Direction,
}

/// Lay out the state tree of `db` on the graph core
pub(crate) fn layout(db: &StateDatabase) -> StateLayout {
    let _span = span!(Level::INFO, "state_layout", states = db.state_count()).entered();
    let top = direction_of(db.direction()).unwrap_or(Direction::TopDown);
    let mut nodes: Vec<Node> = Vec::new();
    let mut shapes: Vec<Shape> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut titles: Vec<(String, usize)> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut labels: Vec<Option<String>> = Vec::new();
    let mut directions: Vec<Direction> = Vec::new();
    let mut floating: Vec<Vec<String>> = Vec::new();
    let mut work = vec![Work {
        db: db.root(),
        group: None,
        direction: top,
    }];
    while let Some(Work {
        db,
        group,
        direction,
    }) = work.pop()
    {
        let depth = group.map_or(0, |g| titles[g.0].1 + 1);
        if db.has_regions() {
            // Each region is a group without a title in the composite.
            for region in db.regions().into_iter().rev() {
                let g = GroupId(groups.len());
                groups.push(Group {
                    parent: group,
                    title: Size::default(),
                    flow: GroupFlow::Shared,
                });
                titles.push((String::new(), depth));
                work.push(Work {
                    db: region,
                    group: Some(g),
                    direction,
                });
            }
            continue;
        }
        // The ends of this level: its states and its composites. Terminal
        // ids repeat at each level; the other ids are global.
        let mut ends: HashMap<&str, End> = HashMap::new();
        let mut inner = Vec::new();
        for state in db.states() {
            let kind = db.kind_of(&state.id);
            if let (StateKind::Composite, Some(child)) = (kind, db.composite(&state.id)) {
                let g = GroupId(groups.len());
                let own = direction_of(child.direction()).unwrap_or(direction);
                let title = graph::padded_size(&state.label);
                groups.push(Group {
                    parent: group,
                    // The title row and the row of the divider below it
                    title: Size::new(title.w, 2),
                    flow: if child.has_regions() {
                        GroupFlow::Row
                    } else {
                        GroupFlow::Own(own)
                    },
                });
                titles.push((state.label.clone(), depth));
                ends.insert(&state.id, End::Group(g));
                inner.push(Work {
                    db: child,
                    group: Some(g),
                    direction: own,
                });
                continue;
            }
            let (shape, size) = match kind {
                // A pseudo-state is one row: its glyph or its bar
                StateKind::Choice => (Shape::Choice, Size::new(CHOICE_WIDTH, 1)),
                StateKind::Fork | StateKind::Join => (Shape::Bar, Size::new(BAR_WIDTH, 1)),
                _ if state.shape == NodeShape::Terminal => (
                    Shape::Terminal {
                        start: state.id == START_TERMINAL,
                    },
                    Size::new(3, 1),
                ),
                _ => (Shape::State(state.label.clone()), state_size(&state.label)),
            };
            ends.insert(&state.id, End::Node(NodeId(nodes.len())));
            nodes.push(Node {
                size,
                group,
                ports: Sides::rank_sides(size, direction),
                beside: None,
            });
            shapes.push(shape);
            names.push(match state.id.as_str() {
                START_TERMINAL | END_TERMINAL => "[*]".to_string(),
                id => id.to_string(),
            });
            directions.push(direction);
        }
        // A transition that repeats an earlier one (the same ends and the
        // same label) draws one line.
        let mut seen: Vec<(&str, &str, Option<&str>)> = Vec::new();
        for t in db.transitions() {
            let (Some(&from), Some(&to)) = (ends.get(t.from.as_str()), ends.get(t.to.as_str()))
            else {
                continue;
            };
            let key = (t.from.as_str(), t.to.as_str(), t.label.as_deref());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let label = t.label.clone().filter(|l| !l.is_empty());
            edges.push(Edge {
                from,
                to,
                labels: EdgeLabels {
                    middle: label.as_deref().map(graph::padded_size),
                    ..EdgeLabels::default()
                },
                style: StyleClass(0),
                marks: Marks {
                    start: None,
                    end: Some(MarkKind(0)),
                },
                visible: true,
                alone: false,
            });
            lines.push(Line::Transition);
            labels.push(label);
        }
        for note in db.notes() {
            let text = note.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let rows = wrap_label(&text, NOTE_WRAP_WIDTH);
            let width = rows.iter().map(|l| text_cells(l)).max().unwrap_or(0) + 4;
            let size = Size::new(width, rows.len() + 2);
            let target = note.target.as_deref().and_then(|id| ends.get(id)).copied();
            let Some(target) = target else {
                floating.push(rows);
                continue;
            };
            let side = match note.position {
                NotePosition::LeftOf => Side::Left,
                _ => Side::Right,
            };
            let v = NodeId(nodes.len());
            nodes.push(Node {
                size,
                group,
                ports: Sides::inside_corners(size),
                beside: Some((target, side)),
            });
            shapes.push(Shape::Note(rows));
            names.push("note".to_string());
            directions.push(direction);
            edges.push(Edge {
                from: End::Node(v),
                to: target,
                labels: EdgeLabels::default(),
                style: StyleClass(1),
                marks: Marks::default(),
                visible: true,
                alone: false,
            });
            lines.push(Line::Note);
            labels.push(None);
        }
        work.extend(inner.into_iter().rev());
    }
    if nodes.is_empty() && groups.is_empty() {
        return StateLayout {
            floating,
            ..StateLayout::default()
        };
    }
    // A state with a self loop or a note has ports on each side: the loop
    // goes around it, and the connector of a note meets it at the side of
    // the note.
    let looped: Vec<bool> = (0..nodes.len())
        .map(|v| {
            let me = End::Node(NodeId(v));
            edges.iter().zip(&lines).any(|(e, line)| {
                (e.from == me && e.to == me) || (*line == Line::Note && e.to == me)
            })
        })
        .collect();
    let ports = |v: usize, size: Size| {
        if size.h == 1 {
            // A pseudo-state of one row: lines meet it at the middle cell of
            // the left and the right side, and at each cell of the top and
            // the bottom but the ends (a terminal glyph has its center
            // there)
            let across = Span {
                start: 1,
                end: size.w.saturating_sub(1).max(1),
            };
            let side = Span { start: 0, end: 1 };
            let none = Span { start: 0, end: 0 };
            // The sides that face the ranks; each side for a self loop
            let down = matches!(directions[v], Direction::TopDown | Direction::BottomUp);
            let (a, b) = match (looped[v], down) {
                (true, _) => (across, side),
                (false, true) => (across, none),
                (false, false) => (none, side),
            };
            Sides {
                top: a,
                bottom: a,
                left: b,
                right: b,
            }
        } else if looped[v] || matches!(shapes[v], Shape::Note(_)) {
            Sides::off_corners(size)
        } else {
            Sides::rank_sides(size, directions[v])
        }
    };
    for (v, node) in nodes.iter_mut().enumerate() {
        node.ports = ports(v, node.size);
    }
    let mut graph = Graph {
        direction: top,
        nodes,
        groups,
        edges,
        spacing: Spacing {
            node_gap: 4,
            rank_gap: 3,
            padding: 1,
        },
    };
    let out = graph::layout_widened(&mut graph, 1, true, ports);
    graph::debug_assert_sound(&graph, &out);
    debug!(
        width = out.size.w,
        height = out.size.h,
        violations = out.violations.len(),
        "state layout done"
    );
    let texts: Vec<EdgeLabels<String>> = labels
        .iter()
        .map(|l| EdgeLabels {
            middle: l.clone(),
            ..EdgeLabels::default()
        })
        .collect();
    let placed = graph::label_texts(&out, &texts, 1);
    let name = |end: End| match end {
        End::Node(v) => names[v.0].clone(),
        End::Group(g) => titles[g.0].0.clone(),
    };
    let problems = graph::problems(&out, &placed, |item| match item {
        Item::Edge(e) => {
            let edge = &graph.edges[e.0];
            format!("{} to {}", name(edge.from), name(edge.to))
        }
        Item::Node(v) => names[v.0].clone(),
        Item::Group(g) => titles[g.0].0.clone(),
    });
    StateLayout {
        layout: Some(out),
        shapes,
        groups: titles,
        lines,
        // A label of more lines: one text for each line
        texts: placed
            .texts
            .into_iter()
            .flatten()
            .flat_map(|(text, x, y)| {
                text.split('\n')
                    .enumerate()
                    .map(|(i, line)| (line.to_string(), x, y + i))
                    .collect::<Vec<_>>()
            })
            .collect(),
        footnotes: placed.footnotes,
        problems,
        floating,
    }
}
