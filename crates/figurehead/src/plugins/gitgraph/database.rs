//! Git graph database implementation
//!
//! Stores commits, branches, and their relationships.

use crate::core::{Database, Direction, EdgeData, NodeData, NodeShape};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use tracing::debug;

/// Visual/semantic type of a commit, mirroring mermaid's commitType
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommitType {
    #[default]
    Normal,
    Reverse,
    Highlight,
    Merge,
    CherryPick,
}

/// Per-commit metadata beyond the core NodeData
#[derive(Debug, Clone, Default)]
pub struct CommitMeta {
    pub commit_type: CommitType,
    pub tags: Vec<String>,
    pub message: Option<String>,
    pub branch: Option<String>,
}

/// Topological role of a parent edge, mirroring how mermaid draws it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgeKind {
    /// First-parent edge: same-lane continuation or a branch-creation fork
    #[default]
    Parent,
    /// Second-parent edge of a merge commit (joins back into the target lane)
    Merge,
    /// Edge from a cherry-picked source commit to the new commit
    CherryPick,
}

/// A branch declared with a `branch` statement (main is tracked separately)
#[derive(Debug, Clone)]
pub struct BranchInfo {
    pub name: String,
    /// Explicit `order:` attribute, if given
    pub order: Option<f64>,
}

/// Git graph database
#[derive(Debug)]
pub struct GitGraphDatabase {
    nodes: HashMap<String, NodeData>,
    edges: Vec<EdgeData>,
    direction: Direction,
    /// Commit ids in the order they were added (statement order = time order)
    insertion_order: Vec<String>,
    commit_meta: HashMap<String, CommitMeta>,
    edge_kinds: HashMap<(String, String), EdgeKind>,
    /// Branches declared via `branch` statements, in creation order
    branches: Vec<BranchInfo>,
    main_branch: String,
    /// mermaid `mainBranchOrder` (default 0)
    main_branch_order: f64,
    title: Option<String>,
    show_commit_label: bool,
    show_branches: bool,
}

