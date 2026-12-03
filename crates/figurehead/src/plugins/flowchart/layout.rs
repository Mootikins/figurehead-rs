//! Flowchart layout on the graph core
//!
//! Builds a graph of the nodes, the subgraphs and the edges for the graph
//! core. The core ranks and places the nodes, routes the edges and places
//! the edge labels.

use anyhow::Result;
use tracing::{debug, span, Level};

use super::FlowchartDatabase;
use crate::core::graph::{
    self, End, Graph, Group, GroupFlow, GroupId, Item, MarkKind, Marks, NodeId, Route, Sides, Size,
    Spacing, StyleClass,
};
use crate::core::layered;
use crate::core::{text_cells, wrap_label, Database, EdgeType, LayoutAlgorithm, NodeShape};

/// Wrap a node label into display lines: explicit `\n` breaks (from `<br>`
/// tags) are honored first, then each segment is width-wrapped.
pub(crate) fn wrap_node_label(label: &str, max_width: usize) -> Vec<String> {
    label
        .split('\n')
        .flat_map(|segment| wrap_label(segment, max_width))
        .collect()
}

/// Position data for a laid out node
#[derive(Debug, Clone)]
pub struct PositionedNode {
    pub id: String,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// The cells of a routed edge, from the `from` node to the `to` node
#[derive(Debug, Clone)]
pub struct PositionedEdge {
    pub from_id: String,
    pub to_id: String,
    /// The first cell, each corner and the last cell of the route, in
    /// order. The route has each cell on the straight line between two
    /// waypoints.
    pub waypoints: Vec<(usize, usize)>,
}

/// Position data for a subgraph boundary
#[derive(Debug, Clone)]
pub struct PositionedSubgraph {
    pub id: String,
    pub title: String,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    /// Nesting depth (0 for a top-level subgraph)
    pub depth: usize,
    /// The cells of the title on the top border
    pub title_x: usize,
}

/// Complete layout result
#[derive(Debug, Clone, Default)]
pub struct FlowchartLayoutResult {
    pub nodes: Vec<PositionedNode>,
    pub edges: Vec<PositionedEdge>,
    pub subgraphs: Vec<PositionedSubgraph>,
    pub width: usize,
    pub height: usize,
    /// The route and the type of each edge (`None`: invisible or no route)
    pub(crate) routes: Vec<(Option<Route>, EdgeType)>,
    /// The edge labels to draw: each line with the cell of its first
    /// character. A footnote marker `[n]` stands in place of its label.
    pub(crate) texts: Vec<(String, usize, usize)>,
    /// The labels that stand in a list below the drawing: `[n] text`
    pub(crate) footnotes: Vec<String>,
    /// Each layout failure: the part and the reason
    pub(crate) problems: Vec<(String, String)>,
}

/// Layout configuration
#[derive(Debug, Clone)]
pub struct LayoutConfig {
    /// The gap between two nodes in one rank
    pub node_sep: usize,
    /// The gap between two ranks
    pub rank_sep: usize,
    pub min_node_width: usize,
    pub min_node_height: usize,
    /// The gap between a subgraph border and its members
    pub padding: usize,
    pub max_label_width: usize, // Max width before label wraps (0 = no wrap)
    pub diamond_style: crate::core::DiamondStyle,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            node_sep: 1,
            rank_sep: 4,
            min_node_width: 5,
            min_node_height: 3,
            padding: 1,
            max_label_width: 30,
            diamond_style: crate::core::DiamondStyle::Box,
        }
    }
}

/// Flowchart layout algorithm
pub struct FlowchartLayoutAlgorithm {
    config: LayoutConfig,
}

impl FlowchartLayoutAlgorithm {
    pub fn new() -> Self {
        Self {
            config: LayoutConfig::default(),
        }
    }

    pub fn with_config(config: LayoutConfig) -> Self {
        Self { config }
    }

    /// Get mutable access to the layout configuration
    pub fn config_mut(&mut self) -> &mut LayoutConfig {
        &mut self.config
    }

    /// Wrap a label into multiple lines if it exceeds max_label_width
    fn wrap_label(&self, label: &str) -> Vec<String> {
        wrap_node_label(label, self.config.max_label_width)
    }

