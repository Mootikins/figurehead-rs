//! ER diagram layout
//!
//! Builds a graph of the entity boxes and the relationships for the graph
//! core. The core places the boxes, routes the lines, and places the
//! cardinalities (the start and end labels) and the relationship labels.

use tracing::{debug, span, Level};

use super::database::{Attribute, ErDatabase, ErDirection};
use crate::core::graph::{
    self, End, Graph, Item, Marks, Node, NodeId, Route, Side, Sides, Size, Spacing, Span,
    StyleClass, Violation,
};
use crate::core::{pad_text, text_cells, Direction, Rect};

/// A positioned entity box
#[derive(Debug, Clone)]
pub(crate) struct PlacedEntity {
    pub display: String,
    pub attr_rows: Vec<String>,
    pub rect: Rect,
}

/// A routed relationship
#[derive(Debug, Clone)]
pub(crate) struct PlacedEdge {
    /// `None` if the relationship has no route
    pub route: Option<Route>,
    /// `--` (solid line) or `..` (dotted line)
    pub identifying: bool,
    /// The cardinalities and the label, with the cells of their first
    /// characters
    pub texts: Vec<(String, usize, usize)>,
}

/// The complete layout of an ER diagram
#[derive(Debug, Clone)]
pub(crate) struct ErLayoutResult {
    pub entities: Vec<PlacedEntity>,
    pub edges: Vec<PlacedEdge>,
    pub width: usize,
    pub height: usize,
    /// Each layout failure: the part (an entity or a relationship) and the
    /// reason
    pub problems: Vec<(String, String)>,
    /// The labels that stand in a list below the drawing: `[n] text`
    pub footnotes: Vec<String>,
}

/// The gaps between boxes. A label that needs more room makes its gap grow.
const SPACING: Spacing = Spacing {
    node_gap: 4,
    rank_gap: 4,
    padding: 1,
};

/// Format attribute rows with aligned type/name/keys/comment columns
fn format_attr_rows(attrs: &[Attribute]) -> Vec<String> {
    if attrs.is_empty() {
        return Vec::new();
    }
    let type_w = attrs
        .iter()
        .map(|a| text_cells(a.attr_type.as_str()))
        .max()
        .unwrap_or(0);
    let name_w = attrs
        .iter()
        .map(|a| text_cells(a.name.as_str()))
        .max()
        .unwrap_or(0);
    let keys_strs: Vec<String> = attrs.iter().map(|a| a.keys.join(",")).collect();
    let keys_w = keys_strs
        .iter()
        .map(|k| text_cells(k.as_str()))
        .max()
        .unwrap_or(0);

    attrs
        .iter()
        .zip(&keys_strs)
        .map(|(a, keys)| {
            let mut row = format!(
                "{} {}",
                pad_text(&a.attr_type, type_w),
                pad_text(&a.name, name_w)
            );
            if keys_w > 0 {
                row.push(' ');
                row.push_str(&pad_text(keys, keys_w));
            }
            if let Some(comment) = &a.comment {
                row.push_str(&format!(" \"{}\"", comment));
            }
            row.trim_end().to_string()
        })
        .collect()
}

/// Box contents and size for each entity
fn boxes(db: &ErDatabase) -> Vec<(String, Vec<String>, Size)> {
    db.entities()
        .iter()
        .map(|e| {
            let display = e.display_name().to_string();
            let rows = format_attr_rows(&e.attributes);
            let content_w = rows
                .iter()
                .map(|r| text_cells(r.as_str()))
                .max()
                .unwrap_or(0)
                .max(text_cells(display.as_str()));
            // The borders and one space of padding at each side
            let width = content_w + 4;
            let height = 3 + if rows.is_empty() { 0 } else { rows.len() + 1 };
            (display, rows, Size::new(width, height))
        })
        .collect()
}

/// The size of a label of one line, with one space at each side. The spaces
/// keep two labels in one row apart.
fn text_size(text: &str) -> Size {
    Size::new(text_cells(text) + 2, 1)
}

/// The ports of a box: the sides that face the next and the previous rank.
/// A line from a side across the ranks makes a long run beside the box.
///
/// A port stays one cell away from a corner if the side has room (6 cells
/// or more), so that the junction does not touch the corner (`++` in
/// ASCII).
fn ports(size: Size, direction: ErDirection) -> Sides<Span> {
    let mut ports = Sides::inside_corners(size);
    let inner = |len: usize| Span {
        start: 2,
        end: len - 2,
    };
    if size.w >= 6 {
        (ports.top, ports.bottom) = (inner(size.w), inner(size.w));
    }
    if size.h >= 6 {
        (ports.left, ports.right) = (inner(size.h), inner(size.h));
    }
    let none = Span { start: 0, end: 0 };
    match direction {
        ErDirection::TB | ErDirection::BT => (ports.left, ports.right) = (none, none),
        ErDirection::LR | ErDirection::RL => (ports.top, ports.bottom) = (none, none),
    }
    ports
}

