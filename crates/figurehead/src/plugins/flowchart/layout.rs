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
    /// Each cell of the route, in order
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
        let wrapped_lines = self.wrap_label(label);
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

/// The size of an edge label: its lines, with one space at each side
fn label_size(label: &str) -> Size {
    let lines: Vec<&str> = label.split('\n').collect();
    let w = lines.iter().map(|l| text_cells(l)).max().unwrap_or(0);
    Size::new(w + 2, lines.len())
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
                    ports: if looped(&n.id) {
                        Sides::off_corners(size)
                    } else {
                        Sides::rank_sides(size, direction)
                    },
                    beside: None,
                }
            })
            .collect();
        let groups: Vec<Group> = subgraphs
            .iter()
            .map(|s| Group {
                parent: s.parent.as_deref().and_then(group_index),
                title: if s.title.is_empty() {
                    Size::default()
                } else {
                    graph::padded_size(&s.title)
                },
                // shortcut: the core places an Own group as a Shared one;
                // item B12 adds the layout of its own direction.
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
                    middle: label.as_deref().map(label_size),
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
        let out = graph::layout(&graph);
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
                    waypoints: r.as_ref().map(|r| r.cells.clone()).unwrap_or_default(),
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
