//! Requirement diagram layout
//!
//! Builds a graph of the requirement and element boxes and the
//! relationships for the graph core. The core places the boxes, routes the
//! lines and places the relationship labels.

use tracing::debug;

use super::database::{Direction, Node, RequirementDatabase};
use crate::core::graph::{
    self, End, Graph, Item, MarkKind, Marks, NodeId, Route, Sides, Size, Spacing, StyleClass,
};
use crate::core::{text_cells, wrap_label, Direction as Flow, Rect};

/// Maximum content width for wrapped `text:` fields
const MAX_FIELD_WIDTH: usize = 40;

/// The gaps between boxes. A label that needs more room makes its gap grow.
const SPACING: Spacing = Spacing {
    node_gap: 4,
    rank_gap: 4,
    padding: 1,
};

/// A positioned requirement/element box
#[derive(Debug, Clone)]
pub(crate) struct PositionedNode {
    pub name: String,
    /// Header tag, e.g. `<<functionalRequirement>>` or `<<element>>`
    pub type_tag: String,
    /// Formatted field lines, e.g. `id: 1.2`
    pub fields: Vec<String>,
    pub rect: Rect,
}

/// Layout result for a requirement diagram
#[derive(Debug)]
pub(crate) struct RequirementLayoutResult {
    pub nodes: Vec<PositionedNode>,
    /// The route of each relationship (`None` if it has none)
    pub routes: Vec<Option<Route>>,
    /// The labels to draw, with the cells of their first characters
    pub texts: Vec<(String, usize, usize)>,
    /// The labels that stand in a list below the drawing: `[n] text`
    pub footnotes: Vec<String>,
    /// Each layout failure: the relationship and the reason
    pub problems: Vec<(String, String)>,
    pub width: usize,
    pub height: usize,
}

/// Layout algorithm for requirement diagrams
pub(crate) struct RequirementLayoutAlgorithm {
    box_padding: usize,
}

impl RequirementLayoutAlgorithm {
    pub fn new() -> Self {
        Self { box_padding: 1 }
    }

    /// Formatted content lines for a node: (type_tag, fields)
    fn node_content(node: &Node) -> (String, Vec<String>) {
        match node {
            Node::Requirement(r) => {
                let tag = format!("<<{}>>", r.kind.label());
                let mut fields = Vec::new();
                if let Some(ref id) = r.req_id {
                    fields.push(format!("id: {id}"));
                }
                if let Some(ref text) = r.text {
                    fields.extend(wrap_label(&format!("text: {text}"), MAX_FIELD_WIDTH));
                }
                if let Some(risk) = r.risk {
                    fields.push(format!("risk: {}", risk.label()));
                }
                if let Some(method) = r.verify_method {
                    fields.push(format!("verifyMethod: {}", method.label()));
                }
                (tag, fields)
            }
            Node::Element(e) => {
                let tag = "<<element>>".to_string();
                let mut fields = Vec::new();
                if let Some(ref t) = e.element_type {
                    fields.extend(wrap_label(&format!("type: {t}"), MAX_FIELD_WIDTH));
                }
                if let Some(ref d) = e.doc_ref {
                    fields.extend(wrap_label(&format!("docRef: {d}"), MAX_FIELD_WIDTH));
                }
                (tag, fields)
            }
        }
    }

    /// Box dimensions for the given content
    fn dimensions(&self, name: &str, tag: &str, fields: &[String]) -> (usize, usize) {
        let mut max_width = text_cells(name).max(text_cells(tag));
        for field in fields {
            max_width = max_width.max(text_cells(field.as_str()));
        }
        let width = max_width + self.box_padding * 2 + 2; // + borders

        // top border + tag + name + [separator + fields] + bottom border
        let mut height = 4;
        if !fields.is_empty() {
            height += 1 + fields.len();
        }
        (width, height)
    }

