//! Flowchart layout implementation
//!
//! Arranges flowchart elements in a coordinate system using a Sugiyama-style
//! layered layout algorithm.

use anyhow::Result;
use std::collections::HashMap;
use tracing::{debug, info, span, trace, Level};
use unicode_width::UnicodeWidthStr;

use super::FlowchartDatabase;
use crate::core::{wrap_label, AsciiCanvas, Database, Direction, LayoutAlgorithm, NodeShape};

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

/// Position data for a laid out edge
#[derive(Debug, Clone)]
pub struct PositionedEdge {
    pub from_id: String,
    pub to_id: String,
    pub waypoints: Vec<(usize, usize)>,
    /// For grouped edges from same source (split), the shared junction point
    pub junction: Option<(usize, usize)>,
    /// For grouped edges to same target (merge), the shared junction point
    pub merge_junction: Option<(usize, usize)>,
    /// Index within the edge group (0 = first/leftmost in TD)
    pub group_index: Option<usize>,
    /// Total edges in this group
    pub group_size: Option<usize>,
}

/// Position data for a laid out subgraph (container)
#[derive(Debug, Clone)]
pub struct PositionedSubgraph {
    pub id: String,
    pub title: String,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    /// Nesting depth (0 = top level); renderers draw shallow boxes first
    pub depth: usize,
}

/// Layout output containing positioned elements
#[derive(Debug)]
pub struct FlowchartLayoutResult {
    pub nodes: Vec<PositionedNode>,
    pub edges: Vec<PositionedEdge>,
    pub subgraphs: Vec<PositionedSubgraph>,
    pub width: usize,
    pub height: usize,
}

/// Layout configuration
#[derive(Debug, Clone)]
pub struct LayoutConfig {
    pub node_sep: usize,
    pub rank_sep: usize,
    pub min_node_width: usize,
    pub min_node_height: usize,
    pub padding: usize,
    pub max_label_width: usize, // Max width before label wraps (0 = no wrap)
    pub diamond_style: crate::core::DiamondStyle,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            node_sep: 1, // was 4: horizontal gap between nodes in same layer
            rank_sep: 4, // gap between layers (need 4 for visible edge lines in LR splits)
            min_node_width: 5,
            min_node_height: 3,
            padding: 1,          // was 2: canvas edge padding
            max_label_width: 30, // Wrap labels longer than 30 chars
            diamond_style: crate::core::DiamondStyle::Box,
        }
    }
}

/// Flowchart layout algorithm implementation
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
            .map(|l| UnicodeWidthStr::width(l.as_str()))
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