    /// Calculate node dimensions based on shape and label
    fn calculate_node_size(&self, label: &str, shape: NodeShape) -> (usize, usize) {
        // A tall or inline diamond shows its lines joined on one row (see
        // the renderer); the other shapes show each line.
        use crate::core::DiamondStyle;
        let one_row = shape == NodeShape::Diamond && self.config.diamond_style != DiamondStyle::Box;
        let wrapped_lines = if one_row {
            vec![label.replace('\n', " ")]
        } else {
            self.wrap_label(label)
        };
        let label_width = wrapped_lines
            .iter()
            .map(|l| text_cells(l.as_str()))
            .max()
            .unwrap_or(0);
        let label_lines = wrapped_lines.len();

        let (extra_width, extra_height): (usize, i32) = match shape {
            NodeShape::Rectangle
            | NodeShape::RoundedRect
            | NodeShape::Subroutine
            | NodeShape::Stadium => (4, 0),
            NodeShape::DoubleCircle => (8, 0),
            NodeShape::ParallelogramAlt | NodeShape::TrapezoidAlt => (6, 0),
            NodeShape::Diamond => {
                // Diamond height depends on the diamond style
                use crate::core::DiamondStyle;
                let height_extra = match self.config.diamond_style {
                    DiamondStyle::Box => 0,     // 3 lines total
                    DiamondStyle::Inline => -2, // 1 line total (will be clamped to min)
                    DiamondStyle::Tall => 2,    // 5 lines total
                };
                (6, height_extra)
            }
            NodeShape::Circle | NodeShape::Terminal => (4, 0),
            NodeShape::Hexagon => (6, 0),
            NodeShape::Asymmetric | NodeShape::Parallelogram | NodeShape::Trapezoid => (6, 0),
            NodeShape::Cylinder => (6, 2),
        };

        let width = (label_width + extra_width).max(self.config.min_node_width);
        // Add extra height for multi-line labels (each extra line adds 1)
        let base_height = (3i32 + extra_height).max(1) as usize;
        let height = (base_height + label_lines.saturating_sub(1)).max(self.config.min_node_height);

        (width, height)
    }
}

impl Default for FlowchartLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

/// The line style key of an edge type for the core
fn style_class(edge_type: EdgeType) -> StyleClass {
    match edge_type {
        EdgeType::DottedArrow | EdgeType::DottedLine | EdgeType::BiDottedArrow => StyleClass(1),
        EdgeType::ThickArrow | EdgeType::ThickLine | EdgeType::BiThickArrow => StyleClass(2),
        _ => StyleClass(0),
    }
}

/// The mark kinds at the start and at the end of an edge type: each kind
/// of head has its own (arrow, hollow arrow, circle, cross)
pub(crate) fn marks(edge_type: EdgeType) -> Marks {
    let head = match edge_type {
        EdgeType::OpenArrow | EdgeType::BiOpenArrow => MarkKind(2),
        EdgeType::CrossArrow | EdgeType::BiCrossArrow => MarkKind(3),
        EdgeType::DottedArrow | EdgeType::BiDottedArrow => MarkKind(1),
        _ => MarkKind(0),
    };
    let both = matches!(
        edge_type,
        EdgeType::BiArrow
            | EdgeType::BiDottedArrow
            | EdgeType::BiThickArrow
            | EdgeType::BiOpenArrow
            | EdgeType::BiCrossArrow
    );
    Marks {
        start: both.then_some(head),
        end: edge_type.has_arrow().then_some(head),
    }
}

impl LayoutAlgorithm<FlowchartDatabase> for FlowchartLayoutAlgorithm {
    type Output = FlowchartLayoutResult;