    /// Lay out the diagram on the graph core
    pub fn layout(&self, database: &RequirementDatabase) -> RequirementLayoutResult {
        let nodes = database.nodes();
        let contents: Vec<(String, Vec<String>, Size)> = nodes
            .iter()
            .map(|node| {
                let (tag, fields) = Self::node_content(node);
                let (w, h) = self.dimensions(node.name(), &tag, &fields);
                (tag, fields, Size::new(w, h))
            })
            .collect();
        let index = |name: &str| nodes.iter().position(|n| n.name() == name);
        // A relationship with an unknown end is not drawn.
        let rels: Vec<(usize, usize, &str)> = database
            .relationships()
            .iter()
            .filter_map(|r| Some((index(&r.source)?, index(&r.target)?, r.kind.label())))
            .collect();
        let graph = Graph {
            direction: match database.direction() {
                Direction::TopBottom => Flow::TopDown,
                Direction::BottomTop => Flow::BottomUp,
                Direction::LeftRight => Flow::LeftRight,
                Direction::RightLeft => Flow::RightLeft,
            },
            nodes: contents
                .iter()
                .map(|(_, _, size)| graph::Node {
                    size: *size,
                    group: None,
                    ports: Sides::off_corners(*size),
                    beside: None,
                })
                .collect(),
            groups: Vec::new(),
            edges: rels
                .iter()
                .map(|&(from, to, label)| graph::Edge {
                    from: End::Node(NodeId(from)),
                    to: End::Node(NodeId(to)),
                    labels: graph::EdgeLabels {
                        // One space at each side of the label
                        middle: Some(Size::new(text_cells(label) + 2, 1)),
                        ..graph::EdgeLabels::default()
                    },
                    style: StyleClass(0),
                    marks: Marks {
                        start: None,
                        end: Some(MarkKind(0)),
                    },
                    visible: true,
                    alone: false,
                })
                .collect(),
            spacing: SPACING,
        };
        let out = graph::layout(&graph);
        graph::debug_assert_sound(&graph, &out);
        debug!(
            width = out.size.w,
            height = out.size.h,
            violations = out.violations.len(),
            "requirement layout done"
        );

        let rel_text =
            |e: usize| format!("{} to {}", nodes[rels[e].0].name(), nodes[rels[e].1].name());
        let labels: Vec<graph::EdgeLabels<String>> = rels
            .iter()
            .map(|r| graph::EdgeLabels {
                middle: Some(r.2.to_string()),
                ..graph::EdgeLabels::default()
            })
            .collect();
        let placed = graph::label_texts(&out, &labels, 1);
        let mut problems: Vec<(String, String)> = placed
            .problems
            .iter()
            .map(|p| {
                let text = &p.text;
                let reason = match p.note {
                    Some(n) => {
                        format!("the label '{text}' has no room, so it is footnote [{n}] below the drawing")
                    }
                    None => format!("the label '{text}' has no room, so it covers other lines"),
                };
                (rel_text(p.edge.0), reason)
            })
            .collect();
        problems.extend(
            out.violations
                .iter()
                .filter(|v| v.rule != graph::Rule::Label)
                .map(|v| {
                    let part = match v.item {
                        Item::Edge(e) => rel_text(e.0),
                        Item::Node(n) => nodes[n.0].name().to_string(),
                        Item::Group(g) => format!("group {}", g.0),
                    };
                    let reason = match v.rule {
                        graph::Rule::Path => {
                            "the relationship has no free route, so its line can cross other lines"
                                .to_string()
                        }
                        rule => format!("the layout breaks the rule {rule:?}"),
                    };
                    (part, reason)
                }),
        );
        let positioned = nodes
            .iter()
            .zip(contents)
            .zip(&out.nodes)
            .map(|((node, (type_tag, fields, _)), &rect)| PositionedNode {
                name: node.name().to_string(),
                type_tag,
                fields,
                rect,
            })
            .collect();
        RequirementLayoutResult {
            nodes: positioned,
            routes: out.edges,
            texts: placed.texts.into_iter().flatten().collect(),
            footnotes: placed.footnotes,
            problems,
            width: out.size.w,
            height: out.size.h,
        }
    }
}

