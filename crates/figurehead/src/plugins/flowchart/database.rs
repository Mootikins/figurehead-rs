//! Flowchart database implementation
//!
//! Stores flowchart diagram data including nodes with shapes,
//! edges with types and labels, and the flow direction.

use anyhow::Result;
use std::collections::HashMap;
use tracing::{debug, trace};

use crate::core::{Database, Direction, EdgeData, EdgeType, NodeData, NodeShape, StyleDefinition};

/// A subgraph container grouping related nodes
#[derive(Debug, Clone)]
pub struct Subgraph {
    /// Unique identifier for this subgraph (e.g., "subgraph_0" or slugified title)
    pub id: String,
    /// Display title for the subgraph border
    pub title: String,
    /// Node IDs contained directly in this subgraph (nested subgraphs own
    /// their members themselves)
    pub members: Vec<String>,
    /// Internal id of the enclosing subgraph, if nested
    pub parent: Option<String>,
    /// Author-facing id (`subgraph myId [Title]`), used by edges that
    /// connect to the subgraph itself
    pub mermaid_id: Option<String>,
    /// Direction declared inside the subgraph (`direction TB`), if any
    pub direction: Option<Direction>,
}

impl Subgraph {
    /// Create a new subgraph with the given title and members
    pub fn new(id: String, title: String, members: Vec<String>) -> Self {
        Self {
            id,
            title,
            members,
            parent: None,
            mermaid_id: None,
            direction: None,
        }
    }
}

/// Flowchart database implementation
///
/// Stores nodes, edges, and metadata for flowchart diagrams.
/// Maintains insertion order for deterministic layout.
#[derive(Debug, Default)]
pub struct FlowchartDatabase {
    /// Flow direction for the diagram
    direction: Direction,
    /// Nodes indexed by ID
    nodes: HashMap<String, NodeData>,
    /// Edges in insertion order
    edges: Vec<EdgeData>,
    /// Node IDs in insertion order (for deterministic iteration)
    node_order: Vec<String>,
    /// Subgraphs in insertion order
    subgraphs: Vec<Subgraph>,
    /// Counter for generating unique subgraph IDs
    subgraph_counter: usize,
    /// Class definitions from `classDef` statements
    class_defs: HashMap<String, StyleDefinition>,
}

impl FlowchartDatabase {
    /// Create a new empty database
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a new database with a specific direction
    pub fn with_direction(direction: Direction) -> Self {
        Self {
            direction,
            ..Default::default()
        }
    }

