//! Requirement diagram layout
//!
//! Arranges requirement/element boxes in a grid (reusing the class-diagram
//! layout approach) and routes labeled relationship edges between them.

use anyhow::Result;
use std::collections::HashSet;
use unicode_width::UnicodeWidthStr;

use super::database::{Direction, Node, RequirementDatabase};
use crate::core::wrap_label;

/// Maximum content width for wrapped `text:` fields
const MAX_FIELD_WIDTH: usize = 40;

/// A positioned requirement/element box
#[derive(Debug, Clone)]
pub struct PositionedNode {
    pub name: String,
    /// Header tag, e.g. `<<functionalRequirement>>` or `<<element>>`
    pub type_tag: String,
    /// Formatted field lines, e.g. `id: 1.2`
    pub fields: Vec<String>,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl PositionedNode {
    /// X coordinate of the horizontal center
    pub fn center_x(&self) -> usize {
        self.x + self.width / 2
    }

    /// Y coordinate of the vertical center
    pub fn center_y(&self) -> usize {
        self.y + self.height / 2
    }
}

/// Direction an arrow head points
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowDirection {
    Up,
    Down,
    Left,
    Right,
}

/// An axis-aligned line segment (inclusive endpoints)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub x1: usize,
    pub y1: usize,
    pub x2: usize,
    pub y2: usize,
}