    fn layout(&self, database: &FlowchartDatabase) -> Result<Self::Output> {
        let layout_span = span!(
            Level::INFO,
            "layout_flowchart",
            node_count = database.node_count(),
            edge_count = database.edge_count(),
            direction = ?database.direction()
        );
        let _enter = layout_span.enter();

        let nodes: Vec<_> = database.nodes().collect();
        if nodes.is_empty() {
            return Ok(FlowchartLayoutResult::default());
        }
        let direction = database.direction();
        let subgraphs: Vec<_> = database.subgraphs().collect();
        let group_index = |id: &str| {
            subgraphs
                .iter()
                .position(|s| s.id == id || s.mermaid_id.as_deref() == Some(id))
                .map(GroupId)
        };
        let node_index = |id: &str| nodes.iter().position(|n| n.id == id).map(NodeId);
        let end_of = |id: &str| {
            node_index(id)
                .map(End::Node)
                .or_else(|| group_index(id).map(End::Group))
        };

        // The ports face the ranks. A node with a self loop also has ports on
        // its other sides: a self loop has no other rank.
        let looped = |id: &str| database.edges().any(|e| e.from == id && e.to == id);
        let graph_nodes: Vec<graph::Node> = nodes
            .iter()
            .map(|n| {
                let (w, h) = self.calculate_node_size(&n.label, n.shape);
                let size = Size::new(w, h);
                graph::Node {
                    size,
                    group: database
                        .node_subgraph(&n.id)
                        .and_then(|s| group_index(&s.id)),
                    // The ports follow the direction of the node's layout:
                    // see `direction_of` below.
                    ports: Sides::off_corners(size),
                    beside: None,
                }
            })
            .collect();
        let groups: Vec<Group> = subgraphs
            .iter()
            .map(|s| Group {
                parent: s.parent.as_deref().and_then(group_index),
                // The title with a space at each side, and one more border
                // cell, so that no line crosses the border next to the title
                title: if s.title.is_empty() {
                    Size::default()
                } else {
                    let t = graph::padded_size(&s.title);
                    Size::new(t.w + 1, t.h)
                },
                flow: match s.direction {
                    Some(d) if d != direction => GroupFlow::Own(d),
                    _ => GroupFlow::Shared,
                },
            })
            .collect();
        let mut edges = Vec::new();
        let mut kept = Vec::new();
        for e in database.edges() {
            let (Some(from), Some(to)) = (end_of(&e.from), end_of(&e.to)) else {
                continue;
            };
            let label = e.label.clone().filter(|l| !l.is_empty());
            edges.push(graph::Edge {
                from,
                to,
                labels: graph::EdgeLabels {
                    middle: label.as_deref().map(graph::padded_size),
                    ..graph::EdgeLabels::default()
                },
                style: style_class(e.edge_type),
                marks: marks(e.edge_type),
                visible: e.edge_type != EdgeType::Invisible,
                alone: false,
            });
            kept.push((e, label));
        }
        let graph = Graph {
            direction,
            nodes: graph_nodes,
            groups,
            edges,
            spacing: Spacing {
                node_gap: self.config.node_sep,
                rank_gap: self.config.rank_sep,
                padding: self.config.padding,
            },
        };
        // The direction of the layout of each node: that of the innermost
        // group with its own layout (after the border rule of the core), or
        // that of the chart
        let flows = graph::flows(&graph);
        let direction_of: Vec<_> = graph
            .nodes
            .iter()
            .map(|n| {
                let mut at = n.group;
                for _ in 0..=graph.groups.len() {
                    match at {
                        Some(g) => match flows[g.0] {
                            Some(d) => return d,
                            None => at = graph.groups[g.0].parent,
                        },
                        None => break,
                    }
                }
                direction
            })
            .collect();
        let looped_at: Vec<bool> = nodes.iter().map(|n| looped(&n.id)).collect();
        let ports = |v: usize, size: Size| {
            if looped_at[v] {
                Sides::off_corners(size)
            } else {
                Sides::rank_sides(size, direction_of[v])
            }
        };
        // A node grows when its lines at one side need more ports than it
        // has (8 edges from a 5-wide box went around the box).
        let mut graph = graph;
        for (v, node) in graph.nodes.iter_mut().enumerate() {
            node.ports = ports(v, node.size);
        }
        // shortcut: the layered layout is a test switch until phase P5 of the
        // layout redesign; it lays out only graphs without groups and labels.
        let layered = std::env::var_os("FIGUREHEAD_LAYERED").is_some() && layered::supports(&graph);
        let out = if layered {
            layered::widen(&mut graph, ports);
            layered::layout(&graph)
        } else {
            graph::layout_widened(&mut graph, 1, true, ports)
        };
        graph::debug_assert_sound(&graph, &out);
        debug!(
            width = out.size.w,
            height = out.size.h,
            violations = out.violations.len(),
            "flowchart layout done"
        );

        let texts: Vec<graph::EdgeLabels<String>> = kept
            .iter()
            .map(|(_, label)| graph::EdgeLabels {
                middle: label.clone(),
                ..graph::EdgeLabels::default()
            })
            .collect();
        let placed = graph::label_texts(&out, &texts, 1);
        let name_of = |end: End| match end {
            End::Node(v) => nodes[v.0].id.clone(),
            End::Group(g) => subgraphs[g.0].title.clone(),
        };
        let problems = graph::problems(&out, &placed, |item| match item {
            Item::Edge(e) => {
                let edge = &graph.edges[e.0];
                format!("{} to {}", name_of(edge.from), name_of(edge.to))
            }
            Item::Node(n) => nodes[n.0].id.clone(),
            Item::Group(g) => subgraphs[g.0].title.clone(),
        });
        // A label of more lines: one text for each line
        let texts = placed
            .texts
            .into_iter()
            .flatten()
            .flat_map(|(text, x, y)| {
                text.split('\n')
                    .enumerate()
                    .map(|(i, line)| (line.to_string(), x, y + i))
                    .collect::<Vec<_>>()
            })
            .collect();
        let depth = |mut g: usize| {
            let mut d = 0;
            while let Some(p) = graph.groups[g].parent {
                d += 1;
                g = p.0;
            }
            d
        };
        Ok(FlowchartLayoutResult {
            nodes: nodes
                .iter()
                .zip(&out.nodes)
                .map(|(n, r)| PositionedNode {
                    id: n.id.clone(),
                    x: r.x,
                    y: r.y,
                    width: r.w,
                    height: r.h,
                })
                .collect(),
            edges: kept
                .iter()
                .zip(&out.edges)
                .map(|((e, _), r)| PositionedEdge {
                    from_id: e.from.clone(),
                    to_id: e.to.clone(),
                    // An invisible edge has no cells.
                    waypoints: r
                        .as_ref()
                        .map(|r| r.cells.points().to_vec())
                        .unwrap_or_default(),
                })
                .collect(),
            subgraphs: subgraphs
                .iter()
                .zip(&out.groups)
                .enumerate()
                .map(|(g, (s, b))| PositionedSubgraph {
                    id: s.id.clone(),
                    title: s.title.clone(),
                    x: b.rect.x,
                    y: b.rect.y,
                    width: b.rect.w,
                    height: b.rect.h,
                    depth: depth(g),
                    title_x: b.title.x,
                })
                .collect(),
            width: out.size.w,
            height: out.size.h,
            routes: out
                .edges
                .into_iter()
                .zip(&kept)
                .map(|(r, (e, _))| (r, e.edge_type))
                .collect(),
            texts,
            footnotes: placed.footnotes,
            problems,
        })
    }