    /// Set the flow direction
    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
    }

    /// Get the flow direction
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// Check if a node exists
    pub fn has_node(&self, id: &str) -> bool {
        self.nodes.contains_key(id)
    }

    /// Get in-degree (number of incoming edges) for a node
    pub fn in_degree(&self, node_id: &str) -> usize {
        self.edges.iter().filter(|e| e.to == node_id).count()
    }

    /// Get out-degree (number of outgoing edges) for a node
    pub fn out_degree(&self, node_id: &str) -> usize {
        self.edges.iter().filter(|e| e.from == node_id).count()
    }

    /// Get IDs of nodes that this node points to
    pub fn successors(&self, node_id: &str) -> Vec<&str> {
        self.edges
            .iter()
            .filter(|e| e.from == node_id)
            .map(|e| e.to.as_str())
            .collect()
    }

    /// Get IDs of nodes that point to this node
    pub fn predecessors(&self, node_id: &str) -> Vec<&str> {
        self.edges
            .iter()
            .filter(|e| e.to == node_id)
            .map(|e| e.from.as_str())
            .collect()
    }

    /// Get source nodes (no incoming edges)
    pub fn source_nodes(&self) -> Vec<&str> {
        self.node_order
            .iter()
            .filter(|id| self.in_degree(id) == 0)
            .map(|id| id.as_str())
            .collect()
    }

    /// Get sink nodes (no outgoing edges)
    pub fn sink_nodes(&self) -> Vec<&str> {
        self.node_order
            .iter()
            .filter(|id| self.out_degree(id) == 0)
            .map(|id| id.as_str())
            .collect()
    }

    /// Topological sort using Kahn's algorithm
    /// Returns nodes in topological order, or all nodes if graph has cycles
    pub fn topological_sort(&self) -> Vec<&str> {
        trace!(
            node_count = self.node_count(),
            edge_count = self.edge_count(),
            "Starting topological sort"
        );
        let mut in_degree: HashMap<&str, usize> = HashMap::new();
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();

        // Initialize
        for id in &self.node_order {
            in_degree.insert(id.as_str(), 0);
            adjacency.insert(id.as_str(), Vec::new());
        }

        // Build adjacency and in-degree
        for edge in &self.edges {
            if let Some(deg) = in_degree.get_mut(edge.to.as_str()) {
                *deg += 1;
            }
            if let Some(adj) = adjacency.get_mut(edge.from.as_str()) {
                adj.push(edge.to.as_str());
            }
        }

        // Process nodes with in-degree 0
        let mut queue: Vec<&str> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(&id, _)| id)
            .collect();

        // Sort for determinism
        queue.sort();

        let mut result = Vec::new();

        while let Some(node) = queue.pop() {
            result.push(node);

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

        // If we didn't get all nodes, there's a cycle
        // Return what we have plus remaining nodes
        if result.len() < self.node_order.len() {
            debug!(
                sorted_count = result.len(),
                total_nodes = self.node_order.len(),
                "Cycle detected in graph"
            );
            for id in &self.node_order {
                if !result.contains(&id.as_str()) {
                    result.push(id.as_str());
                }
            }
        }

        debug!(sorted_count = result.len(), "Topological sort completed");
        result
    }

    /// Get edges between two specific nodes
    pub fn edges_between(&self, from: &str, to: &str) -> Vec<&EdgeData> {
        self.edges
            .iter()
            .filter(|e| e.from == from && e.to == to)
            .collect()
    }

    /// Add a subgraph with the given title and member node IDs
    ///
    /// Returns the generated subgraph ID. Nodes that are already in another
    /// subgraph are silently ignored (first subgraph wins).
    pub fn add_subgraph(&mut self, title: String, members: Vec<String>) -> String {
        self.add_subgraph_with_meta(title, members, None, None)
    }

    /// Add a subgraph with full metadata: author-facing id and inner direction
    ///
    /// Returns the generated subgraph ID. Nodes that are already in another
    /// subgraph are silently ignored (first subgraph wins), which makes
    /// nested subgraphs own their members (inner subgraphs register first).
    pub fn add_subgraph_with_meta(
        &mut self,
        title: String,
        members: Vec<String>,
        mermaid_id: Option<String>,
        direction: Option<Direction>,
    ) -> String {
        let id = format!("subgraph_{}", self.subgraph_counter);
        self.subgraph_counter += 1;

        // Filter out nodes that are already in another subgraph
        let existing_members: std::collections::HashSet<&str> = self
            .subgraphs
            .iter()
            .flat_map(|s| s.members.iter().map(|m| m.as_str()))
            .collect();

        let filtered_members: Vec<String> = members
            .into_iter()
            .filter(|m| {
                if existing_members.contains(m.as_str()) {
                    trace!(node_id = %m, subgraph_id = %id, "Node already in another subgraph, skipping");
                    false
                } else {
                    true
                }
            })
            .collect();

        trace!(
            subgraph_id = %id,
            subgraph_title = %title,
            member_count = filtered_members.len(),
            "Adding subgraph to database"
        );

        let mut subgraph = Subgraph::new(id.clone(), title, filtered_members);
        subgraph.mermaid_id = mermaid_id;
        subgraph.direction = direction;
        self.subgraphs.push(subgraph);

        debug!(subgraph_count = self.subgraphs.len(), "Subgraph added");
        id
    }

    /// Record that `child_id` is nested directly inside `parent_id`
    pub fn set_subgraph_parent(&mut self, child_id: &str, parent_id: &str) {
        if let Some(subgraph) = self.subgraphs.iter_mut().find(|s| s.id == child_id) {
            subgraph.parent = Some(parent_id.to_string());
        }
    }

    /// Find a subgraph by its author-facing mermaid id
    pub fn subgraph_by_mermaid_id(&self, mermaid_id: &str) -> Option<&Subgraph> {
        self.subgraphs
            .iter()
            .find(|s| s.mermaid_id.as_deref() == Some(mermaid_id))
    }

    /// Direct child subgraphs of a subgraph
    pub fn subgraph_children(&self, id: &str) -> Vec<&Subgraph> {
        self.subgraphs
            .iter()
            .filter(|s| s.parent.as_deref() == Some(id))
            .collect()
    }

    /// Nesting depth of a subgraph (0 = top level)
    pub fn subgraph_depth(&self, id: &str) -> usize {
        let mut depth = 0;
        let mut current = self.get_subgraph(id).and_then(|s| s.parent.as_deref());
        while let Some(parent_id) = current {
            depth += 1;
            current = self
                .get_subgraph(parent_id)
                .and_then(|s| s.parent.as_deref());
            if depth > self.subgraphs.len() {
                break; // defensive: cyclic parents
            }
        }
        depth
    }

    /// The nesting depth of each subgraph, as `subgraph_depth` gives it. One
    /// call is faster than a call of `subgraph_depth` for each subgraph.
    pub fn subgraph_depths(&self) -> HashMap<&str, usize> {
        // The first subgraph with an ID wins, as in `get_subgraph`.
        let mut parents: HashMap<&str, Option<&str>> = HashMap::new();
        for subgraph in &self.subgraphs {
            parents
                .entry(&subgraph.id)
                .or_insert(subgraph.parent.as_deref());
        }
        // A walk that does not end gives this depth, as in `subgraph_depth`.
        let cyclic = self.subgraphs.len() + 1;
        let mut depths: HashMap<&str, usize> = HashMap::with_capacity(parents.len());
        for &start in parents.keys() {
            // Walk up to a known depth or past the root. Store each depth.
            let mut path = Vec::new();
            let mut current = Some(start);
            let mut next = loop {
                let Some(id) = current else { break None };
                if let Some(&depth) = depths.get(id) {
                    break Some(depth);
                }
                if path.len() > self.subgraphs.len() {
                    break Some(cyclic); // defensive: cyclic parents
                }
                path.push(id);
                current = parents.get(id).copied().flatten();
            };
            for id in path.into_iter().rev() {
                let depth = next.map_or(0, |depth| (depth + 1).min(cyclic));
                depths.insert(id, depth);
                next = Some(depth);
            }
        }
        parents.keys().map(|&id| (id, depths[id])).collect()
    }

    /// All node IDs inside a subgraph, including nested subgraph members
    pub fn subgraph_all_members(&self, id: &str) -> Vec<String> {
        let mut result = Vec::new();
        let mut stack = vec![id.to_string()];
        let mut visited = std::collections::HashSet::new();
        while let Some(current) = stack.pop() {
            if !visited.insert(current.clone()) {
                continue;
            }
            if let Some(subgraph) = self.get_subgraph(&current) {
                result.extend(subgraph.members.iter().cloned());
            }
            for child in self.subgraph_children(&current) {
                stack.push(child.id.clone());
            }
        }
        result
    }

    /// Remove a node entirely (used to drop phantom nodes auto-created for
    /// edges that actually reference a subgraph id)
    pub fn remove_node(&mut self, id: &str) {
        self.nodes.remove(id);
        self.node_order.retain(|n| n != id);
        for subgraph in &mut self.subgraphs {
            subgraph.members.retain(|m| m != id);
        }
    }

    /// Rewrite every edge endpoint equal to `from_id` to `to_id`
    pub fn rewrite_edge_endpoints(&mut self, from_id: &str, to_id: &str) {
        for edge in &mut self.edges {
            if edge.from == from_id {
                edge.from = to_id.to_string();
            }
            if edge.to == from_id {
                edge.to = to_id.to_string();
            }
        }
    }

    /// Get a subgraph by ID
    pub fn get_subgraph(&self, id: &str) -> Option<&Subgraph> {
        self.subgraphs.iter().find(|s| s.id == id)
    }

    /// Iterate over all subgraphs
    pub fn subgraphs(&self) -> impl Iterator<Item = &Subgraph> {
        self.subgraphs.iter()
    }

    /// Get the subgraph that contains a given node, if any
    pub fn node_subgraph(&self, node_id: &str) -> Option<&Subgraph> {
        self.subgraphs
            .iter()
            .find(|s| s.members.iter().any(|m| m == node_id))
    }

    /// Get the count of subgraphs
    pub fn subgraph_count(&self) -> usize {
        self.subgraphs.len()
    }
}