/// A corner where two edge segments meet
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerKind {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// A positioned, labeled relationship edge
#[derive(Debug, Clone)]
pub struct PositionedRelationship {
    pub label: String,
    pub segments: Vec<Segment>,
    pub corners: Vec<(usize, usize, CornerKind)>,
    pub arrow: (usize, usize),
    pub arrow_direction: ArrowDirection,
    /// Center position where the label text should be drawn
    pub label_center: (usize, usize),
    /// Whether the label sits on a horizontal line run (gets padding spaces)
    pub label_on_line: bool,
}

/// Layout result for a requirement diagram
#[derive(Debug)]
pub struct RequirementLayoutResult {
    pub nodes: Vec<PositionedNode>,
    pub relationships: Vec<PositionedRelationship>,
    pub width: usize,
    pub height: usize,
}

/// Grid layout algorithm for requirement diagrams
pub struct RequirementLayoutAlgorithm {
    box_padding: usize,
    max_per_row: usize,
}

impl RequirementLayoutAlgorithm {
    pub fn new() -> Self {
        Self {
            box_padding: 1,
            max_per_row: 3,
        }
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
        let mut max_width = UnicodeWidthStr::width(name).max(UnicodeWidthStr::width(tag));
        for field in fields {
            max_width = max_width.max(UnicodeWidthStr::width(field.as_str()));
        }
        let width = max_width + self.box_padding * 2 + 2; // + borders

        // top border + tag + name + [separator + fields] + bottom border
        let mut height = 4;
        if !fields.is_empty() {
            height += 1 + fields.len();
        }
        (width, height)
    }

    /// Layout the diagram
    pub fn layout(&self, database: &RequirementDatabase) -> Result<RequirementLayoutResult> {
        let mut nodes: Vec<&Node> = database.nodes().iter().collect();
        if nodes.is_empty() {
            return Ok(RequirementLayoutResult {
                nodes: Vec::new(),
                relationships: Vec::new(),
                width: 0,
                height: 0,
            });
        }

        let direction = database.direction();
        // BT/RL approximate their direction by reversing declaration order
        if matches!(direction, Direction::BottomTop | Direction::RightLeft) {
            nodes.reverse();
        }
        let per_row = match direction {
            Direction::LeftRight | Direction::RightLeft => usize::MAX,
            Direction::TopBottom | Direction::BottomTop => self.max_per_row,
        };

        let has_relationships = !database.relationships().is_empty();
        // Wide enough for the longest relation label (" satisfies ") on
        // horizontal edges, tall enough for routed vertical edges.
        let h_spacing = if has_relationships { 13 } else { 2 };
        let v_spacing = if has_relationships { 5 } else { 2 };

        let mut positioned = Vec::new();
        let mut x = 0;
        let mut y = 0;
        let mut row_height = 0;
        let mut max_width = 0usize;
        let mut in_row = 0;

        for node in nodes {
            let (tag, fields) = Self::node_content(node);
            let (width, height) = self.dimensions(node.name(), &tag, &fields);

            if in_row >= per_row {
                y += row_height + v_spacing;
                x = 0;
                row_height = 0;
                in_row = 0;
            }

            positioned.push(PositionedNode {
                name: node.name().to_string(),
                type_tag: tag,
                fields,
                x,
                y,
                width,
                height,
            });

            x += width + h_spacing;
            max_width = max_width.max(x.saturating_sub(h_spacing));
            row_height = row_height.max(height);
            in_row += 1;
        }

        let total_height = y + row_height;

        // Route relationships; jog rows are allocated as lanes so edges
        // sharing a gap between rows do not overlap each other.
        let mut relationships = Vec::new();
        let mut used_jog_rows: HashSet<usize> = HashSet::new();
        for rel in database.relationships() {
            let source = positioned.iter().find(|n| n.name == rel.source);
            let target = positioned.iter().find(|n| n.name == rel.target);
            if let (Some(source), Some(target)) = (source, target) {
                if source.name == target.name {
                    continue; // self-loops are not routed
                }
                relationships.push(Self::route(
                    &positioned,
                    source,
                    target,
                    rel.kind.label(),
                    &mut used_jog_rows,
                ));
            }
        }

        Ok(RequirementLayoutResult {
            nodes: positioned,
            relationships,
            width: max_width,
            height: total_height,
        })
    }

    /// Pick a free horizontal jog row near `base`, stepping by `step`
    /// (+1 or -1) while staying within `limit` (inclusive). Falls back to
    /// `base` when every candidate lane is taken.
    fn alloc_jog_row(
        used: &mut HashSet<usize>,
        base: usize,
        step: isize,
        limit: Option<usize>,
    ) -> usize {
        let mut candidate = base as isize;
        for _ in 0..4 {
            if candidate >= 0 {
                let row = candidate as usize;
                let in_bounds = match (step, limit) {
                    (s, Some(l)) if s > 0 => row <= l,
                    (_, Some(l)) => row >= l,
                    (_, None) => true,
                };
                if in_bounds && !used.contains(&row) {
                    used.insert(row);
                    return row;
                }
            }
            candidate += step;
        }
        used.insert(base);
        base
    }

    /// Route a single edge from `source` to `target`
    fn route(
        all: &[PositionedNode],
        source: &PositionedNode,
        target: &PositionedNode,
        label: &str,
        used_jog_rows: &mut HashSet<usize>,
    ) -> PositionedRelationship {
        if source.y == target.y {
            // Direct horizontal run only if no other box sits in between
            let min_x = source.x.min(target.x);
            let max_x = (source.x + source.width).max(target.x + target.width);
            let blocked = all.iter().any(|n| {
                n.name != source.name
                    && n.name != target.name
                    && n.y == source.y
                    && n.x < max_x
                    && n.x + n.width > min_x
            });
            if blocked {
                let row_bottom = all
                    .iter()
                    .filter(|n| n.y == source.y)
                    .map(|n| n.y + n.height)
                    .max()
                    .unwrap_or(source.y + source.height);
                Self::route_horizontal_detour(source, target, label, row_bottom, used_jog_rows)
            } else {
                Self::route_horizontal(source, target, label)
            }
        } else {
            Self::route_vertical(source, target, label, used_jog_rows)
        }
    }

    /// Same-row edge: straight horizontal line between facing box edges
    fn route_horizontal(
        source: &PositionedNode,
        target: &PositionedNode,
        label: &str,
    ) -> PositionedRelationship {
        let (start_x, end_x, arrow, arrow_direction) = if source.x < target.x {
            let start = source.x + source.width;
            let end = target.x.saturating_sub(1);
            (start, end, (end, 0), ArrowDirection::Right)
        } else {
            let start = target.x + target.width;
            let end = source.x.saturating_sub(1);
            (start, end, (start, 0), ArrowDirection::Left)
        };
        // Attach at a height inside both boxes
        let y = source.y + source.height.min(target.height) / 2;
        let mid_x = (start_x + end_x) / 2;

        PositionedRelationship {
            label: label.to_string(),
            segments: vec![Segment {
                x1: start_x,
                y1: y,
                x2: end_x,
                y2: y,
            }],
            corners: Vec::new(),
            arrow: (arrow.0, y),
            arrow_direction,
            label_center: (mid_x, y),
            label_on_line: true,
        }
    }

    /// Same-row edge with a box in between: detour below the row
    fn route_horizontal_detour(
        source: &PositionedNode,
        target: &PositionedNode,
        label: &str,
        row_bottom: usize,
        used_jog_rows: &mut HashSet<usize>,
    ) -> PositionedRelationship {
        let sx = source.center_x();
        let tx = target.center_x();
        let sy = source.y + source.height;
        let ty = target.y + target.height;
        let detour_y = Self::alloc_jog_row(used_jog_rows, row_bottom + 1, 1, None);

        let segments = vec![
            Segment {
                x1: sx,
                y1: sy,
                x2: sx,
                y2: detour_y,
            },
            Segment {
                x1: sx.min(tx),
                y1: detour_y,
                x2: sx.max(tx),
                y2: detour_y,
            },
            Segment {
                x1: tx,
                y1: ty,
                x2: tx,
                y2: detour_y,
            },
        ];
        let (source_corner, target_corner) = if tx > sx {
            (CornerKind::BottomLeft, CornerKind::BottomRight)
        } else {
            (CornerKind::BottomRight, CornerKind::BottomLeft)
        };
        let corners = vec![(sx, detour_y, source_corner), (tx, detour_y, target_corner)];

        PositionedRelationship {
            label: label.to_string(),
            segments,
            corners,
            arrow: (tx, ty),
            arrow_direction: ArrowDirection::Up,
            label_center: (sx.min(tx) + sx.abs_diff(tx) / 2, detour_y),
            label_on_line: true,
        }
    }

    /// Different-row edge: vertical / L / Z shaped route
    fn route_vertical(
        source: &PositionedNode,
        target: &PositionedNode,
        label: &str,
        used_jog_rows: &mut HashSet<usize>,
    ) -> PositionedRelationship {
        let going_down = source.y < target.y;
        let (sx, sy, tx, ty) = if going_down {
            (
                source.center_x(),
                source.y + source.height,
                target.center_x(),
                target.y.saturating_sub(1),
            )
        } else {
            (
                source.center_x(),
                source.y.saturating_sub(1),
                target.center_x(),
                target.y + target.height,
            )
        };
        let arrow_direction = if going_down {
            ArrowDirection::Down
        } else {
            ArrowDirection::Up
        };
        // Place the horizontal jog in the clear gap adjacent to the target
        // row (so multi-row edges do not jog inside intermediate boxes),
        // picking a free lane so parallel edges do not overlap.
        let mid_y = if sx == tx {
            (sy + ty) / 2 // straight vertical, no jog needed
        } else if going_down {
            Self::alloc_jog_row(used_jog_rows, ty.saturating_sub(1).max(sy), -1, Some(sy))
        } else {
            Self::alloc_jog_row(used_jog_rows, (ty + 1).min(sy), 1, Some(sy))
        };

        let mut segments = Vec::new();
        let mut corners = Vec::new();
        if sx == tx {
            segments.push(Segment {
                x1: sx,
                y1: sy.min(ty),
                x2: sx,
                y2: sy.max(ty),
            });
        } else {
            // vertical from source, horizontal jog, vertical into target
            segments.push(Segment {
                x1: sx,
                y1: sy.min(mid_y),
                x2: sx,
                y2: sy.max(mid_y),
            });
            segments.push(Segment {
                x1: sx.min(tx),
                y1: mid_y,
                x2: sx.max(tx),
                y2: mid_y,
            });
            segments.push(Segment {
                x1: tx,
                y1: mid_y.min(ty),
                x2: tx,
                y2: mid_y.max(ty),
            });
            // Corner shapes depend on travel direction
            let (source_corner, target_corner) = if going_down {
                if tx > sx {
                    (CornerKind::BottomLeft, CornerKind::TopRight)
                } else {
                    (CornerKind::BottomRight, CornerKind::TopLeft)
                }
            } else if tx > sx {
                (CornerKind::TopLeft, CornerKind::BottomRight)
            } else {
                (CornerKind::TopRight, CornerKind::BottomLeft)
            };
            corners.push((sx, mid_y, source_corner));
            corners.push((tx, mid_y, target_corner));
        }

        // Label beside the vertical run (or on the horizontal jog)
        let label_len = UnicodeWidthStr::width(label);
        let (label_center, label_on_line) = if sx != tx && sx.abs_diff(tx) > label_len + 3 {
            ((sx.min(tx) + sx.abs_diff(tx) / 2, mid_y), true)
        } else {
            ((sx.max(tx) + 2 + label_len / 2, mid_y), false)
        };

        PositionedRelationship {
            label: label.to_string(),
            segments,
            corners,
            arrow: (tx, ty),
            arrow_direction,
            label_center,
            label_on_line,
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
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(result.nodes.is_empty());
        assert_eq!(result.width, 0);
    }

    #[test]
    fn test_single_requirement_box() {
        let mut db = RequirementDatabase::new();
        db.add_requirement(sample_requirement("test_req"));
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 1);
        let node = &result.nodes[0];
        assert_eq!(node.type_tag, "<<requirement>>");
        assert_eq!(node.fields.len(), 4);
        assert_eq!(node.fields[0], "id: 1");
        assert_eq!(node.fields[1], "text: the test text.");
        assert_eq!(node.fields[2], "risk: high");
        assert_eq!(node.fields[3], "verifyMethod: test");
        // top + tag + name + sep + 4 fields + bottom
        assert_eq!(node.height, 9);
    }

    #[test]
    fn test_element_fields() {
        let mut db = RequirementDatabase::new();
        let mut e = Element::new("test_entity2");
        e.element_type = Some("word doc".to_string());
        e.doc_ref = Some("reqs/test_entity".to_string());
        db.add_element(e);
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();

        let node = &result.nodes[0];
        assert_eq!(node.type_tag, "<<element>>");
        assert_eq!(
            node.fields,
            vec!["type: word doc", "docRef: reqs/test_entity"]
        );
    }

    #[test]
    fn test_grid_wraps_at_three() {
        let mut db = RequirementDatabase::new();
        for name in ["a", "b", "c", "d"] {
            db.add_requirement(Requirement::new(name, RequirementKind::Requirement));
        }
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();
        assert_eq!(result.nodes[0].y, result.nodes[2].y);
        assert!(result.nodes[3].y > result.nodes[0].y);
    }

    #[test]
    fn test_lr_direction_single_row() {
        let mut db = RequirementDatabase::new();
        db.set_direction(Direction::LeftRight);
        for name in ["a", "b", "c", "d", "e"] {
            db.add_requirement(Requirement::new(name, RequirementKind::Requirement));
        }
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(result.nodes.iter().all(|n| n.y == 0));
    }

    #[test]
    fn test_bt_direction_reverses_order() {
        let mut db = RequirementDatabase::new();
        db.set_direction(Direction::BottomTop);
        db.add_requirement(Requirement::new("first", RequirementKind::Requirement));
        db.add_requirement(Requirement::new("second", RequirementKind::Requirement));
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();
        assert_eq!(result.nodes[0].name, "second");
    }

    #[test]
    fn test_horizontal_relationship_route() {
        let mut db = RequirementDatabase::new();
        db.add_requirement(Requirement::new("a", RequirementKind::Requirement));
        db.add_requirement(Requirement::new("b", RequirementKind::Requirement));
        db.add_relationship(Relationship {
            source: "a".to_string(),
            target: "b".to_string(),
            kind: RelationshipKind::Contains,
        });
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();

        assert_eq!(result.relationships.len(), 1);
        let rel = &result.relationships[0];
        assert_eq!(rel.label, "contains");
        assert_eq!(rel.arrow_direction, ArrowDirection::Right);
        assert_eq!(rel.segments.len(), 1);
    }

    #[test]
    fn test_vertical_relationship_route() {
        let mut db = RequirementDatabase::new();
        for name in ["a", "b", "c", "d"] {
            db.add_requirement(Requirement::new(name, RequirementKind::Requirement));
        }
        db.add_relationship(Relationship {
            source: "a".to_string(),
            target: "d".to_string(),
            kind: RelationshipKind::Derives,
        });
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();

        let rel = &result.relationships[0];
        assert_eq!(rel.arrow_direction, ArrowDirection::Down);
        assert!(!rel.segments.is_empty());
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
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(result.relationships.is_empty());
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
        let result = RequirementLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(result.nodes[0].fields.len() > 1);
        assert!(result.nodes[0].width <= MAX_FIELD_WIDTH + 4);
    }
}