impl Default for RequirementLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{
        Element, Relationship, RelationshipKind, Requirement, RequirementDatabase, RequirementKind,
        RiskLevel, VerifyMethod,
    };
    use super::*;

    fn sample_requirement(name: &str) -> Requirement {
        let mut r = Requirement::new(name, RequirementKind::Requirement);
        r.req_id = Some("1".to_string());
        r.text = Some("the test text.".to_string());
        r.risk = Some(RiskLevel::High);
        r.verify_method = Some(VerifyMethod::Test);
        r
    }

    #[test]
    fn test_empty_layout() {
        let db = RequirementDatabase::new();
        let result = RequirementLayoutAlgorithm::new().layout(&db);
        assert!(result.nodes.is_empty());
    }

    #[test]
    fn test_single_requirement_box() {
        let mut db = RequirementDatabase::new();
        db.add_requirement(sample_requirement("test_req"));
        let result = RequirementLayoutAlgorithm::new().layout(&db);

        assert_eq!(result.nodes.len(), 1);
        let node = &result.nodes[0];
        assert_eq!(node.type_tag, "<<requirement>>");
        assert_eq!(node.fields.len(), 4);
        assert_eq!(node.fields[0], "id: 1");
        assert_eq!(node.fields[1], "text: the test text.");
        assert_eq!(node.fields[2], "risk: high");
        assert_eq!(node.fields[3], "verifyMethod: test");
        // top + tag + name + sep + 4 fields + bottom
        assert_eq!(node.rect.h, 9);
    }

    #[test]
    fn test_element_fields() {
        let mut db = RequirementDatabase::new();
        let mut e = Element::new("test_entity2");
        e.element_type = Some("word doc".to_string());
        e.doc_ref = Some("reqs/test_entity".to_string());
        db.add_element(e);
        let result = RequirementLayoutAlgorithm::new().layout(&db);

        let node = &result.nodes[0];
        assert_eq!(node.type_tag, "<<element>>");
        assert_eq!(
            node.fields,
            vec!["type: word doc", "docRef: reqs/test_entity"]
        );
    }

    fn relationship(source: &str, target: &str) -> Relationship {
        Relationship {
            source: source.to_string(),
            target: target.to_string(),
            kind: RelationshipKind::Contains,
        }
    }

    /// Two requirements `a` and `b`, and a relationship from `a` to `b`
    fn pair(direction: Direction) -> RequirementLayoutResult {
        let mut db = RequirementDatabase::new();
        db.set_direction(direction);
        db.add_requirement(Requirement::new("a", RequirementKind::Requirement));
        db.add_requirement(Requirement::new("b", RequirementKind::Requirement));
        db.add_relationship(relationship("a", "b"));
        RequirementLayoutAlgorithm::new().layout(&db)
    }

    #[test]
    fn test_directions_place_the_target_after_the_source() {
        let tb = pair(Direction::TopBottom);
        assert!(tb.nodes[1].rect.y > tb.nodes[0].rect.y);
        let bt = pair(Direction::BottomTop);
        assert!(bt.nodes[1].rect.y < bt.nodes[0].rect.y);
        let lr = pair(Direction::LeftRight);
        assert!(lr.nodes[1].rect.x > lr.nodes[0].rect.x);
        let rl = pair(Direction::RightLeft);
        assert!(rl.nodes[1].rect.x < rl.nodes[0].rect.x);
    }

    #[test]
    fn test_relationship_has_a_route_and_a_label() {
        let result = pair(Direction::TopBottom);
        assert!(result.routes[0].is_some());
        assert_eq!(result.texts.len(), 1);
        assert_eq!(result.texts[0].0, "contains");
        assert!(result.problems.is_empty());
    }

    #[test]
    fn test_unknown_endpoint_skipped() {
        let mut db = RequirementDatabase::new();
        db.add_requirement(Requirement::new("a", RequirementKind::Requirement));
        db.add_relationship(Relationship {
            source: "a".to_string(),
            target: "ghost".to_string(),
            kind: RelationshipKind::Traces,
        });
        let result = RequirementLayoutAlgorithm::new().layout(&db);
        assert!(result.routes.is_empty());
    }

    #[test]
    fn test_self_relationship_has_a_route() {
        let mut db = RequirementDatabase::new();
        db.add_requirement(Requirement::new("a", RequirementKind::Requirement));
        db.add_relationship(relationship("a", "a"));
        let result = RequirementLayoutAlgorithm::new().layout(&db);
        assert!(result.routes[0].is_some());
    }

    #[test]
    fn test_long_text_wraps() {
        let mut db = RequirementDatabase::new();
        let mut r = Requirement::new("long", RequirementKind::Requirement);
        r.text = Some(
            "this is a very long requirement text that should wrap across multiple lines"
                .to_string(),
        );
        db.add_requirement(r);
        let result = RequirementLayoutAlgorithm::new().layout(&db);
        assert!(result.nodes[0].fields.len() > 1);
        assert!(result.nodes[0].rect.w <= MAX_FIELD_WIDTH + 4);
    }
}