/// Lay out an ER diagram on the graph core
pub(crate) fn layout(db: &ErDatabase) -> ErLayoutResult {
    let layout_span = span!(
        Level::INFO,
        "er_layout",
        entities = db.entities().len(),
        relationships = db.relationships().len()
    );
    let _enter = layout_span.enter();

    let boxes = boxes(db);
    // Each relationship gets an edge: the database adds each entity that a
    // relationship names.
    let rels: Vec<_> = db
        .relationships()
        .iter()
        .filter_map(|r| Some((r, db.entity_index(&r.from)?, db.entity_index(&r.to)?)))
        .collect();
    let texts: Vec<[Option<String>; 3]> = rels
        .iter()
        .map(|(r, _, _)| {
            let label = r.label.clone().filter(|l| !l.is_empty());
            [
                Some(r.from_card.marker().to_string()),
                label,
                Some(r.to_card.marker().to_string()),
            ]
        })
        .collect();
    let graph = Graph {
        direction: match db.direction() {
            ErDirection::TB => Direction::TopDown,
            ErDirection::BT => Direction::BottomUp,
            ErDirection::LR => Direction::LeftRight,
            ErDirection::RL => Direction::RightLeft,
        },
        nodes: boxes
            .iter()
            .map(|(_, _, size)| Node {
                size: *size,
                group: None,
                ports: ports(*size, db.direction()),
                beside: None,
            })
            .collect(),
        groups: Vec::new(),
        edges: rels
            .iter()
            .zip(&texts)
            .map(|(&(r, from, to), [start, middle, end])| graph::Edge {
                from: End::Node(NodeId(from)),
                to: End::Node(NodeId(to)),
                labels: graph::EdgeLabels {
                    start: start.as_deref().map(text_size),
                    middle: middle.as_deref().map(text_size),
                    end: end.as_deref().map(text_size),
                },
                style: StyleClass(u8::from(!r.identifying)),
                marks: Marks::default(),
                visible: true,
                // Each line carries its own cardinalities.
                alone: true,
            })
            .collect(),
        spacing: SPACING,
    };
    let mut graph = graph;
    let mut out = graph::layout(&graph);
    // A box gets wider (or higher) when the lines at one side and their
    // cardinalities need more room than its text gives. Then the layout
    // runs again.
    if widen(&mut graph, &out, db.direction()) {
        out = graph::layout(&graph);
    }
    debug_assert!(
        reports_each_broken_rule(&graph, &out),
        "a broken layout rule without a violation"
    );
    debug_assert_eq!(graph::hidden_labels(&graph, &out), 0, "a hidden label");
    debug!(
        width = out.size.w,
        height = out.size.h,
        violations = out.violations.len(),
        "er layout done"
    );

    let rel_text = |e: usize| format!("{} to {}", rels[e].0.from, rels[e].0.to);
    let index = |p: graph::Place| match p {
        graph::Place::Start => 0,
        graph::Place::Middle => 1,
        graph::Place::End => 2,
    };
    // A label without room: a fallback beside its line, or a footnote.
    let mut problems: Vec<(String, String)> = Vec::new();
    let mut footnotes = Vec::new();
    let mut notes: Vec<(usize, usize, usize)> = Vec::new();
    for f in &out.fallbacks {
        let k = index(f.place);
        let text = texts[f.edge.0][k].clone().unwrap_or_default();
        let reason = match f.note {
            Some(n) => {
                footnotes.push(format!("[{n}] {text}"));
                notes.push((f.edge.0, k, n));
                format!("the label '{text}' has no room, so it is footnote [{n}] below the drawing")
            }
            None => format!("the label '{text}' has no room, so it covers other lines"),
        };
        problems.push((rel_text(f.edge.0), reason));
    }
    problems.extend(
        out.violations
            .iter()
            .filter(|v| v.rule != graph::Rule::Label)
            .map(|v| problem(v, &rel_text, |n| db.entities()[n].name.clone())),
    );
    let entities = boxes
        .into_iter()
        .zip(&out.nodes)
        .map(|((display, attr_rows, _), &rect)| PlacedEntity {
            display,
            attr_rows,
            rect,
        })
        .collect();
    let edges = out
        .edges
        .into_iter()
        .zip(&rels)
        .zip(texts)
        .enumerate()
        .map(|(e, ((route, &(r, _, _)), texts))| {
            let placed = route.as_ref().map_or([None, None, None], |route| {
                route.labels.places().map(|p| p.copied())
            });
            let texts = texts
                .into_iter()
                .zip(placed)
                .enumerate()
                .filter_map(|(k, (text, rect))| {
                    let rect = rect?;
                    // A footnote marker fills its rectangle: no padding.
                    match notes.iter().find(|n| (n.0, n.1) == (e, k)) {
                        Some(n) => Some((format!("[{}]", n.2), rect.x, rect.y)),
                        None => Some((text?, rect.x + 1, rect.y)),
                    }
                })
                .collect();
            PlacedEdge {
                route,
                identifying: r.identifying,
                texts,
            }
        })
        .collect();
    ErLayoutResult {
        entities,
        edges,
        width: out.size.w,
        height: out.size.h,
        problems,
        footnotes,
    }
}