impl GitGraphDatabase {
    pub fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            edges: Vec::new(),
            // Mermaid's default gitGraph orientation is LR
            direction: Direction::LeftRight,
            insertion_order: Vec::new(),
            commit_meta: HashMap::new(),
            edge_kinds: HashMap::new(),
            branches: Vec::new(),
            main_branch: "main".to_string(),
            main_branch_order: 0.0,
            title: None,
            show_commit_label: true,
            show_branches: true,
        }
    }

    pub fn with_direction(direction: Direction) -> Self {
        let mut db = Self::new();
        db.direction = direction;
        db
    }

    pub fn add_commit(
        &mut self,
        id: impl Into<String>,
        message: Option<impl Into<String>>,
    ) -> Result<()> {
        let id = id.into();
        let label = message.map(|m| m.into()).unwrap_or_else(|| id.clone());

        if self.nodes.contains_key(&id) {
            return Ok(()); // Already exists
        }

        let node = NodeData::with_shape(&id, &label, NodeShape::Circle);
        self.insertion_order.push(id.clone());
        self.nodes.insert(id.clone(), node);
        debug!(commit_id = %id, "Added commit to database");
        Ok(())
    }

    pub fn add_parent_edge(
        &mut self,
        child: impl Into<String>,
        parent: impl Into<String>,
    ) -> Result<()> {
        let child = child.into();
        let parent = parent.into();

        // Ensure both commits exist
        if !self.nodes.contains_key(&child) {
            self.add_commit(&child, None::<String>)?;
        }
        if !self.nodes.contains_key(&parent) {
            self.add_commit(&parent, None::<String>)?;
        }

        let edge = EdgeData::new(&child, &parent);
        self.edges.push(edge);
        Ok(())
    }

    /// Replace a commit that has the same ID, as Mermaid does for a repeated
    /// commit ID: the commit moves to the last position, and it loses its
    /// parent edges. The edges to its children stay.
    pub fn replace_commit(&mut self, node: NodeData) {
        let id = node.id.clone();
        self.insertion_order.retain(|other| *other != id);
        self.insertion_order.push(id.clone());
        self.edges.retain(|edge| edge.to != id);
        self.edge_kinds.retain(|(_, to), _| *to != id);
        self.commit_meta.remove(&id);
        self.nodes.insert(id, node);
    }

    /// Attach commit metadata (type, tags, message, branch) to a commit
    pub fn set_commit_meta(&mut self, id: impl Into<String>, meta: CommitMeta) {
        self.commit_meta.insert(id.into(), meta);
    }

    /// Record the topological role of a parent edge (fork vs merge vs pick)
    pub fn set_edge_kind(
        &mut self,
        from: impl Into<String>,
        to: impl Into<String>,
        kind: EdgeKind,
    ) {
        self.edge_kinds.insert((from.into(), to.into()), kind);
    }

    /// The topological role of a parent edge (defaults to first-parent)
    pub fn edge_kind(&self, from: &str, to: &str) -> EdgeKind {
        self.edge_kinds
            .get(&(from.to_string(), to.to_string()))
            .copied()
            .unwrap_or_default()
    }

    /// Register a branch declared via a `branch` statement
    pub fn register_branch(&mut self, name: impl Into<String>, order: Option<f64>) {
        let name = name.into();
        if name != self.main_branch && !self.branches.iter().any(|b| b.name == name) {
            self.branches.push(BranchInfo { name, order });
        }
    }

    /// Name of the main branch (mermaid `mainBranchName`, default "main")
    pub fn main_branch(&self) -> &str {
        &self.main_branch
    }

    pub fn set_main_branch(&mut self, name: impl Into<String>) {
        self.main_branch = name.into();
    }

    pub fn set_main_branch_order(&mut self, order: f64) {
        self.main_branch_order = order;
    }

    /// Whether branch name labels are rendered (mermaid `showBranches`)
    pub fn show_branches(&self) -> bool {
        self.show_branches
    }

    pub fn set_show_branches(&mut self, show: bool) {
        self.show_branches = show;
    }

    /// The branch a commit belongs to (falls back to the main branch for
    /// commits added without metadata, e.g. hand-built databases)
    pub fn branch_of(&self, id: &str) -> &str {
        self.commit_meta
            .get(id)
            .and_then(|m| m.branch.as_deref())
            .unwrap_or(&self.main_branch)
    }

    /// Branch names in lane order, replicating mermaid's
    /// `getBranchesAsObjArray`: every branch without an explicit `order:`
    /// gets the fractional order `0.<creation index>` (main is index 0 and
    /// uses `mainBranchOrder`, default 0), then a stable sort by order.
    pub fn lane_order(&self) -> Vec<String> {
        let mut lanes: Vec<(String, f64)> = Vec::with_capacity(self.branches.len() + 1);
        lanes.push((self.main_branch.clone(), self.main_branch_order));
        for (i, branch) in self.branches.iter().enumerate() {
            let effective = branch.order.unwrap_or_else(|| {
                // parseFloat(`0.${i}`) with i counted across the branch map
                format!("0.{}", i + 1).parse::<f64>().unwrap_or(0.0)
            });
            lanes.push((branch.name.clone(), effective));
        }
        lanes.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        lanes.into_iter().map(|(name, _)| name).collect()
    }

    /// Commit ids in statement (sequence) order
    pub fn commit_sequence(&self) -> &[String] {
        &self.insertion_order
    }

    /// Metadata for a commit, if any was recorded
    pub fn commit_meta(&self, id: &str) -> Option<&CommitMeta> {
        self.commit_meta.get(id)
    }

    /// Diagram title from frontmatter, if any
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn set_title(&mut self, title: Option<String>) {
        self.title = title;
    }

    /// Whether commit id labels should be rendered (mermaid showCommitLabel)
    pub fn show_commit_label(&self) -> bool {
        self.show_commit_label
    }

    pub fn set_show_commit_label(&mut self, show: bool) {
        self.show_commit_label = show;
    }

    /// The full text drawn beside a commit: its label (unless suppressed by
    /// showCommitLabel) followed by any tags as `[tag]`
    pub fn display_label(&self, id: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.show_commit_label {
            if let Some(node) = self.nodes.get(id) {
                if !node.label.is_empty() {
                    parts.push(node.label.clone());
                }
            }
        }
        if let Some(meta) = self.commit_meta.get(id) {
            for tag in meta.tags.iter().filter(|t| !t.is_empty()) {
                parts.push(format!("[{}]", tag));
            }
        }
        parts.join(" ")
    }
}

impl Default for GitGraphDatabase {
    fn default() -> Self {
        Self::new()
    }
}

impl Database for GitGraphDatabase {
    type Node = NodeData;
    type Edge = EdgeData;

    fn add_node(&mut self, node: NodeData) -> Result<()> {
        let id = node.id.clone();
        if !self.nodes.contains_key(&id) {
            self.insertion_order.push(id.clone());
        }
        self.nodes.insert(id, node);
        Ok(())
    }