impl Database for FlowchartDatabase {
    type Node = NodeData;
    type Edge = EdgeData;

    fn add_node(&mut self, node: NodeData) -> Result<()> {
        trace!(node_id = %node.id, node_label = %node.label, node_shape = ?node.shape, "Adding node to database");
        if !self.nodes.contains_key(&node.id) {
            self.node_order.push(node.id.clone());
        }
        self.nodes.insert(node.id.clone(), node);
        debug!(node_count = self.node_count(), "Node added");
        Ok(())
    }

    fn add_edge(&mut self, edge: EdgeData) -> Result<()> {
        trace!(
            edge_from = %edge.from,
            edge_to = %edge.to,
            edge_type = ?edge.edge_type,
            edge_label = ?edge.label,
            "Adding edge to database"
        );
        self.edges.push(edge);
        debug!(edge_count = self.edge_count(), "Edge added");
        Ok(())
    }

    fn get_node(&self, id: &str) -> Option<&NodeData> {
        self.nodes.get(id)
    }

    fn nodes(&self) -> impl Iterator<Item = &NodeData> {
        self.node_order.iter().filter_map(|id| self.nodes.get(id))
    }

    fn edges(&self) -> impl Iterator<Item = &EdgeData> {
        self.edges.iter()
    }

    fn clear(&mut self) {
        self.nodes.clear();
        self.edges.clear();
        self.node_order.clear();
        self.subgraphs.clear();
        self.subgraph_counter = 0;
        self.class_defs.clear();
    }