/// Make each box large enough across the sides where its lines meet it:
/// for each line, the line, the wider of its two end labels and one free
/// cell before and after the label, plus the two cells beside the corners.
/// The result is true if a box grew.
fn widen(graph: &mut Graph, out: &graph::Layout, direction: ErDirection) -> bool {
    let down = matches!(direction, ErDirection::TB | ErDirection::BT);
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
    for (node, need) in graph.nodes.iter_mut().zip(need) {
        let mut size = node.size;
        size.w = size
            .w
            .max(need[Side::Top as usize].max(need[Side::Bottom as usize]) + 3);
        size.h = size
            .h
            .max(need[Side::Left as usize].max(need[Side::Right as usize]) + 3);
        if size != node.size {
            node.size = size;
            node.ports = ports(size, direction);
            grew = true;
        }
    }
    grew
}

/// The part and the reason of one layout failure
fn problem(
    v: &Violation,
    rel_text: &impl Fn(usize) -> String,
    entity: impl Fn(usize) -> String,
) -> (String, String) {
    let part = match v.item {
        Item::Edge(e) => rel_text(e.0),
        Item::Node(n) => entity(n.0),
        Item::Group(g) => format!("group {}", g.0),
    };
    let reason = match v.rule {
        graph::Rule::Label => {
            "a label of the relationship has no room, so it can cover other parts".to_string()
        }
        graph::Rule::Path => {
            "the relationship has no free route, so its line can cross other parts".to_string()
        }
        rule => format!("the layout breaks the rule {rule:?}"),
    };
    (part, reason)
}

/// True if the layout reports each rule that it breaks
fn reports_each_broken_rule(graph: &Graph, out: &graph::Layout) -> bool {
    let failed: Vec<Item> = out.violations.iter().map(|v| v.item).collect();
    graph::check(graph, out)
        .iter()
        .all(|v| failed.contains(&v.item) || v.other.is_some_and(|o| failed.contains(&o)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::er::database::{Cardinality, Relationship};

    fn rel(from: &str, to: &str) -> Relationship {
        Relationship {
            from: from.into(),
            to: to.into(),
            from_card: Cardinality::ExactlyOne,
            to_card: Cardinality::ZeroOrMore,
            identifying: true,
            label: Some("has".into()),
        }
    }

    /// The box of entity `A` (0) or `B` (1)
    fn entity(result: &ErLayoutResult, name: &str) -> Rect {
        result.entities[usize::from(name == "B")].rect
    }

    fn chain(direction: ErDirection) -> ErLayoutResult {
        let mut db = ErDatabase::new();
        db.set_direction(direction);
        db.add_relationship(rel("A", "B"));
        layout(&db)
    }

    #[test]
    fn test_empty_layout() {
        let result = layout(&ErDatabase::new());
        assert!(result.entities.is_empty());
        assert!(result.edges.is_empty());
    }

    #[test]
    fn test_directions_place_the_entities() {
        let (tb, bt) = (chain(ErDirection::TB), chain(ErDirection::BT));
        assert!(entity(&tb, "B").y > entity(&tb, "A").y);
        assert!(entity(&bt, "B").y < entity(&bt, "A").y);
        let (lr, rl) = (chain(ErDirection::LR), chain(ErDirection::RL));
        assert!(entity(&lr, "B").x > entity(&lr, "A").x);
        assert!(entity(&rl, "B").x < entity(&rl, "A").x);
    }

    #[test]
    fn test_box_width_accommodates_attributes() {
        let mut db = ErDatabase::new();
        db.add_attributes(
            "CAR",
            vec![Attribute {
                attr_type: "string".into(),
                name: "registrationNumber".into(),
                keys: vec!["PK".into()],
                comment: None,
            }],
        );
        let result = layout(&db);
        let car = &result.entities[0];
        assert!(car.rect.w >= "string registrationNumber PK".len() + 4);
        assert_eq!(car.rect.h, 3 + 2); // borders+header + separator + 1 row
    }

    #[test]
    fn test_attr_row_formatting_aligns_columns() {
        let attrs = vec![
            Attribute {
                attr_type: "string".into(),
                name: "x".into(),
                keys: vec![],
                comment: None,
            },
            Attribute {
                attr_type: "int".into(),
                name: "yy".into(),
                keys: vec!["PK".into(), "FK".into()],
                comment: Some("note".into()),
            },
        ];
        let rows = format_attr_rows(&attrs);
        assert_eq!(rows[0], "string x");
        assert_eq!(rows[1], "int    yy PK,FK \"note\"");
    }

    #[test]
    fn test_edge_has_cardinalities_and_label() {
        let result = chain(ErDirection::TB);
        let texts: Vec<&str> = result.edges[0].texts.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(texts, ["1", "has", "0..N"]);
        assert!(result.problems.is_empty());
    }

    #[test]
    fn test_self_relationship_has_a_route() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "A"));
        let result = layout(&db);
        assert!(result.edges[0].route.is_some());
    }
}