    fn add_edge(&mut self, edge: EdgeData) -> Result<()> {
        // Ensure both nodes exist
        if !self.nodes.contains_key(&edge.from) {
            return Err(anyhow::anyhow!("Node '{}' not found", edge.from));
        }
        if !self.nodes.contains_key(&edge.to) {
            return Err(anyhow::anyhow!("Node '{}' not found", edge.to));
        }

        self.edges.push(edge);
        Ok(())
    }

    fn get_node(&self, id: &str) -> Option<&NodeData> {
        self.nodes.get(id)
    }

    fn node_count(&self) -> usize {
        self.nodes.len()
    }

    fn edge_count(&self) -> usize {
        self.edges.len()
    }

    fn nodes(&self) -> impl Iterator<Item = &NodeData> {
        self.insertion_order
            .iter()
            .filter_map(|id| self.nodes.get(id))
    }

    fn edges(&self) -> impl Iterator<Item = &EdgeData> {
        self.edges.iter()
    }

    fn clear(&mut self) {
        self.nodes.clear();
        self.edges.clear();
        self.insertion_order.clear();
        self.commit_meta.clear();
        self.edge_kinds.clear();
        self.branches.clear();
        self.main_branch = "main".to_string();
        self.main_branch_order = 0.0;
        self.title = None;
        self.show_commit_label = true;
        self.show_branches = true;
    }
}

impl GitGraphDatabase {
    pub fn has_node(&self, id: &str) -> bool {
        self.nodes.contains_key(id)
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
    }

    pub fn source_nodes(&self) -> Vec<&str> {
        let targets: HashSet<&str> = self.edges.iter().map(|e| e.to.as_str()).collect();
        self.insertion_order
            .iter()
            .filter(|id| !targets.contains(id.as_str()))
            .map(|s| s.as_str())
            .collect()
    }

    pub fn sink_nodes(&self) -> Vec<&str> {
        let sources: HashSet<&str> = self.edges.iter().map(|e| e.from.as_str()).collect();
        self.insertion_order
            .iter()
            .filter(|id| !sources.contains(id.as_str()))
            .map(|s| s.as_str())
            .collect()
    }

    pub fn predecessors(&self, id: &str) -> Vec<&str> {
        self.edges
            .iter()
            .filter(|e| e.to == id)
            .map(|e| e.from.as_str())
            .collect()
    }

    pub fn successors(&self, id: &str) -> Vec<&str> {
        self.edges
            .iter()
            .filter(|e| e.from == id)
            .map(|e| e.to.as_str())
            .collect()
    }

    pub fn in_degree(&self, id: &str) -> usize {
        self.edges.iter().filter(|e| e.to == id).count()
    }

    pub fn out_degree(&self, id: &str) -> usize {
        self.edges.iter().filter(|e| e.from == id).count()
    }

    /// Index of a commit in statement order (used for deterministic layout)
    fn insertion_index(&self, id: &str) -> usize {
        self.insertion_order
            .iter()
            .position(|n| n == id)
            .unwrap_or(usize::MAX)
    }

    /// Topological sort in chronological order (oldest first).
    ///
    /// Ties are broken by statement order, so commits appear in the order the
    /// diagram declared them (mermaid's temporal placement), not
    /// alphabetically by id.
    pub fn topological_sort(&self) -> Vec<&str> {
        let mut in_degree: HashMap<&str, usize> = HashMap::new();
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();

        for node_id in self.nodes.keys() {
            in_degree.insert(node_id.as_str(), 0);
            adjacency.insert(node_id.as_str(), Vec::new());
        }

        for edge in &self.edges {
            *in_degree.get_mut(edge.to.as_str()).unwrap() += 1;
            adjacency
                .get_mut(edge.from.as_str())
                .unwrap()
                .push(edge.to.as_str());
        }

        // Ready queue ordered by insertion (statement) order
        let mut queue: Vec<&str> = in_degree
            .iter()
            .filter(|(_, &degree)| degree == 0)
            .map(|(&id, _)| id)
            .collect();
        queue.sort_by_key(|id| std::cmp::Reverse(self.insertion_index(id)));

        let mut result = Vec::new();

        while let Some(node_id) = queue.pop() {
            result.push(node_id);

            if let Some(neighbors) = adjacency.get(node_id) {
                for &neighbor in neighbors {
                    let degree = in_degree.get_mut(neighbor).unwrap();
                    *degree -= 1;
                    if *degree == 0 {
                        queue.push(neighbor);
                        queue.sort_by_key(|id| std::cmp::Reverse(self.insertion_index(id)));
                    }
                }
            }
        }

        // Add any remaining nodes (cycles) in insertion order for determinism
        let mut remaining: Vec<&str> = self
            .nodes
            .keys()
            .map(|s| s.as_str())
            .filter(|id| !result.contains(id))
            .collect();
        remaining.sort_by_key(|id| self.insertion_index(id));
        result.extend(remaining);

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_add_commit() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("c1", Some("Initial commit")).unwrap();
        assert_eq!(db.node_count(), 1);
        assert!(db.has_node("c1"));
    }