/// Build a standalone database for a collapsed cluster: its member nodes,
/// the edges among them, its descendant subgraphs, and its declared
/// direction. Used to lay out `direction`-declaring subgraphs recursively.
fn build_cluster_database(database: &FlowchartDatabase, cluster_id: &str) -> FlowchartDatabase {
    let cluster = database.get_subgraph(cluster_id).expect("cluster exists");
    let mut sub =
        FlowchartDatabase::with_direction(cluster.direction.unwrap_or(database.direction()));

    let members: std::collections::HashSet<String> = database
        .subgraph_all_members(cluster_id)
        .into_iter()
        .collect();
    for node in database.nodes() {
        if members.contains(&node.id) {
            let _ = sub.add_node(node.clone());
        }
    }

    // Register descendant subgraphs breadth-first (parents before children)
    // and remember the id mapping for parent links and edge endpoints.
    let mut id_map: HashMap<String, String> = HashMap::new();
    let mut queue: Vec<String> = database
        .subgraph_children(cluster_id)
        .iter()
        .map(|s| s.id.clone())
        .collect();
    let mut index = 0;
    while index < queue.len() {
        let sg_id = queue[index].clone();
        index += 1;
        if let Some(sg) = database.get_subgraph(&sg_id) {
            let new_id = sub.add_subgraph_with_meta(
                sg.title.clone(),
                sg.members.clone(),
                sg.mermaid_id.clone(),
                sg.direction,
            );
            if let Some(new_parent) = sg.parent.as_deref().and_then(|p| id_map.get(p)) {
                sub.set_subgraph_parent(&new_id, new_parent);
            }
            id_map.insert(sg_id.clone(), new_id);
            for child in database.subgraph_children(&sg_id) {
                queue.push(child.id.clone());
            }
        }
    }

    // Edges fully inside the cluster (including edges to nested subgraphs)
    for edge in database.edges() {
        let map_endpoint = |id: &str| -> Option<String> {
            if members.contains(id) {
                Some(id.to_string())
            } else {
                id_map.get(id).cloned()
            }
        };
        if let (Some(from), Some(to)) = (map_endpoint(&edge.from), map_endpoint(&edge.to)) {
            let mut mapped = edge.clone();
            mapped.from = from;
            mapped.to = to;
            let _ = sub.add_edge(mapped);
        }
    }

    sub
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
        let _enter = layout_span.enter(); // Enter span to track duration

        trace!("Starting flowchart layout");

        let direction = database.direction();

        // Collect nodes and calculate sizes
        let size_span = span!(Level::DEBUG, "calculate_node_sizes");
        let _size_enter = size_span.enter();
        let nodes: Vec<_> = database.nodes().collect();
        if nodes.is_empty() {
            debug!("Empty database, returning empty layout");
            return Ok(FlowchartLayoutResult {
                nodes: Vec::new(),
                edges: Vec::new(),
                subgraphs: Vec::new(),
                width: 0,
                height: 0,
            });
        }

        // Per-subgraph direction: a cluster declaring a direction different
        // from the graph is laid out recursively in its own direction and
        // embedded into the outer layout as a single super-node.
        let collapsed_ids: Vec<String> = {
            let candidates: Vec<&str> = database
                .subgraphs()
                .filter(|sg| {
                    sg.direction.is_some()
                        && sg.direction != Some(direction)
                        && !database.subgraph_all_members(&sg.id).is_empty()
                })
                .map(|sg| sg.id.as_str())
                .collect();
            // Keep only maximal clusters (no collapsed ancestor); nested
            // direction changes are handled by the recursive sub-layout.
            candidates
                .iter()
                .filter(|&&id| {
                    let mut parent = database
                        .get_subgraph(id)
                        .and_then(|sg| sg.parent.as_deref());
                    while let Some(p) = parent {
                        if candidates.contains(&p) {
                            return false;
                        }
                        parent = database.get_subgraph(p).and_then(|sg| sg.parent.as_deref());
                    }
                    true
                })
                .map(|&id| id.to_string())
                .collect()
        };

        // member node id / descendant subgraph id -> collapsed cluster id
        let mut collapse_map: HashMap<String, String> = HashMap::new();
        for cluster_id in &collapsed_ids {
            for member in database.subgraph_all_members(cluster_id) {
                collapse_map.insert(member, cluster_id.clone());
            }
            let mut stack: Vec<String> = database
                .subgraph_children(cluster_id)
                .iter()
                .map(|s| s.id.clone())
                .collect();
            while let Some(descendant) = stack.pop() {
                for child in database.subgraph_children(&descendant) {
                    stack.push(child.id.clone());
                }
                collapse_map.insert(descendant, cluster_id.clone());
            }
        }

        // Recursively lay out each collapsed cluster
        let mut cluster_layouts: HashMap<String, FlowchartLayoutResult> = HashMap::new();
        for cluster_id in &collapsed_ids {
            let sub_database = build_cluster_database(database, cluster_id);
            let sub_layout = self.layout(&sub_database)?;
            cluster_layouts.insert(cluster_id.clone(), sub_layout);
        }

        // Ids that participate in the outer layout: nodes outside collapsed
        // clusters plus one pseudo-node per collapsed cluster
        let layout_ids: Vec<&str> = nodes
            .iter()
            .map(|n| n.id.as_str())
            .filter(|id| !collapse_map.contains_key(*id))
            .chain(collapsed_ids.iter().map(|id| {
                database
                    .get_subgraph(id)
                    .map(|sg| sg.id.as_str())
                    .unwrap_or(id.as_str())
            }))
            .collect();

        let mut node_sizes: HashMap<&str, (usize, usize)> = HashMap::new();
        for node in &nodes {
            if collapse_map.contains_key(node.id.as_str()) {
                continue;
            }
            let size = self.calculate_node_size(&node.label, node.shape);
            node_sizes.insert(&node.id, size);
        }
        for cluster_id in &collapsed_ids {
            let sub = &cluster_layouts[cluster_id];
            let sg = database.get_subgraph(cluster_id).expect("cluster exists");
            let title_min = AsciiCanvas::text_cells(&sg.title) + 4;
            // Actual content extent (the sub-canvas keeps trailing slack)
            let content_w = sub
                .nodes
                .iter()
                .map(|n| n.x + n.width)
                .chain(sub.subgraphs.iter().map(|s| s.x + s.width))
                .chain(
                    sub.edges
                        .iter()
                        .flat_map(|e| e.waypoints.iter().map(|&(x, _)| x + 1)),
                )
                .max()
                .unwrap_or(sub.width);
            let content_h = sub
                .nodes
                .iter()
                .map(|n| n.y + n.height)
                .chain(sub.subgraphs.iter().map(|s| s.y + s.height))
                .chain(
                    sub.edges
                        .iter()
                        .flat_map(|e| e.waypoints.iter().map(|&(_, y)| y + 1)),
                )
                .max()
                .unwrap_or(sub.height);
            let width = (content_w + 3).max(title_min);
            let height = content_h + 3;
            node_sizes.insert(sg.id.as_str(), (width, height));
        }
        debug!(node_count = layout_ids.len(), "Calculated node sizes");
        drop(_size_enter);

        // Assign layers using topological sort
        let layer_span = span!(Level::DEBUG, "assign_layers");
        let _layer_enter = layer_span.enter();

        // Effective edges: an edge endpoint naming a subgraph id constrains
        // all of that subgraph's member nodes (recursively); endpoints inside
        // a collapsed cluster resolve to the cluster's pseudo-node. Plain
        // edges pass through unchanged, keeping identical behavior otherwise.
        let id_lookup: HashMap<&str, &str> = layout_ids.iter().map(|&id| (id, id)).collect();
        let expand_endpoint = |id: &str| -> Vec<String> {
            let id = collapse_map.get(id).map(String::as_str).unwrap_or(id);
            if collapsed_ids.iter().any(|c| c == id) || database.has_node(id) {
                vec![id.to_string()]
            } else if database.get_subgraph(id).is_some() {
                database
                    .subgraph_all_members(id)
                    .into_iter()
                    .map(|m| collapse_map.get(&m).cloned().unwrap_or(m))
                    .collect()
            } else {
                Vec::new()
            }
        };
        let mut effective_edges: Vec<(&str, &str)> = Vec::new();
        for edge in database.edges() {
            let froms = expand_endpoint(&edge.from);
            let tos = expand_endpoint(&edge.to);
            for f in &froms {
                for t in &tos {
                    if let (Some(&f), Some(&t)) =
                        (id_lookup.get(f.as_str()), id_lookup.get(t.as_str()))
                    {
                        // Skip constraints that collapsed into a self-loop
                        // (both endpoints inside the same cluster)
                        if f == t && edge.from != edge.to {
                            continue;
                        }
                        effective_edges.push((f, t));
                    }
                }
            }
        }

        // Kahn's algorithm over the effective edges (mirrors
        // FlowchartDatabase::topological_sort including tie-breaking)
        let mut in_degree: HashMap<&str, usize> = HashMap::new();
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut preds_map: HashMap<&str, Vec<&str>> = HashMap::new();
        for &id in &layout_ids {
            in_degree.insert(id, 0);
            adjacency.insert(id, Vec::new());
            preds_map.insert(id, Vec::new());
        }
        for &(from, to) in &effective_edges {
            if let Some(deg) = in_degree.get_mut(to) {
                *deg += 1;
            }
            if let Some(adj) = adjacency.get_mut(from) {
                adj.push(to);
            }
            if let Some(preds) = preds_map.get_mut(to) {
                preds.push(from);
            }
        }

        let mut queue: Vec<&str> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(&id, _)| id)
            .collect();
        queue.sort();

        let mut sorted: Vec<&str> = Vec::new();
        while let Some(node) = queue.pop() {
            sorted.push(node);
            if let Some(neighbors) = adjacency.get(node) {
                for &neighbor in neighbors {
                    if let Some(deg) = in_degree.get_mut(neighbor) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push(neighbor);
                            queue.sort();
                        }
                    }
                }
            }
        }
        if sorted.len() < layout_ids.len() {
            // Cycle: append remaining nodes in insertion order
            for &id in &layout_ids {
                if !sorted.contains(&id) {
                    sorted.push(id);
                }
            }
        }

        let mut layers: HashMap<&str, usize> = HashMap::new();
        for &node_id in &sorted {
            // Layer = max layer of predecessors + 1
            let empty = Vec::new();
            let preds = preds_map.get(node_id).unwrap_or(&empty);
            let layer = if preds.is_empty() {
                0
            } else {
                preds
                    .iter()
                    .filter_map(|&p| layers.get(p))
                    .max()
                    .map(|&l| l + 1)
                    .unwrap_or(0)
            };
            layers.insert(node_id, layer);
        }

        // Group nodes by layer
        let max_layer = layers.values().max().copied().unwrap_or(0);
        let mut layer_nodes: Vec<Vec<&str>> = vec![Vec::new(); max_layer + 1];
        for (&node_id, &layer) in &layers {
            layer_nodes[layer].push(node_id);
        }

        // Initial sort for determinism, then apply barycenter ordering
        for layer in &mut layer_nodes {
            layer.sort();
        }

        // Apply barycenter ordering to minimize edge crossings
        let crossing_count =
            super::ordering::order_layers_barycenter(database, &mut layer_nodes, 4);

        debug!(
            max_layer,
            layer_count = layer_nodes.len(),
            crossing_count,
            "Assigned nodes to layers with barycenter ordering"
        );
        drop(_layer_enter);

        // Subgraph ancestry chain (root..innermost) for every laid-out id;
        // used to keep cluster members contiguous within a layer and to
        // reserve space between nodes for subgraph borders. A collapsed
        // cluster's pseudo-node carries the cluster's own ancestor chain.
        let node_chain: HashMap<&str, Vec<&str>> = layout_ids
            .iter()
            .map(|&id| {
                let mut current = if collapsed_ids.iter().any(|c| c == id) {
                    database
                        .get_subgraph(id)
                        .and_then(|sg| sg.parent.as_deref())
                        .and_then(|p| database.get_subgraph(p))
                } else {
                    database.node_subgraph(id)
                };
                let mut chain: Vec<&str> = Vec::new();
                while let Some(sg) = current {
                    chain.push(sg.id.as_str());
                    current = sg
                        .parent
                        .as_deref()
                        .and_then(|parent| database.get_subgraph(parent));
                }
                chain.reverse(); // root first
                (id, chain)
            })
            .collect();

        if database.subgraph_count() > 0 {
            // Keep members of the same top-level subgraph adjacent so their
            // bounding boxes do not swallow unrelated nodes.
            for layer in &mut layer_nodes {
                let mut first_seen: HashMap<&str, usize> = HashMap::new();
                for (index, &id) in layer.iter().enumerate() {
                    let group = node_chain
                        .get(id)
                        .and_then(|c| c.first().copied())
                        .unwrap_or(id);
                    first_seen.entry(group).or_insert(index);
                }
                layer.sort_by_key(|&id| {
                    let group = node_chain
                        .get(id)
                        .and_then(|c| c.first().copied())
                        .unwrap_or(id);
                    first_seen[group]
                });
            }
        }

        // Extra rank separation where subgraph borders sit between layers:
        // a box that ends at layer L and another that starts at layer L+1
        // both put border rows into the same rank gap, leaving no room for
        // edge junctions between the boxes.
        let mut cluster_extra: Vec<usize> = vec![0; layer_nodes.len()];
        if database.subgraph_count() > 0 {
            let mut sg_span: HashMap<&str, (usize, usize)> = HashMap::new();
            for (node, chain) in &node_chain {
                if let Some(&layer) = layers.get(*node) {
                    for sg in chain {
                        let entry = sg_span.entry(sg).or_insert((usize::MAX, 0));
                        entry.0 = entry.0.min(layer);
                        entry.1 = entry.1.max(layer);
                    }
                }
            }
            for boundary in 0..layer_nodes.len().saturating_sub(1) {
                let mut ends = 0usize;
                let mut starts = 0usize;
                for &node in &layer_nodes[boundary] {
                    let count = node_chain
                        .get(node)
                        .map(|chain| {
                            chain
                                .iter()
                                .filter(|sg| sg_span.get(*sg).map(|s| s.1) == Some(boundary))
                                .count()
                        })
                        .unwrap_or(0);
                    ends = ends.max(count);
                }
                for &node in &layer_nodes[boundary + 1] {
                    let count = node_chain
                        .get(node)
                        .map(|chain| {
                            chain
                                .iter()
                                .filter(|sg| sg_span.get(*sg).map(|s| s.0) == Some(boundary + 1))
                                .count()
                        })
                        .unwrap_or(0);
                    starts = starts.max(count);
                }
                cluster_extra[boundary] = (2 * ends + 2 * starts).saturating_sub(2);
            }
        }

        // Gap between two adjacent nodes in a layer: base separation plus
        // two cells per subgraph border that runs between them.
        let empty_chain: Vec<&str> = Vec::new();
        let sep_between = |a: &str, b: &str| -> usize {
            let ca = node_chain.get(a).unwrap_or(&empty_chain);
            let cb = node_chain.get(b).unwrap_or(&empty_chain);
            let common = ca.iter().zip(cb.iter()).take_while(|(x, y)| x == y).count();
            let borders = (ca.len() - common) + (cb.len() - common);
            self.config.node_sep + 2 * borders
        };
        // Total span of a layer including per-pair separations
        let layer_span =
            |layer: &[&str], sizes: &HashMap<&str, (usize, usize)>, use_width: bool| -> usize {
                let mut total = 0;
                for (i, &id) in layer.iter().enumerate() {
                    let (w, h) = sizes[id];
                    total += if use_width { w } else { h };
                    if i + 1 < layer.len() {
                        total += sep_between(id, layer[i + 1]);
                    }
                }
                total
            };

        // Normalize node widths within layers for LR/RL direction (for alignment)
        // TD/BU keeps natural heights - shapes extend as needed
        match direction {
            Direction::TopDown | Direction::BottomUp => {
                // Keep natural heights - no normalization needed
            }
            Direction::LeftRight | Direction::RightLeft => {
                // Normalize widths within layers
                let mut layer_max_widths: HashMap<usize, usize> = HashMap::new();
                for &node_id in &sorted {
                    if let (Some(&layer), Some(&(width, _))) =
                        (layers.get(node_id), node_sizes.get(node_id))
                    {
                        let max = layer_max_widths.entry(layer).or_insert(0);
                        *max = (*max).max(width);
                    }
                }
                for &node_id in &sorted {
                    if let (Some(&layer), Some((_, height))) =
                        (layers.get(node_id), node_sizes.get(node_id).copied())
                    {
                        if let Some(&max_width) = layer_max_widths.get(&layer) {
                            node_sizes.insert(node_id, (max_width, height));
                        }
                    }
                }
            }
        }

        // Calculate positions based on direction
        let position_span = span!(Level::DEBUG, "calculate_positions", direction = ?direction);
        let _position_enter = position_span.enter();
        let mut positioned_nodes = Vec::new();
        let mut max_width = 0;
        let mut max_height = 0;

        match direction {
            Direction::TopDown | Direction::BottomUp => {
                // Vertical layout: layers are rows (Y), nodes distributed on X
                // Find the widest layer (sum of node widths + gaps) for centering
                let widest_layer_width = layer_nodes
                    .iter()
                    .map(|layer| layer_span(layer, &node_sizes, true))
                    .max()
                    .unwrap_or(0);
                // Center X is at padding + widest_layer_width / 2
                let center_x = self.config.padding + widest_layer_width / 2;

                let mut y = self.config.padding;

                let layer_iter: Box<dyn Iterator<Item = (usize, &Vec<&str>)>> =
                    if direction.is_reversed() {
                        Box::new(layer_nodes.iter().enumerate().rev())
                    } else {
                        Box::new(layer_nodes.iter().enumerate())
                    };

                let mut placed_center_x: HashMap<String, usize> = HashMap::new();
                for (layer_idx, layer) in layer_iter {
                    let mut layer_height = 0;

                    if layer.len() == 1 {
                        // Single node: center it under its already-placed flow
                        // neighbors (keeps cluster members aligned instead of
                        // drifting to the global center line); fall back to
                        // the global center line when there are none.
                        let node_id = layer[0];
                        let (width, height) = node_sizes[node_id];
                        let neighbors = if direction.is_reversed() {
                            database.successors(node_id)
                        } else {
                            database.predecessors(node_id)
                        };
                        let anchor_centers: Vec<usize> = neighbors
                            .iter()
                            .filter_map(|n| placed_center_x.get(*n).copied())
                            .collect();
                        let x = if anchor_centers.is_empty() {
                            center_x.saturating_sub(width / 2)
                        } else {
                            let avg = anchor_centers.iter().sum::<usize>() / anchor_centers.len();
                            avg.saturating_sub(width / 2)
                        };
                        placed_center_x.insert(node_id.to_string(), x + width / 2);
                        positioned_nodes.push(PositionedNode {
                            id: node_id.to_string(),
                            x,
                            y,
                            width,
                            height,
                        });
                        layer_height = height;
                        max_width = max_width.max(x + width + self.config.padding);
                    } else {
                        // Multiple nodes - distribute across from center
                        let total_width = layer_span(layer, &node_sizes, true);
                        let start_x = center_x.saturating_sub(total_width / 2);
                        let mut x = start_x;

                        for (index, &node_id) in layer.iter().enumerate() {
                            let (width, height) = node_sizes[node_id];
                            placed_center_x.insert(node_id.to_string(), x + width / 2);
                            positioned_nodes.push(PositionedNode {
                                id: node_id.to_string(),
                                x,
                                y,
                                width,
                                height,
                            });

                            x += width;
                            if index + 1 < layer.len() {
                                x += sep_between(node_id, layer[index + 1]);
                            }
                            layer_height = layer_height.max(height);
                            max_width = max_width.max(x);
                        }
                    }

                    // Boundary between this row of nodes and the next one
                    // placed below it (flow boundary index = lower layer)
                    let boundary = if direction.is_reversed() {
                        layer_idx.wrapping_sub(1)
                    } else {
                        layer_idx
                    };
                    let extra = cluster_extra.get(boundary).copied().unwrap_or(0);
                    y += layer_height + self.config.rank_sep + extra;
                    max_height = max_height.max(y);
                }
            }
            Direction::LeftRight | Direction::RightLeft => {
                // Horizontal layout: layers are columns (X), nodes distributed on Y
                //
                // Labeled plain edges (no split/merge junction) render their
                // label inline on the edge line, so the gap between their
                // layers must be wide enough for the text.
                let mut gap_after: Vec<usize> = (0..layer_nodes.len())
                    .map(|l| self.config.rank_sep + cluster_extra.get(l).copied().unwrap_or(0))
                    .collect();
                {
                    let mut out_deg: HashMap<&str, usize> = HashMap::new();
                    let mut in_deg: HashMap<&str, usize> = HashMap::new();
                    for edge in database.edges() {
                        *out_deg.entry(edge.from.as_str()).or_insert(0) += 1;
                        *in_deg.entry(edge.to.as_str()).or_insert(0) += 1;
                    }
                    for edge in database.edges() {
                        let Some(label) = &edge.label else { continue };
                        if out_deg.get(edge.from.as_str()).copied().unwrap_or(0) > 1
                            || in_deg.get(edge.to.as_str()).copied().unwrap_or(0) > 1
                        {
                            continue; // split/merge edges keep junction routing
                        }
                        let (Some(&lf), Some(&lt)) =
                            (layers.get(edge.from.as_str()), layers.get(edge.to.as_str()))
                        else {
                            continue;
                        };
                        if lt != lf + 1 {
                            continue;
                        }
                        // label + padding + visible line stubs on both sides
                        let need = (UnicodeWidthStr::width(label.as_str()) + 8).min(28);
                        gap_after[lf] = gap_after[lf].max(need);
                    }
                }

                // First, calculate the maximum height needed for any layer
                let mut layer_max_heights: Vec<usize> = Vec::new();
                for layer in &layer_nodes {
                    layer_max_heights.push(layer_span(layer, &node_sizes, false));
                }
                let total_max_height = *layer_max_heights.iter().max().unwrap_or(&0);

                let mut x = self.config.padding;

                let layer_iter: Box<dyn Iterator<Item = (usize, &Vec<&str>)>> =
                    if direction.is_reversed() {
                        Box::new(layer_nodes.iter().enumerate().rev())
                    } else {
                        Box::new(layer_nodes.iter().enumerate())
                    };

                for (layer_idx, layer) in layer_iter {
                    // Calculate total height of this layer's nodes
                    let layer_height = layer_max_heights[layer_idx];
                    // Center the layer vertically
                    let start_y =
                        self.config.padding + (total_max_height.saturating_sub(layer_height)) / 2;
                    let mut y = start_y;
                    let mut layer_width = 0;

                    for (index, &node_id) in layer.iter().enumerate() {
                        let (width, height) = node_sizes[node_id];
                        positioned_nodes.push(PositionedNode {
                            id: node_id.to_string(),
                            x,
                            y,
                            width,
                            height,
                        });

                        y += height;
                        if index + 1 < layer.len() {
                            y += sep_between(node_id, layer[index + 1]);
                        }
                        layer_width = layer_width.max(width);
                        max_height = max_height.max(y);
                    }

                    // The gap after this column separates it from the next
                    // column placed to its right; edges crossing it run from
                    // the lower to the higher of the two layers.
                    let gap = if direction.is_reversed() {
                        gap_after
                            .get(layer_idx.wrapping_sub(1))
                            .copied()
                            .unwrap_or(self.config.rank_sep)
                    } else {
                        gap_after[layer_idx]
                    };
                    x += layer_width + gap;
                    max_width = max_width.max(x);
                }
                // Ensure max_height accounts for the centered layout
                max_height = max_height.max(self.config.padding + total_max_height);
            }
        }

        debug!(
            positioned_node_count = positioned_nodes.len(),
            max_width, max_height, "Node positioning completed"
        );
        drop(_position_enter);

        // Calculate subgraph bounding boxes BEFORE edge routing so that
        // (a) the whole layout can be shifted if boxes extend past the
        // canvas origin, and (b) edges can connect to subgraph borders.
        // Children are computed first so parents enclose nested boxes.
        let subgraph_span = span!(Level::DEBUG, "calculate_subgraphs");
        let _subgraph_enter = subgraph_span.enter();

        let subgraph_list: Vec<_> = database.subgraphs().collect();
        // id -> (x1, y1, x2, y2) exclusive bounds, possibly negative
        let mut raw_boxes: HashMap<String, (isize, isize, isize, isize)> = HashMap::new();
        {
            let node_rect: HashMap<&str, (usize, usize, usize, usize)> = positioned_nodes
                .iter()
                .map(|n| (n.id.as_str(), (n.x, n.y, n.width, n.height)))
                .collect();

            let mut order: Vec<usize> = (0..subgraph_list.len()).collect();
            order
                .sort_by_key(|&i| std::cmp::Reverse(database.subgraph_depth(&subgraph_list[i].id)));

            for &i in &order {
                let sg = subgraph_list[i];
                if collapsed_ids.iter().any(|c| c == &sg.id) {
                    // Collapsed cluster: the box IS the pseudo-node rect
                    if let Some(&(x, y, w, h)) = node_rect.get(sg.id.as_str()) {
                        raw_boxes.insert(
                            sg.id.clone(),
                            (x as isize, y as isize, (x + w) as isize, (y + h) as isize),
                        );
                    }
                    continue;
                }
                if collapse_map.contains_key(&sg.id) {
                    // Descendant of a collapsed cluster: box comes from the
                    // recursive sub-layout, merged in later
                    continue;
                }
                let mut min_x = isize::MAX;
                let mut min_y = isize::MAX;
                let mut max_x = isize::MIN;
                let mut max_y = isize::MIN;
                for member in &sg.members {
                    if let Some(&(x, y, w, h)) = node_rect.get(member.as_str()) {
                        min_x = min_x.min(x as isize);
                        min_y = min_y.min(y as isize);
                        max_x = max_x.max((x + w) as isize);
                        max_y = max_y.max((y + h) as isize);
                    }
                }
                for child in database.subgraph_children(&sg.id) {
                    if let Some(&(cx1, cy1, cx2, cy2)) = raw_boxes.get(&child.id) {
                        min_x = min_x.min(cx1);
                        min_y = min_y.min(cy1);
                        max_x = max_x.max(cx2);
                        max_y = max_y.max(cy2);
                    }
                }

                let title_min_width = (AsciiCanvas::text_cells(&sg.title) + 4) as isize;
                let (x1, y1, mut x2, y2) = if min_x == isize::MAX {
                    // Empty subgraph: minimal box near the origin
                    let x1 = self.config.padding as isize;
                    let y1 = self.config.padding as isize;
                    (x1, y1, x1 + title_min_width, y1 + 3)
                } else {
                    // 1 gap row/col between content and border on all sides
                    (min_x - 2, min_y - 2, max_x + 2, max_y + 2)
                };
                if x2 - x1 < title_min_width {
                    x2 = x1 + title_min_width;
                }
                raw_boxes.insert(sg.id.clone(), (x1, y1, x2, y2));
            }
        }

        // Shift the whole layout so no subgraph box has negative coordinates
        let mut dx = 0isize;
        let mut dy = 0isize;
        for &(x1, y1, _, _) in raw_boxes.values() {
            dx = dx.max(-x1);
            dy = dy.max(-y1);
        }
        if dx > 0 || dy > 0 {
            for node in &mut positioned_nodes {
                node.x = (node.x as isize + dx) as usize;
                node.y = (node.y as isize + dy) as usize;
            }
            max_width = (max_width as isize + dx) as usize;
            max_height = (max_height as isize + dy) as usize;
        }

        let mut positioned_subgraphs: Vec<PositionedSubgraph> = subgraph_list
            .iter()
            .filter(|sg| raw_boxes.contains_key(&sg.id))
            .map(|sg| {
                let (x1, y1, x2, y2) = raw_boxes[&sg.id];
                PositionedSubgraph {
                    id: sg.id.clone(),
                    title: sg.title.clone(),
                    x: (x1 + dx) as usize,
                    y: (y1 + dy) as usize,
                    width: (x2 - x1) as usize,
                    height: (y2 - y1) as usize,
                    depth: database.subgraph_depth(&sg.id),
                }
            })
            .collect();
        debug!(
            subgraph_count = positioned_subgraphs.len(),
            "Subgraph bounding boxes calculated"
        );
        drop(_subgraph_enter);

        // Route edges with grouping for splits and merges
        let edge_span = span!(Level::DEBUG, "route_edges");
        let _edge_enter = edge_span.enter();

        // Resolve edge endpoints through collapsed clusters; edges fully
        // inside a cluster were already routed by the recursive sub-layout.
        let resolved_edges: Vec<crate::core::EdgeData> = database
            .edges()
            .filter_map(|edge| {
                let from = collapse_map
                    .get(&edge.from)
                    .cloned()
                    .unwrap_or_else(|| edge.from.clone());
                let to = collapse_map
                    .get(&edge.to)
                    .cloned()
                    .unwrap_or_else(|| edge.to.clone());
                if from == to && edge.from != edge.to {
                    return None; // internal cluster edge
                }
                let mut resolved = edge.clone();
                resolved.from = from;
                resolved.to = to;
                Some(resolved)
            })
            .collect();

        // Group edges by source node (for splits)
        let mut edges_by_source: HashMap<&str, Vec<&crate::core::EdgeData>> = HashMap::new();
        // Group edges by target node (for merges)
        let mut edges_by_target: HashMap<&str, Vec<&crate::core::EdgeData>> = HashMap::new();
        for edge in &resolved_edges {
            edges_by_source.entry(&edge.from).or_default().push(edge);
            edges_by_target.entry(&edge.to).or_default().push(edge);
        }

        let mut positioned_edges = Vec::new();
        // Routing rectangles: nodes plus subgraph boxes, so edges whose
        // endpoint is a subgraph id connect to the subgraph border
        let mut node_positions: HashMap<String, PositionedNode> = positioned_nodes
            .iter()
            .map(|n| (n.id.clone(), n.clone()))
            .collect();
        for subgraph in &positioned_subgraphs {
            node_positions
                .entry(subgraph.id.clone())
                .or_insert_with(|| PositionedNode {
                    id: subgraph.id.clone(),
                    x: subgraph.x,
                    y: subgraph.y,
                    width: subgraph.width,
                    height: subgraph.height,
                });
        }

        // Pre-calculate merge junctions for targets with multiple incoming FORWARD edges
        // (back-edges enter from the side and shouldn't count toward merge junctions)
        let mut merge_junctions: HashMap<&str, (usize, usize)> = HashMap::new();
        for (target_id, incoming_edges) in &edges_by_target {
            if let Some(to) = node_positions.get(*target_id) {
                // Count only VISIBLE forward edges (invisible edges are pure
                // layout constraints; back-edges enter from the side)
                let forward_edge_count = incoming_edges
                    .iter()
                    .filter(|edge| edge.edge_type != crate::core::EdgeType::Invisible)
                    .filter(|edge| {
                        if let Some(from) = node_positions.get(edge.from.as_str()) {
                            // Forward edge: source is "before" target in flow direction
                            match direction {
                                Direction::TopDown => from.y < to.y,
                                Direction::BottomUp => from.y > to.y,
                                Direction::LeftRight => from.x < to.x,
                                Direction::RightLeft => from.x > to.x,
                            }
                        } else {
                            false
                        }
                    })
                    .count();

                if forward_edge_count > 1 {
                    let merge_point = match direction {
                        Direction::TopDown => (to.x + to.width / 2, to.y.saturating_sub(2)),
                        Direction::BottomUp => (to.x + to.width / 2, to.y + to.height + 2),
                        Direction::LeftRight => (to.x.saturating_sub(2), to.y + to.height / 2),
                        Direction::RightLeft => (to.x + to.width + 2, to.y + to.height / 2),
                    };
                    merge_junctions.insert(*target_id, merge_point);
                }
            }
        }

        let mut any_back_edges = false;
        // Take each group at its first edge, because the map order changes between runs
        for first in &resolved_edges {
            let source_id = first.from.as_str();
            let Some(edges) = edges_by_source.remove(source_id) else {
                continue;
            };
            let Some(from) = node_positions.get(source_id) else {
                continue;
            };

            // Invisible edges are layout-only constraints: they never render,
            // so they must not force a split junction on their source.
            let group_size = edges
                .iter()
                .filter(|e| e.edge_type != crate::core::EdgeType::Invisible)
                .count();
            let is_split = group_size > 1;

            // Calculate junction point for splits
            let junction = if is_split {
                match direction {
                    Direction::TopDown => Some((from.x + from.width / 2, from.y + from.height + 1)),
                    Direction::BottomUp => {
                        Some((from.x + from.width / 2, from.y.saturating_sub(1)))
                    }
                    Direction::LeftRight => {
                        Some((from.x + from.width + 1, from.y + from.height / 2))
                    }
                    Direction::RightLeft => {
                        Some((from.x.saturating_sub(1), from.y + from.height / 2))
                    }
                }
            } else {
                None
            };

            // Sort edges for consistent ordering (by target position)
            let mut sorted_edges: Vec<_> = edges.into_iter().collect();
            sorted_edges.sort_by_key(|e| {
                node_positions
                    .get(e.to.as_str())
                    .map(|n| (n.x, n.y))
                    .unwrap_or((usize::MAX, usize::MAX))
            });

            for (group_index, edge) in sorted_edges.into_iter().enumerate() {
                let Some(to) = node_positions.get(edge.to.as_str()) else {
                    continue;
                };

                // Check if this edge is part of a merge
                let merge_junction = merge_junctions.get(edge.to.as_str()).copied();

                // Detect back-edges (edges going against the flow direction)
                // Back-edge: when normal routing would require going "backwards"
                // In TopDown: target top <= source bottom means edge goes UP
                let is_back_edge = match direction {
                    Direction::TopDown => to.y < from.y,   // target above source
                    Direction::BottomUp => to.y > from.y,  // target below source
                    Direction::LeftRight => to.x < from.x, // target left of source
                    Direction::RightLeft => to.x > from.x, // target right of source
                };
                any_back_edges |= is_back_edge;

                // Calculate exit and entry points (and waypoints for back-edges)
                let waypoints = if is_back_edge {
                    // Route back-edges around the diagram through a side
                    // channel. Segments must skirt around every node's
                    // bounding box: `seg_clear` reports whether an
                    // axis-aligned segment stays clear of all nodes other
                    // than the edge's own endpoints.
                    let seg_clear = |x1: usize, y1: usize, x2: usize, y2: usize| -> bool {
                        let (lox, hix) = (x1.min(x2), x1.max(x2));
                        let (loy, hiy) = (y1.min(y2), y1.max(y2));
                        !node_positions.values().any(|n| {
                            n.id != source_id
                                && n.id != edge.to
                                && n.width > 0
                                && n.height > 0
                                && hix >= n.x
                                && lox <= n.x + n.width - 1
                                && hiy >= n.y
                                && loy <= n.y + n.height - 1
                        })
                    };
                    let route_x = max_width + 2; // Route 2 cells past right edge
                    let mut points = match direction {
                        Direction::TopDown | Direction::BottomUp => {
                            // Exit from right side, go right, along, left,
                            // enter from right. Entry stops at the border
                            // cell so the arrowhead lands adjacent to it.
                            let exit_x = from.x + from.width;
                            let exit_y = from.y + from.height / 2;
                            let entry_x = to.x + to.width - 1;
                            let entry_y = to.y + to.height / 2;
                            if seg_clear(exit_x, exit_y, route_x, exit_y) {
                                vec![
                                    (exit_x, exit_y),
                                    (route_x, exit_y),
                                    (route_x, entry_y),
                                    (entry_x, entry_y),
                                ]
                            } else {
                                // The straight run to the side channel is
                                // blocked by a sibling node: escape
                                // vertically first (below the occupied
                                // rows for TD, above them for BU), then
                                // run over to the channel.
                                let escape_x = from.x + from.width / 2;
                                let (escape_y, clear_y) = match direction {
                                    Direction::TopDown => {
                                        let escape_y = from.y + from.height;
                                        let mut clear_y = escape_y + 1;
                                        while clear_y < max_height + 1
                                            && !(seg_clear(escape_x, escape_y, escape_x, clear_y)
                                                && seg_clear(escape_x, clear_y, route_x, clear_y))
                                        {
                                            clear_y += 1;
                                        }
                                        (escape_y, clear_y)
                                    }
                                    _ => {
                                        let escape_y = from.y.saturating_sub(1);
                                        let mut clear_y = escape_y.saturating_sub(1);
                                        while clear_y > 0
                                            && !(seg_clear(escape_x, escape_y, escape_x, clear_y)
                                                && seg_clear(escape_x, clear_y, route_x, clear_y))
                                        {
                                            clear_y -= 1;
                                        }
                                        (escape_y, clear_y)
                                    }
                                };
                                vec![
                                    (escape_x, escape_y),
                                    (escape_x, clear_y),
                                    (route_x, clear_y),
                                    (route_x, entry_y),
                                    (entry_x, entry_y),
                                ]
                            }
                        }
                        Direction::LeftRight | Direction::RightLeft => {
                            // Exit from the bottom, run along a channel
                            // below the diagram, enter from the bottom.
                            // Entry stops at the border cell so the
                            // arrowhead lands adjacent to it.
                            let route_y = max_height + 2;
                            let exit_x = from.x + from.width / 2;
                            let exit_y = from.y + from.height;
                            let entry_x = to.x + to.width / 2;
                            let entry_y = to.y + to.height - 1;
                            if seg_clear(exit_x, exit_y, exit_x, route_y) {
                                vec![
                                    (exit_x, exit_y),
                                    (exit_x, route_y),
                                    (entry_x, route_y),
                                    (entry_x, entry_y),
                                ]
                            } else {
                                // The drop to the bottom channel is blocked
                                // by a node below the source: escape
                                // sideways first (right of the occupied
                                // columns for LR, left of them for RL),
                                // then drop down to the channel.
                                let escape_y = from.y + from.height / 2;
                                let (escape_x, clear_x) = match direction {
                                    Direction::LeftRight => {
                                        let escape_x = from.x + from.width;
                                        let mut clear_x = escape_x + 1;
                                        while clear_x < max_width + 1
                                            && !(seg_clear(escape_x, escape_y, clear_x, escape_y)
                                                && seg_clear(clear_x, escape_y, clear_x, route_y))
                                        {
                                            clear_x += 1;
                                        }
                                        (escape_x, clear_x)
                                    }
                                    _ => {
                                        let escape_x = from.x.saturating_sub(1);
                                        let mut clear_x = escape_x.saturating_sub(1);
                                        while clear_x > 0
                                            && !(seg_clear(escape_x, escape_y, clear_x, escape_y)
                                                && seg_clear(clear_x, escape_y, clear_x, route_y))
                                        {
                                            clear_x -= 1;
                                        }
                                        (escape_x, clear_x)
                                    }
                                };
                                vec![
                                    (escape_x, escape_y),
                                    (clear_x, escape_y),
                                    (clear_x, route_y),
                                    (entry_x, route_y),
                                    (entry_x, entry_y),
                                ]
                            }
                        }
                    };
                    // Escape routes clamped at the canvas edge can produce
                    // zero-length segments; drop the duplicated waypoints.
                    points.dedup();
                    points
                } else {
                    // Normal forward edge
                    // Slanted shapes (parallelograms/trapezoids) draw their
                    // side walls one cell inside the bounding box at the
                    // middle row, so horizontal edges reach one cell further.
                    let side_inset = |id: &str| -> usize {
                        match database.get_node(id).map(|n| n.shape) {
                            Some(
                                NodeShape::Parallelogram
                                | NodeShape::ParallelogramAlt
                                | NodeShape::Trapezoid
                                | NodeShape::TrapezoidAlt,
                            ) => 1,
                            _ => 0,
                        }
                    };
                    let (exit_x, exit_y, entry_x, entry_y) = match direction {
                        Direction::TopDown => (
                            from.x + from.width / 2,
                            from.y + from.height,
                            to.x + to.width / 2,
                            to.y,
                        ),
                        Direction::BottomUp => (
                            from.x + from.width / 2,
                            from.y,
                            to.x + to.width / 2,
                            to.y + to.height,
                        ),
                        Direction::LeftRight => (
                            from.x + from.width - side_inset(&edge.from),
                            from.y + from.height / 2,
                            to.x + side_inset(&edge.to),
                            to.y + to.height / 2,
                        ),
                        Direction::RightLeft => (
                            from.x + side_inset(&edge.from),
                            from.y + from.height / 2,
                            to.x + to.width - side_inset(&edge.to),
                            to.y + to.height / 2,
                        ),
                    };

                    // Horizontal layouts must enter targets horizontally.
                    // When source and target sit on different rows, route
                    // orthogonally through the rank gap so the arrowhead
                    // arrives at the target's side border instead of stabbing
                    // it vertically: exit ── turn │ turn ──▶ entry.
                    // Only for plain edges: split/merge edges are drawn via
                    // their junctions, and their waypoints only anchor labels.
                    let is_horizontal =
                        matches!(direction, Direction::LeftRight | Direction::RightLeft);
                    let gap_wide_enough = entry_x.abs_diff(exit_x) >= 2;
                    if is_horizontal
                        && exit_y != entry_y
                        && gap_wide_enough
                        && !is_split
                        && merge_junction.is_none()
                    {
                        // Turn close to the target so the long first run can
                        // carry an inline edge label.
                        let turn_x = if entry_x > exit_x {
                            entry_x - 2
                        } else {
                            entry_x + 2
                        };
                        vec![
                            (exit_x, exit_y),
                            (turn_x, exit_y),
                            (turn_x, entry_y),
                            (entry_x, entry_y),
                        ]
                    } else {
                        vec![(exit_x, exit_y), (entry_x, entry_y)]
                    }
                };

                let is_invisible = edge.edge_type == crate::core::EdgeType::Invisible;
                positioned_edges.push(PositionedEdge {
                    from_id: edge.from.clone(),
                    to_id: edge.to.clone(),
                    waypoints,
                    junction: if is_invisible { None } else { junction },
                    merge_junction: if is_invisible { None } else { merge_junction },
                    group_index: if is_split && !is_invisible {
                        Some(group_index)
                    } else {
                        None
                    },
                    group_size: if is_split && !is_invisible {
                        Some(group_size)
                    } else {
                        None
                    },
                });
            }
        }
        debug!(
            positioned_edge_count = positioned_edges.len(),
            "Edge routing completed"
        );
        drop(_edge_enter);

        // Embed the recursive cluster layouts into the outer coordinate
        // space: content starts one cell inside the cluster's border box.
        for cluster_id in &collapsed_ids {
            let Some(sub) = cluster_layouts.get(cluster_id) else {
                continue;
            };
            let Some(pseudo) = positioned_nodes
                .iter()
                .find(|n| &n.id == cluster_id)
                .cloned()
            else {
                continue;
            };
            let off_x = pseudo.x + 1;
            let off_y = pseudo.y + 1;
            for node in &sub.nodes {
                positioned_nodes.push(PositionedNode {
                    id: node.id.clone(),
                    x: node.x + off_x,
                    y: node.y + off_y,
                    width: node.width,
                    height: node.height,
                });
            }
            for edge in &sub.edges {
                positioned_edges.push(PositionedEdge {
                    from_id: edge.from_id.clone(),
                    to_id: edge.to_id.clone(),
                    waypoints: edge
                        .waypoints
                        .iter()
                        .map(|&(x, y)| (x + off_x, y + off_y))
                        .collect(),
                    junction: edge.junction.map(|(x, y)| (x + off_x, y + off_y)),
                    merge_junction: edge.merge_junction.map(|(x, y)| (x + off_x, y + off_y)),
                    group_index: edge.group_index,
                    group_size: edge.group_size,
                });
            }
            let base_depth = database.subgraph_depth(cluster_id) + 1;
            for subgraph in &sub.subgraphs {
                positioned_subgraphs.push(PositionedSubgraph {
                    id: format!("{}::{}", cluster_id, subgraph.id),
                    title: subgraph.title.clone(),
                    x: subgraph.x + off_x,
                    y: subgraph.y + off_y,
                    width: subgraph.width,
                    height: subgraph.height,
                    depth: base_depth + subgraph.depth,
                });
            }
        }

        // Check if any back-edges need extra width for routing around diagram
        let back_edge_margin = if any_back_edges { 4 } else { 0 }; // route_x uses max_width + 2

        let mut final_width = max_width + self.config.padding + back_edge_margin;
        let mut final_height = max_height + self.config.padding;
        // Canvas must also cover subgraph borders
        for subgraph in &positioned_subgraphs {
            final_width = final_width.max(subgraph.x + subgraph.width);
            final_height = final_height.max(subgraph.y + subgraph.height);
        }
        info!(
            node_count = positioned_nodes.len(),
            edge_count = positioned_edges.len(),
            subgraph_count = positioned_subgraphs.len(),
            width = final_width,
            height = final_height,
            "Layout completed"
        );

        Ok(FlowchartLayoutResult {
            nodes: positioned_nodes,
            edges: positioned_edges,
            subgraphs: positioned_subgraphs,
            width: final_width,
            height: final_height,
        })
    }

    fn name(&self) -> &'static str {
        "sugiyama"
    }

    fn version(&self) -> &'static str {
        "0.2.0"
    }

    fn direction(&self) -> &'static str {
        "configurable"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