    fn node_count(&self) -> usize {
        self.nodes.len()
    }

    fn edge_count(&self) -> usize {
        self.edges.len()
    }
}

// Convenience methods for adding nodes/edges with less boilerplate
impl FlowchartDatabase {
    /// Add a simple node with default rectangle shape
    pub fn add_simple_node(&mut self, id: &str, label: &str) -> Result<()> {
        self.add_node(NodeData::new(id, label))
    }

    /// Add a node with a specific shape
    pub fn add_shaped_node(&mut self, id: &str, label: &str, shape: NodeShape) -> Result<()> {
        self.add_node(NodeData::with_shape(id, label, shape))
    }

    /// Add a simple edge with default arrow type
    pub fn add_simple_edge(&mut self, from: &str, to: &str) -> Result<()> {
        self.add_edge(EdgeData::new(from, to))
    }

    /// Add an edge with a specific type
    pub fn add_typed_edge(&mut self, from: &str, to: &str, edge_type: EdgeType) -> Result<()> {
        self.add_edge(EdgeData::with_type(from, to, edge_type))
    }

    /// Add an edge with a label
    pub fn add_labeled_edge(
        &mut self,
        from: &str,
        to: &str,
        edge_type: EdgeType,
        label: &str,
    ) -> Result<()> {
        self.add_edge(EdgeData::with_label(from, to, edge_type, label))
    }

    /// Ensure a node exists, creating it with default shape if not
    pub fn ensure_node(&mut self, id: &str) -> Result<()> {
        if !self.has_node(id) {
            self.add_simple_node(id, id)?;
        }
        Ok(())
    }

    /// Define a CSS class with a style definition
    ///
    /// Example: `classDef highlight fill:#f9f,stroke:#333`
    pub fn define_class(&mut self, name: impl Into<String>, style: StyleDefinition) {
        let name = name.into();
        trace!(class_name = %name, "Defining class");
        self.class_defs.insert(name, style);
    }

    /// Get a class definition by name
    pub fn get_class(&self, name: &str) -> Option<&StyleDefinition> {
        self.class_defs.get(name)
    }

    /// Check if a class is defined
    pub fn has_class(&self, name: &str) -> bool {
        self.class_defs.contains_key(name)
    }

    /// Apply a class to a node
    ///
    /// Returns true if the node exists and the class was applied.
    pub fn apply_class(&mut self, node_id: &str, class_name: &str) -> bool {
        if let Some(node) = self.nodes.get_mut(node_id) {
            node.add_class(class_name);
            trace!(node_id = %node_id, class_name = %class_name, "Applied class to node");
            true
        } else {
            false
        }
    }

    /// Apply inline style to a node
    ///
    /// Example: `style A fill:#f9f,stroke:#333`
    pub fn apply_node_style(&mut self, node_id: &str, style: StyleDefinition) -> bool {
        if let Some(node) = self.nodes.get_mut(node_id) {
            node.set_style(style);
            trace!(node_id = %node_id, "Applied inline style to node");
            true
        } else {
            false
        }
    }