    fn name(&self) -> &'static str {
        "sugiyama"
    }

    fn direction(&self) -> &'static str {
        "configurable"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Direction;
    use std::collections::HashMap;

    #[test]
    fn test_basic_linear_layout_lr() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Process").unwrap();
        db.add_simple_node("C", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 3);
        assert!(result.width > 0);
        assert!(result.height > 0);

        let node_by_id: HashMap<_, _> = result.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // LR layout: x should increase left to right
        assert!(node_by_id["A"].x < node_by_id["B"].x);
        assert!(node_by_id["B"].x < node_by_id["C"].x);
    }

    #[test]
    fn test_basic_linear_layout_td() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Process").unwrap();
        db.add_simple_node("C", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        let node_by_id: HashMap<_, _> = result.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // TD layout: y should increase top to bottom
        assert!(node_by_id["A"].y < node_by_id["B"].y);
        assert!(node_by_id["B"].y < node_by_id["C"].y);
    }

    #[test]
    fn test_diamond_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Path1").unwrap();
        db.add_simple_node("C", "Path2").unwrap();
        db.add_simple_node("D", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("A", "C").unwrap();
        db.add_simple_edge("B", "D").unwrap();
        db.add_simple_edge("C", "D").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 4);

        let node_by_id: HashMap<_, _> = result.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // B and C should be in the same column (same x)
        assert_eq!(node_by_id["B"].x, node_by_id["C"].x);
        // B and C should have different y positions
        assert_ne!(node_by_id["B"].y, node_by_id["C"].y);
    }

    #[test]
    fn test_empty_database() {
        let db = FlowchartDatabase::new();
        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 0);
        assert_eq!(result.width, 0);
        assert_eq!(result.height, 0);
    }

    #[test]
    fn test_edges_are_routed() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.edges.len(), 1);
        assert_eq!(result.edges[0].from_id, "A");
        assert_eq!(result.edges[0].to_id, "B");
        assert!(result.edges[0].waypoints.len() >= 2);
    }

    #[test]
    fn test_bottom_up_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::BottomUp);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Process").unwrap();
        db.add_simple_node("C", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        let node_by_id: HashMap<_, _> = result.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // BT layout: y should decrease bottom to top (higher y = lower in diagram)
        assert!(node_by_id["A"].y > node_by_id["B"].y);
        assert!(node_by_id["B"].y > node_by_id["C"].y);
    }

    #[test]
    fn test_right_left_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::RightLeft);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Process").unwrap();
        db.add_simple_node("C", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        let node_by_id: HashMap<_, _> = result.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // RL layout: x should decrease right to left
        assert!(node_by_id["A"].x > node_by_id["B"].x);
        assert!(node_by_id["B"].x > node_by_id["C"].x);
    }

    #[test]
    fn test_single_node_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_simple_node("A", "Single").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 1);
        assert_eq!(result.nodes[0].id, "A");
        assert!(result.width > 0);
        assert!(result.height > 0);
    }

    #[test]
    fn test_disconnected_nodes() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_simple_node("A", "Node A").unwrap();
        db.add_simple_node("B", "Node B").unwrap();
        db.add_simple_node("C", "Node C").unwrap();
        // No edges - all disconnected

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 3);
        assert_eq!(result.edges.len(), 0);
        // All nodes should be in layer 0 (no predecessors)
        // They should be positioned horizontally
    }

    #[test]
    fn test_self_loop() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_simple_node("A", "Loop").unwrap();
        db.add_simple_edge("A", "A").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 1);
        assert_eq!(result.edges.len(), 1);
        assert_eq!(result.edges[0].from_id, "A");
        assert_eq!(result.edges[0].to_id, "A");
    }

    #[test]
    fn test_multiple_edges_between_same_nodes() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_labeled_edge("A", "B", crate::core::EdgeType::DottedArrow, "Alternative")
            .unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 2);
        // Both edges should be present
        assert_eq!(result.edges.len(), 2);
    }

    #[test]
    fn test_complex_branching_pattern() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        // A -> B, C, D (three branches)
        // B -> E
        // C -> E
        // D -> E
        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Branch 1").unwrap();
        db.add_simple_node("C", "Branch 2").unwrap();
        db.add_simple_node("D", "Branch 3").unwrap();
        db.add_simple_node("E", "End").unwrap();

        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("A", "C").unwrap();
        db.add_simple_edge("A", "D").unwrap();
        db.add_simple_edge("B", "E").unwrap();
        db.add_simple_edge("C", "E").unwrap();
        db.add_simple_edge("D", "E").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 5);
        assert_eq!(result.edges.len(), 6);

        // B, C, D should be in the same layer (layer 1)
        let layer_b = result
            .nodes
            .iter()
            .position(|n| n.id == "B")
            .map(|i| result.nodes[i].y)
            .unwrap();
        let layer_c = result
            .nodes
            .iter()
            .position(|n| n.id == "C")
            .map(|i| result.nodes[i].y)
            .unwrap();
        let layer_d = result
            .nodes
            .iter()
            .position(|n| n.id == "D")
            .map(|i| result.nodes[i].y)
            .unwrap();
        assert_eq!(layer_b, layer_c);
        assert_eq!(layer_c, layer_d);
    }

    #[test]
    fn test_circular_dependency_handling() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);

        // A -> B -> C -> A (cycle)
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();

        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();
        db.add_simple_edge("C", "A").unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        // Should handle cycles gracefully (topological sort may break ties arbitrarily)
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 3);
        assert_eq!(result.edges.len(), 3);
        // All nodes should be positioned
        assert!(result.width > 0);
        assert!(result.height > 0);
    }

    #[test]
    fn test_node_shapes_affect_sizing() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_shaped_node("A", "Short", crate::core::NodeShape::Rectangle)
            .unwrap();
        db.add_shaped_node(
            "B",
            "This is a very long label",
            crate::core::NodeShape::Rectangle,
        )
        .unwrap();
        db.add_shaped_node("C", "Diamond", crate::core::NodeShape::Diamond)
            .unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        let node_by_id: HashMap<_, _> = result.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        // Long label should result in wider node
        assert!(node_by_id["B"].width >= node_by_id["A"].width);

        // Diamond should have extra height
        assert!(node_by_id["C"].height >= node_by_id["A"].height);
    }

    #[test]
    fn test_all_node_shapes_in_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_shaped_node("R", "Rect", crate::core::NodeShape::Rectangle)
            .unwrap();
        db.add_shaped_node("RR", "Rounded", crate::core::NodeShape::RoundedRect)
            .unwrap();
        db.add_shaped_node("D", "Diamond", crate::core::NodeShape::Diamond)
            .unwrap();
        db.add_shaped_node("C", "Circle", crate::core::NodeShape::Circle)
            .unwrap();
        db.add_shaped_node("S", "Subroutine", crate::core::NodeShape::Subroutine)
            .unwrap();
        db.add_shaped_node("H", "Hexagon", crate::core::NodeShape::Hexagon)
            .unwrap();
        db.add_shaped_node("Cy", "Cylinder", crate::core::NodeShape::Cylinder)
            .unwrap();
        db.add_shaped_node("P", "Parallelogram", crate::core::NodeShape::Parallelogram)
            .unwrap();
        db.add_shaped_node("T", "Trapezoid", crate::core::NodeShape::Trapezoid)
            .unwrap();
        db.add_shaped_node("A", "Asymmetric", crate::core::NodeShape::Asymmetric)
            .unwrap();

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.nodes.len(), 10);
        // All nodes should have valid dimensions
        for node in &result.nodes {
            assert!(node.width > 0);
            assert!(node.height > 0);
        }
    }

    #[test]
    fn test_edge_routing_for_all_directions() {
        let directions = [
            Direction::TopDown,
            Direction::BottomUp,
            Direction::LeftRight,
            Direction::RightLeft,
        ];

        for direction in directions {
            let mut db = FlowchartDatabase::with_direction(direction);
            db.add_simple_node("A", "Start").unwrap();
            db.add_simple_node("B", "End").unwrap();
            db.add_simple_edge("A", "B").unwrap();

            let layout = FlowchartLayoutAlgorithm::new();
            let result = layout.layout(&db).unwrap();

            assert_eq!(result.edges.len(), 1);
            let edge = &result.edges[0];
            assert!(edge.waypoints.len() >= 2);
            // Waypoints should connect from and to nodes
            let from_node = result.nodes.iter().find(|n| n.id == edge.from_id).unwrap();
            let to_node = result.nodes.iter().find(|n| n.id == edge.to_id).unwrap();

            // First waypoint should be near from_node, last near to_node
            let (first_x, first_y) = edge.waypoints[0];
            let (last_x, last_y) = edge.waypoints[edge.waypoints.len() - 1];

            // Check that waypoints are positioned correctly based on direction
            match direction {
                Direction::TopDown => {
                    // First waypoint should be at bottom of from_node
                    assert!(first_y >= from_node.y);
                    // Last waypoint should be at top of to_node
                    assert!(last_y <= to_node.y + to_node.height);
                }
                Direction::BottomUp => {
                    // First waypoint should be at top of from_node
                    assert!(first_y <= from_node.y + from_node.height);
                    // Last waypoint should be at bottom of to_node
                    assert!(last_y >= to_node.y);
                }
                Direction::LeftRight => {
                    // First waypoint should be at right of from_node
                    assert!(first_x >= from_node.x);
                    // Last waypoint should be at left of to_node
                    assert!(last_x <= to_node.x + to_node.width);
                }
                Direction::RightLeft => {
                    // First waypoint should be at left of from_node
                    assert!(first_x <= from_node.x + from_node.width);
                    // Last waypoint should be at right of to_node
                    assert!(last_x >= to_node.x);
                }
            }
        }
    }

    #[test]
    fn test_subgraph_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Process").unwrap();
        db.add_simple_node("C", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        // Add subgraph containing A and B
        db.add_subgraph("Group".to_string(), vec!["A".to_string(), "B".to_string()]);

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        // Should have one subgraph
        assert_eq!(result.subgraphs.len(), 1);

        let subgraph = &result.subgraphs[0];
        assert_eq!(subgraph.id, "subgraph_0");
        assert_eq!(subgraph.title, "Group");

        // Subgraph should enclose nodes A and B
        let node_a = result.nodes.iter().find(|n| n.id == "A").unwrap();
        let node_b = result.nodes.iter().find(|n| n.id == "B").unwrap();

        // Subgraph box should contain both nodes with padding
        assert!(subgraph.x <= node_a.x);
        assert!(subgraph.y <= node_a.y);
        assert!(subgraph.x + subgraph.width >= node_a.x + node_a.width);
        assert!(subgraph.x + subgraph.width >= node_b.x + node_b.width);
        assert!(subgraph.y + subgraph.height >= node_b.y + node_b.height);
    }

    #[test]
    fn test_empty_subgraph_layout() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);

        db.add_simple_node("A", "Start").unwrap();
        db.add_subgraph("Empty".to_string(), vec![]);

        let layout = FlowchartLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        // Should have one subgraph
        assert_eq!(result.subgraphs.len(), 1);

        let subgraph = &result.subgraphs[0];
        assert_eq!(subgraph.title, "Empty");
        assert!(subgraph.width >= 4); // At least title width + borders
        assert!(subgraph.height >= 3); // Minimum height
    }
}
