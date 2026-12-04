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

/// Lay out the state tree of `db` on the graph core. A choice node is as
/// wide as its glyph (`choice_width` cells), so that each line meets it.
pub(crate) fn layout(db: &StateDatabase, choice_width: usize) -> StateLayout {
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
    // The end of each state id over all levels (the first declaration in
    // the order of the walk), and the transitions whose ends are known
    // when all levels have their nodes
    let mut named: HashMap<String, End> = HashMap::new();
    type Pending = (
        Result<End, String>,
        Result<End, String>,
        Option<String>,
        String,
    );
    let mut pending: Vec<Pending> = Vec::new();
    // A state or a transition that has no place in the layout
    let mut lost: Vec<(String, String)> = Vec::new();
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
            // Each region is a group without a title in the composite. The
            // groups are in the order of the source. The work stack takes
            // the first region first.
            let first = groups.len();
            let regions = db.regions();
            for _ in &regions {
                groups.push(Group {
                    parent: group,
                    title: Size::default(),
                    flow: GroupFlow::Shared,
                });
                titles.push((String::new(), depth));
            }
            for (i, region) in regions.into_iter().enumerate().rev() {
                work.push(Work {
                    db: region,
                    group: Some(GroupId(first + i)),
                    direction,
                });
            }
        }
        // The regions hold the states of a composite with regions; its
        // transitions and notes (between regions) are of this level.
        let states = if db.has_regions() {
            for state in db.states() {
                let reason = "the state is in no region of its composite state, so it is not drawn";
                lost.push((state.id.clone(), reason.to_string()));
            }
            &[][..]
        } else {
            db.states()
        };
        // The ends of this level: its states and its composites. Terminal
        // ids repeat at each level; the other ids are global.
        let mut ends: HashMap<&str, End> = HashMap::new();
        let mut inner = Vec::new();
        for state in states {
            let kind = db.kind_of(&state.id);
            if let (StateKind::Composite, Some(child)) = (kind, db.composite(&state.id)) {
                let g = GroupId(groups.len());
                let own = direction_of(child.direction()).unwrap_or(direction);
                let title = graph::padded_size(&state.label);
                groups.push(Group {
                    parent: group,
                    // The top border, the title row and the divider row: no
                    // route crosses the last two (see `check::title_band`)
                    title: Size::new(title.w, 3),
                    flow: if child.has_regions() {
                        GroupFlow::Row
                    } else {
                        GroupFlow::Own(own)
                    },
                });
                titles.push((state.label.clone(), depth));
                ends.insert(&state.id, End::Group(g));
                named.entry(state.id.clone()).or_insert(End::Group(g));
                inner.push(Work {
                    db: child,
                    group: Some(g),
                    direction: own,
                });
                continue;
            }
            let (shape, size) = match kind {
                // A pseudo-state is one row: its glyph or its bar
                StateKind::Choice => (Shape::Choice, Size::new(choice_width, 1)),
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
            named
                .entry(state.id.clone())
                .or_insert(End::Node(NodeId(nodes.len())));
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
            let key = (t.from.as_str(), t.to.as_str(), t.label.as_deref());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            // An end of this level now; an end inside a composite (the line
            // reaches the inner state) when all levels have their nodes
            let end = |id: &str| ends.get(id).copied().ok_or_else(|| id.to_string());
            let label = t
                .label
                .as_deref()
                .map(str::to_string)
                .filter(|l| !l.is_empty());
            let shown = |id: &str| match id {
                START_TERMINAL | END_TERMINAL => "[*]".to_string(),
                id => id.to_string(),
            };
            let name = format!("{} to {}", shown(&t.from), shown(&t.to));
            pending.push((end(&t.from), end(&t.to), label, name));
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
    for (from, to, label, name) in pending {
        let find = |end: Result<End, String>| end.or_else(|id| named.get(&id).copied().ok_or(()));
        let (Ok(from), Ok(to)) = (find(from), find(to)) else {
            let reason = "a state of the transition is in no region of its composite state, so the transition is not drawn";
            lost.push((name, reason.to_string()));
            continue;
        };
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
    if nodes.is_empty() && groups.is_empty() {
        return StateLayout {
            floating,
            problems: lost,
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
    // A choice with more lines on a side than its glyph has cells is a
    // box with the glyph as its text (see below).
    let boxed: Vec<std::cell::Cell<bool>> = vec![std::cell::Cell::new(false); nodes.len()];
    let ports = |v: usize, size: Size| {
        if shapes[v] == Shape::Choice && !boxed[v].get() {
            // A line meets a choice at its glyph, on each side: the glyph
            // fills the node, and the node does not grow.
            let all = Span {
                start: 0,
                end: choice_width,
            };
            let row = Span { start: 0, end: 1 };
            Sides {
                top: all,
                bottom: all,
                left: row,
                right: row,
            }
        } else if size.h == 1 {
            // A pseudo-state of one row: lines meet it at the middle cell of
            // the left and the right side, and at each cell of the top and
            // the bottom but the ends (a terminal glyph has its center
            // there). A glyph of 1 or 2 cells has no ends to skip.
            let across = if size.w <= 2 {
                Span {
                    start: 0,
                    end: size.w,
                }
            } else {
                Span {
                    start: 1,
                    end: size.w - 1,
                }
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
    let out = match crate::core::layered::try_layout(&mut graph, ports) {
        Err(small) if !small.is_empty() && small.iter().all(|&v| shapes[v] == Shape::Choice) => {
            for v in small {
                boxed[v].set(true);
                let size = Size::new(choice_width + 4, 3);
                graph.nodes[v].size = size;
                graph.nodes[v].ports = ports(v, size);
            }
            crate::core::layered::try_layout(&mut graph, ports)
        }
        result => result,
    }
    .unwrap_or_else(|_| graph::layout_widened(&mut graph, 1, true, ports));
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
    let mut problems = graph::problems(&out, &placed, |item| match item {
        Item::Edge(e) => {
            let edge = &graph.edges[e.0];
            format!("{} to {}", name(edge.from), name(edge.to))
        }
        Item::Node(v) => names[v.0].clone(),
        Item::Group(g) => titles[g.0].0.clone(),
    });
    problems.extend(lost);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Parser, Rect};
    use crate::plugins::state::StateParser;

    fn parsed(input: &str) -> StateDatabase {
        let mut db = StateDatabase::new();
        StateParser::new().parse(input, &mut db).unwrap();
        db
    }

    /// The box of the state with this label
    fn state_box(placed: &StateLayout, label: &str) -> Rect {
        let out = placed.layout.as_ref().unwrap();
        let v = placed
            .shapes
            .iter()
            .position(|s| *s == Shape::State(label.to_string()))
            .unwrap_or_else(|| panic!("no state {label}"));
        out.nodes[v]
    }

    /// True if a route of the layout joins the boxes of `a` and `b`
    fn joined(placed: &StateLayout, a: &str, b: &str) -> bool {
        let (ra, rb) = (state_box(placed, a), state_box(placed, b));
        let near = |r: Rect, (x, y): (usize, usize)| {
            let (x, y) = (x as i64, y as i64);
            let (l, t, rr, bb) = (r.x as i64, r.y as i64, r.right() as i64, r.bottom() as i64);
            (x >= l - 1 && x <= rr && y >= t - 1 && y <= bb)
                && !(x >= l && x < rr && y >= t && y < bb)
        };
        let out = placed.layout.as_ref().unwrap();
        out.edges.iter().flatten().any(|route| {
            let (first, last) = (route.cells.first().unwrap(), route.cells.last().unwrap());
            near(ra, first) && near(rb, last)
        })
    }

    /// Review b4 of B14, item I1 (b14-cross.mmd): a transition across the
    /// border of a composite reaches the inner state (plan 2.1, D7).
    #[test]
    fn a_transition_across_a_composite_border_reaches_the_inner_state() {
        let placed = layout(
            &parsed("stateDiagram-v2\n  state A {\n    X --> Z\n  }\n  X --> Y\n  W --> Z\n"),
            1,
        );
        assert!(joined(&placed, "X", "Y"), "X --> Y");
        assert!(joined(&placed, "W", "Z"), "W --> Z");
        assert!(joined(&placed, "X", "Z"), "X --> Z");
    }

    /// Review of B15, item I4 (b15-xregion.mmd): a transition between two
    /// concurrent regions is drawn, with its label.
    #[test]
    fn a_transition_between_regions_is_drawn() {
        let placed = layout(
            &parsed(
                "stateDiagram-v2\n  state A {\n    X --> Y\n    --\n    P --> Q\n  }\n  Y --> P : across\n",
            ),
            1,
        );
        assert!(joined(&placed, "Y", "P"), "Y --> P");
        assert!(placed.texts.iter().any(|t| t.0 == "across"));
        // The regions stand side by side, with a divider between them.
        let out = placed.layout.as_ref().unwrap();
        let (a, b) = (state_box(&placed, "Y"), state_box(&placed, "P"));
        assert!(a.right() <= b.x || b.right() <= a.x, "{a:?} {b:?}");
        assert_eq!(out.groups[0].dividers.len(), 1, "{:?}", out.groups[0]);
    }

    /// Review of B15, item I4: a transition that the layout cannot draw
    /// gives a layout problem. A state of a composite with regions, but in
    /// no region, has no place in the layout (only the API can make one).
    #[test]
    fn a_transition_without_a_place_is_a_problem() {
        use crate::core::EdgeData;
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "A")).unwrap();
        {
            let mut child = db.composite_mut("A").unwrap();
            child.add_region().ensure_state("X").unwrap();
            child.add_region().ensure_state("Y").unwrap();
            child.ensure_state("Loose").unwrap();
        }
        db.add_transition(EdgeData::new("Loose", "B")).unwrap();
        let placed = layout(&db, 1);
        assert!(
            ["Loose", "Loose to B"]
                .iter()
                .all(|name| placed.problems.iter().any(|p| p.0 == *name)),
            "{:?}",
            placed.problems
        );
    }

    /// Review of B15, item I2 and its review (demo/state.html#7): a route
    /// crosses the title row and the divider row of a composite only
    /// straight down or up, and Inactive --> Idle enters Idle from above.
    #[test]
    fn a_route_crosses_the_title_rows_of_a_composite_only_straight() {
        let placed = layout(
            &parsed(
                "stateDiagram-v2\n  state Active {\n    Idle\n  }\n  Inactive --> Idle: ACT\n  Active --> Active: LOG\n",
            ),
            1,
        );
        let out = placed.layout.as_ref().unwrap();
        for b in &out.groups {
            let r = b.rect;
            let band = |&(x, y): &(usize, usize)| {
                x > r.x && x + 1 < r.right() && (r.y + 1..=r.y + 2).contains(&y)
            };
            for route in out.edges.iter().flatten() {
                let cells = &route.cells.to_vec();
                for k in 0..cells.len() {
                    if band(&cells[k]) {
                        let straight = k > 0
                            && k + 1 < cells.len()
                            && cells[k - 1].0 == cells[k].0
                            && cells[k + 1].0 == cells[k].0;
                        assert!(straight, "{r:?} {cells:?}");
                    }
                }
            }
        }
        let (inactive, idle) = (state_box(&placed, "Inactive"), state_box(&placed, "Idle"));
        assert!(
            out.edges.iter().flatten().any(|route| {
                let (first, last) = (route.cells.first().unwrap(), route.cells.last().unwrap());
                first.1 == inactive.bottom() && last.1 + 1 == idle.y
            }),
            "{:?}",
            out.edges
        );
    }

    #[test]
    fn each_line_of_a_choice_meets_its_glyph_at_its_own_cell() {
        let side = "stateDiagram-v2\n  state c <<choice>>\n  A --> c\n  c --> B\n  c --> C\n  D --> c\n  B --> c\n  C --> c\n";
        let lr = "stateDiagram-v2\n  direction LR\n  state c <<choice>>\n  A --> c\n  c --> B : yes\n  c --> C : no\n  B --> c\n  D --> c\n";
        for input in [side, lr] {
            for width in [1, 2] {
                let placed = layout(&parsed(input), width);
                let out = placed.layout.as_ref().unwrap();
                let v = placed
                    .shapes
                    .iter()
                    .position(|s| *s == Shape::Choice)
                    .unwrap();
                let r = out.nodes[v];
                assert_eq!((r.w, r.h), (width, 1), "{input}");
                let next_to = |(x, y): (usize, usize)| {
                    (r.x..r.right()).any(|gx| x.abs_diff(gx) + y.abs_diff(r.y) == 1)
                };
                // The lines at the choice: each has one end next to its
                // node (the other states are farther)
                let near = |(x, y): (usize, usize)| {
                    x + 1 >= r.x && x <= r.right() && y + 1 >= r.y && y <= r.bottom()
                };
                let (mut ins, mut outs) = (Vec::new(), Vec::new());
                for route in out.edges.iter().flatten() {
                    let (first, last) = (route.cells.first().unwrap(), route.cells.last().unwrap());
                    if near(last) {
                        ins.push(last);
                    }
                    if near(first) {
                        outs.push(first);
                    }
                }
                assert_eq!(
                    ins.len() + outs.len(),
                    5 + usize::from(input == side),
                    "{input}"
                );
                assert!(
                    ins.iter().chain(&outs).all(|&c| next_to(c)),
                    "{ins:?} {outs:?} {r:?}"
                );
                assert!(!ins.iter().any(|c| outs.contains(c)), "{ins:?} {outs:?}");
            }
        }
    }
}