    /// Apply style to an edge by index
    ///
    /// Example: `linkStyle 0 stroke:#ff3,stroke-width:4px`
    pub fn apply_edge_style(&mut self, edge_index: usize, style: StyleDefinition) -> bool {
        if let Some(edge) = self.edges.get_mut(edge_index) {
            edge.set_style(style);
            trace!(edge_index = %edge_index, "Applied style to edge");
            true
        } else {
            false
        }
    }

    /// Apply a style to all edges (from `linkStyle default ...`)
    pub fn apply_edge_style_all(&mut self, style: StyleDefinition) {
        for edge in &mut self.edges {
            edge.set_style(style.clone());
        }
        trace!("Applied default style to all edges");
    }

    /// Resolve the effective style for a node
    ///
    /// Combines class definitions and inline styles. Inline styles take precedence.
    pub fn resolve_node_style(&self, node_id: &str) -> Option<StyleDefinition> {
        let node = self.nodes.get(node_id)?;

        let mut style = StyleDefinition::default();

        // The special `default` class applies to every node first
        if let Some(default_style) = self.class_defs.get("default") {
            style.merge(default_style);
        }

        // Apply class styles in order
        for class_name in &node.classes {
            if let Some(class_style) = self.class_defs.get(class_name) {
                style.merge(class_style);
            }
        }

        // Apply inline style last (takes precedence)
        if let Some(inline) = &node.inline_style {
            style.merge(inline);
        }

        if style.is_empty() {
            None
        } else {
            Some(style)
        }
    }

    /// Iterate over all class definitions
    pub fn class_definitions(&self) -> impl Iterator<Item = (&str, &StyleDefinition)> {
        self.class_defs.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Get the number of defined classes
    pub fn class_count(&self) -> usize {
        self.class_defs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_database_basic_operations() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "Process").unwrap();
        db.add_simple_node("C", "End").unwrap();

        assert_eq!(db.node_count(), 3);
        assert!(db.has_node("A"));
        assert!(!db.has_node("Z"));

        let node_a = db.get_node("A").unwrap();
        assert_eq!(node_a.label, "Start");
        assert_eq!(node_a.shape, NodeShape::Rectangle);

        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        assert_eq!(db.edge_count(), 2);
    }

    #[test]
    fn test_node_shapes() {
        let mut db = FlowchartDatabase::new();

        db.add_shaped_node("A", "Decision", NodeShape::Diamond)
            .unwrap();
        db.add_shaped_node("B", "Process", NodeShape::RoundedRect)
            .unwrap();

        assert_eq!(db.get_node("A").unwrap().shape, NodeShape::Diamond);
        assert_eq!(db.get_node("B").unwrap().shape, NodeShape::RoundedRect);
    }

    #[test]
    fn test_edge_types_and_labels() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();

        db.add_typed_edge("A", "B", EdgeType::DottedArrow).unwrap();
        db.add_labeled_edge("B", "C", EdgeType::ThickArrow, "Yes")
            .unwrap();