    #[test]
    fn test_add_parent_edge() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("c1", None::<String>).unwrap();
        db.add_commit("c2", None::<String>).unwrap();
        db.add_parent_edge("c2", "c1").unwrap();
        assert_eq!(db.edge_count(), 1);
    }

    #[test]
    fn test_default_direction_is_lr() {
        // Mermaid's default gitGraph orientation is LR
        assert_eq!(GitGraphDatabase::new().direction(), Direction::LeftRight);
    }

    #[test]
    fn test_node_lists_use_insertion_order() {
        let mut db = GitGraphDatabase::new();
        let ids: Vec<String> = (0..16).map(|i| format!("c{i}")).collect();
        for id in &ids {
            db.add_commit(id.as_str(), None::<&str>).unwrap();
        }

        let nodes: Vec<&str> = db.nodes().map(|n| n.id.as_str()).collect();
        assert_eq!(nodes, ids);
        assert_eq!(db.source_nodes(), ids);
        assert_eq!(db.sink_nodes(), ids);
    }

    #[test]
    fn test_topological_sort_uses_insertion_order() {
        let mut db = GitGraphDatabase::new();
        // Deliberately non-alphabetical insertion order
        db.add_commit("zeta", None::<String>).unwrap();
        db.add_commit("alpha", None::<String>).unwrap();
        db.add_commit("mid", None::<String>).unwrap();
        db.add_parent_edge("zeta", "alpha").unwrap();
        db.add_parent_edge("alpha", "mid").unwrap();

        assert_eq!(db.topological_sort(), vec!["zeta", "alpha", "mid"]);
    }

    #[test]
    fn test_lane_order_creation_order_by_default() {
        let mut db = GitGraphDatabase::new();
        db.register_branch("develop", None);
        db.register_branch("release", None);
        assert_eq!(db.lane_order(), vec!["main", "develop", "release"]);
    }

    #[test]
    fn test_lane_order_explicit_orders_sort_after_fractions() {
        // mermaid: unordered branches get 0.<index>, explicit orders are
        // whole numbers, so unordered branches come first (after main)
        let mut db = GitGraphDatabase::new();
        db.register_branch("test1", Some(3.0));
        db.register_branch("test2", None);
        db.register_branch("test3", Some(1.0));
        db.register_branch("test4", None);
        assert_eq!(
            db.lane_order(),
            vec!["main", "test2", "test4", "test3", "test1"]
        );
    }

    #[test]
    fn test_lane_order_main_branch_order() {
        let mut db = GitGraphDatabase::new();
        db.set_main_branch_order(2.0);
        db.register_branch("develop", None);
        assert_eq!(db.lane_order(), vec!["develop", "main"]);
    }

    #[test]
    fn test_branch_of_falls_back_to_main() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("c1", None::<String>).unwrap();
        assert_eq!(db.branch_of("c1"), "main");
        db.set_commit_meta(
            "c1",
            CommitMeta {
                branch: Some("dev".into()),
                ..Default::default()
            },
        );
        assert_eq!(db.branch_of("c1"), "dev");
    }

    #[test]
    fn test_edge_kind_defaults_to_parent() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("a", None::<String>).unwrap();
        db.add_commit("b", None::<String>).unwrap();
        db.add_parent_edge("a", "b").unwrap();
        assert_eq!(db.edge_kind("a", "b"), EdgeKind::Parent);
        db.set_edge_kind("a", "b", EdgeKind::Merge);
        assert_eq!(db.edge_kind("a", "b"), EdgeKind::Merge);
    }

    #[test]
    fn test_display_label_with_tags() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("c1", None::<String>).unwrap();
        db.set_commit_meta(
            "c1",
            CommitMeta {
                tags: vec!["v1.0".into(), "rc1".into()],
                ..Default::default()
            },
        );
        assert_eq!(db.display_label("c1"), "c1 [v1.0] [rc1]");

        db.set_show_commit_label(false);
        assert_eq!(db.display_label("c1"), "[v1.0] [rc1]");
    }
}