        let edges: Vec<_> = db.edges().collect();
        assert_eq!(edges[0].edge_type, EdgeType::DottedArrow);
        assert_eq!(edges[1].edge_type, EdgeType::ThickArrow);
        assert_eq!(edges[1].label, Some("Yes".to_string()));
    }

    #[test]
    fn test_direction() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        assert_eq!(db.direction(), Direction::LeftRight);

        db.set_direction(Direction::TopDown);
        assert_eq!(db.direction(), Direction::TopDown);
    }

    #[test]
    fn test_graph_analysis() {
        let mut db = FlowchartDatabase::new();

        // A -> B -> C
        //      |
        //      v
        //      D
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("D", "D").unwrap();

        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();
        db.add_simple_edge("B", "D").unwrap();

        assert_eq!(db.in_degree("A"), 0);
        assert_eq!(db.in_degree("B"), 1);
        assert_eq!(db.out_degree("B"), 2);

        assert_eq!(db.source_nodes(), vec!["A"]);
        assert!(db.sink_nodes().contains(&"C"));
        assert!(db.sink_nodes().contains(&"D"));

        assert_eq!(db.successors("B"), vec!["C", "D"]);
        assert_eq!(db.predecessors("B"), vec!["A"]);
    }

    #[test]
    fn test_topological_sort() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();

        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("B", "C").unwrap();

        let sorted = db.topological_sort();
        let a_pos = sorted.iter().position(|&x| x == "A").unwrap();
        let b_pos = sorted.iter().position(|&x| x == "B").unwrap();
        let c_pos = sorted.iter().position(|&x| x == "C").unwrap();

        assert!(a_pos < b_pos);
        assert!(b_pos < c_pos);
    }

    #[test]
    fn test_ensure_node() {
        let mut db = FlowchartDatabase::new();

        db.ensure_node("A").unwrap();
        assert!(db.has_node("A"));
        assert_eq!(db.get_node("A").unwrap().label, "A");

        // Second call should not create duplicate
        db.ensure_node("A").unwrap();
        assert_eq!(db.node_count(), 1);
    }

    #[test]
    fn test_iteration_order() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();

        // Should iterate in insertion order
        let ids: Vec<_> = db.nodes().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["C", "A", "B"]);
    }

    #[test]
    fn test_subgraph_basic() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "Node A").unwrap();
        db.add_simple_node("B", "Node B").unwrap();

        let id = db.add_subgraph(
            "Cluster".to_string(),
            vec!["A".to_string(), "B".to_string()],
        );

        assert_eq!(id, "subgraph_0");
        assert_eq!(db.subgraph_count(), 1);

        let sg = db.get_subgraph("subgraph_0").unwrap();
        assert_eq!(sg.title, "Cluster");
        assert_eq!(sg.members, vec!["A", "B"]);
    }

    #[test]
    fn test_subgraph_node_lookup() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "Node A").unwrap();
        db.add_simple_node("B", "Node B").unwrap();
        db.add_simple_node("C", "Node C").unwrap();

        db.add_subgraph(
            "Group 1".to_string(),
            vec!["A".to_string(), "B".to_string()],
        );

        assert!(db.node_subgraph("A").is_some());
        assert_eq!(db.node_subgraph("A").unwrap().title, "Group 1");
        assert!(db.node_subgraph("C").is_none());
    }

    #[test]
    fn test_subgraph_first_wins() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "Node A").unwrap();

        db.add_subgraph("First".to_string(), vec!["A".to_string()]);
        db.add_subgraph("Second".to_string(), vec!["A".to_string()]);

        // A should only be in the first subgraph
        assert_eq!(db.subgraph_count(), 2);
        let first = db.get_subgraph("subgraph_0").unwrap();
        let second = db.get_subgraph("subgraph_1").unwrap();

        assert_eq!(first.members, vec!["A"]);
        assert!(second.members.is_empty());
    }

    #[test]
    fn test_subgraph_iteration() {
        let mut db = FlowchartDatabase::new();

        db.add_subgraph("Alpha".to_string(), vec![]);
        db.add_subgraph("Beta".to_string(), vec![]);

        let titles: Vec<_> = db.subgraphs().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["Alpha", "Beta"]);
    }

    #[test]
    fn all_subgraph_depths_agree_with_one_depth() {
        let mut db = FlowchartDatabase::new();
        let ids: Vec<String> = (0..6)
            .map(|i| db.add_subgraph(format!("S{i}"), vec![]))
            .collect();
        db.set_subgraph_parent(&ids[1], &ids[0]);
        db.set_subgraph_parent(&ids[2], &ids[1]);
        db.set_subgraph_parent(&ids[3], &ids[0]);
        // A parent that is not a subgraph, and a cycle
        db.set_subgraph_parent(&ids[4], "missing");
        db.set_subgraph_parent(&ids[5], &ids[5]);
        // A longer cycle, and a subgraph below it
        let more: Vec<String> = (0..3)
            .map(|i| db.add_subgraph(format!("T{i}"), vec![]))
            .collect();
        db.set_subgraph_parent(&more[0], &more[1]);
        db.set_subgraph_parent(&more[1], &more[0]);
        db.set_subgraph_parent(&more[2], &more[0]);
        let ids: Vec<String> = ids.into_iter().chain(more).collect();

        let depths = db.subgraph_depths();
        assert_eq!(depths.len(), ids.len());
        for id in &ids {
            assert_eq!(depths[id.as_str()], db.subgraph_depth(id), "{id}");
        }
        assert_eq!(depths[ids[2].as_str()], 2);
    }

    #[test]
    fn test_subgraph_clear() {
        let mut db = FlowchartDatabase::new();

        db.add_simple_node("A", "A").unwrap();
        db.add_subgraph("Test".to_string(), vec!["A".to_string()]);

        assert_eq!(db.subgraph_count(), 1);

        db.clear();

        assert_eq!(db.subgraph_count(), 0);
        assert_eq!(db.node_count(), 0);

        // Counter should reset, so next subgraph gets id 0 again
        let id = db.add_subgraph("New".to_string(), vec![]);
        assert_eq!(id, "subgraph_0");
    }

    #[test]
    fn test_class_definition() {
        let mut db = FlowchartDatabase::new();

        let style = StyleDefinition::parse("fill:#f9f,stroke:#333");
        db.define_class("highlight", style);

        assert!(db.has_class("highlight"));
        assert!(!db.has_class("unknown"));
        assert_eq!(db.class_count(), 1);

        let retrieved = db.get_class("highlight").unwrap();
        assert!(retrieved.fill.is_some());
    }

    #[test]
    fn test_apply_class_to_node() {
        let mut db = FlowchartDatabase::new();
        db.add_simple_node("A", "Node A").unwrap();

        // Define and apply class
        db.define_class("red", StyleDefinition::parse("fill:#f00"));
        assert!(db.apply_class("A", "red"));

        // Check node has the class
        let node = db.get_node("A").unwrap();
        assert!(node.classes.contains(&"red".to_string()));

        // Applying to non-existent node returns false
        assert!(!db.apply_class("Z", "red"));
    }

    #[test]
    fn test_apply_node_style() {
        let mut db = FlowchartDatabase::new();
        db.add_simple_node("A", "Node A").unwrap();

        let style = StyleDefinition::parse("fill:#0f0,stroke:#333");
        assert!(db.apply_node_style("A", style));

        let node = db.get_node("A").unwrap();
        assert!(node.inline_style.is_some());

        // Non-existent node
        assert!(!db.apply_node_style("Z", StyleDefinition::default()));
    }

    #[test]
    fn test_apply_edge_style() {
        let mut db = FlowchartDatabase::new();
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_edge("A", "B").unwrap();

        let style = StyleDefinition::parse("stroke:#ff0");
        assert!(db.apply_edge_style(0, style));

        let edges: Vec<_> = db.edges().collect();
        assert!(edges[0].style.is_some());

        // Invalid index
        assert!(!db.apply_edge_style(99, StyleDefinition::default()));
    }

    #[test]
    fn test_resolve_node_style() {
        use crate::core::Color;

        let mut db = FlowchartDatabase::new();
        db.add_simple_node("A", "Node A").unwrap();

        // Define two classes
        db.define_class("base", StyleDefinition::parse("fill:#f00,stroke:#000"));
        db.define_class("highlight", StyleDefinition::parse("stroke:#ff0"));

        // Apply both classes
        db.apply_class("A", "base");
        db.apply_class("A", "highlight");

        // Resolve style - highlight should override base's stroke
        let resolved = db.resolve_node_style("A").unwrap();
        assert_eq!(resolved.fill, Some(Color::Hex("#f00".to_string())));
        assert_eq!(resolved.stroke, Some(Color::Hex("#ff0".to_string())));
    }

    #[test]
    fn test_resolve_style_inline_precedence() {
        use crate::core::Color;

        let mut db = FlowchartDatabase::new();
        db.add_simple_node("A", "Node A").unwrap();

        // Class style
        db.define_class("base", StyleDefinition::parse("fill:#f00"));
        db.apply_class("A", "base");

        // Inline style should override class
        db.apply_node_style("A", StyleDefinition::parse("fill:#00f"));

        let resolved = db.resolve_node_style("A").unwrap();
        assert_eq!(resolved.fill, Some(Color::Hex("#00f".to_string())));
    }

    #[test]
    fn test_class_clear() {
        let mut db = FlowchartDatabase::new();
        db.define_class("test", StyleDefinition::parse("fill:#f00"));
        assert_eq!(db.class_count(), 1);

        db.clear();
        assert_eq!(db.class_count(), 0);
    }
}
