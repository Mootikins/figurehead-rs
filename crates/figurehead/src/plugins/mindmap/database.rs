//! Mindmap database: stores the node tree built from parsed statements
//!
//! Mirrors mermaid's `MindmapDB`: the first node becomes the root (its
//! indentation is remembered as the base level), and every later node is
//! attached to the most recently added node with a strictly smaller level
//! (mermaid's fuzzy-indentation rule).

use super::parser::NodeShape;
use thiserror::Error;

/// Errors raised while building the mindmap tree
#[derive(Debug, Error)]
pub enum MindmapError {
    /// A second node at (or above) the root level was found
    #[error("there can be only one root; no parent could be found for {0:?}")]
    MultipleRoots(String),
    /// The diagram contains no nodes at all
    #[error("mindmap diagram contains no nodes")]
    Empty,
}

/// A single node in the mindmap tree
#[derive(Debug, Clone)]
pub struct MindmapNode {
    /// Node id from the markup (unused for rendering, kept for debugging)
    pub id: String,
    /// Label lines (multi-line via `<br/>` or markdown strings)
    pub label: Vec<String>,
    /// Shape of the node
    pub shape: NodeShape,
    /// Level relative to the root (root = 0)
    pub level: i64,
    /// Indices of child nodes in insertion order
    pub children: Vec<usize>,
}

/// Arena-backed mindmap tree; node 0 is always the root
#[derive(Debug, Default)]
pub struct MindmapDatabase {
    nodes: Vec<MindmapNode>,
    base_level: Option<i64>,
}

impl MindmapDatabase {
    /// Create an empty database
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of nodes in the tree
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Access all nodes
    pub fn nodes(&self) -> &[MindmapNode] {
        &self.nodes
    }

    /// The root node, if any
    pub fn root(&self) -> Option<&MindmapNode> {
        self.nodes.first()
    }

    /// Node by arena index
    pub fn node(&self, index: usize) -> &MindmapNode {
        &self.nodes[index]
    }

    /// Add a node with the given raw indentation, applying mermaid's
    /// base-level normalization and fuzzy parent lookup.
    pub fn add_node(
        &mut self,
        indent: usize,
        id: String,
        label: Vec<String>,
        shape: NodeShape,
    ) -> Result<(), MindmapError> {
        let level = match self.base_level {
            None => {
                self.base_level = Some(indent as i64);
                0
            }
            Some(base) => indent as i64 - base,
        };

        let index = self.nodes.len();
        let display = label.first().cloned().unwrap_or_else(|| id.clone());

        if index == 0 {
            self.nodes.push(MindmapNode {
                id,
                label,
                shape,
                level,
                children: Vec::new(),
            });
            return Ok(());
        }

        // Fuzzy indentation: nearest earlier node with a smaller level.
        let parent = self
            .nodes
            .iter()
            .rposition(|n| n.level < level)
            .ok_or(MindmapError::MultipleRoots(display))?;

        self.nodes.push(MindmapNode {
            id,
            label,
            shape,
            level,
            children: Vec::new(),
        });
        self.nodes[parent].children.push(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(db: &mut MindmapDatabase, indent: usize, id: &str) -> Result<(), MindmapError> {
        db.add_node(
            indent,
            id.to_string(),
            vec![id.to_string()],
            NodeShape::Default,
        )
    }

    #[test]
    fn first_node_becomes_root() {
        let mut db = MindmapDatabase::new();
        add(&mut db, 4, "Root").unwrap();
        assert_eq!(db.root().unwrap().level, 0);
    }

    #[test]
    fn deeper_indent_becomes_child() {
        let mut db = MindmapDatabase::new();
        add(&mut db, 0, "Root").unwrap();
        add(&mut db, 4, "A").unwrap();
        assert_eq!(db.root().unwrap().children, vec![1]);
    }

    #[test]
    fn fuzzy_indent_attaches_to_nearest_shallower() {
        // Root(0) -> A(4) -> B(8), then C(6): parent is A
        let mut db = MindmapDatabase::new();
        add(&mut db, 0, "Root").unwrap();
        add(&mut db, 4, "A").unwrap();
        add(&mut db, 8, "B").unwrap();
        add(&mut db, 6, "C").unwrap();
        assert_eq!(db.node(1).children, vec![2, 3]);
    }

    #[test]
    fn second_root_is_error() {
        let mut db = MindmapDatabase::new();
        add(&mut db, 2, "Root").unwrap();
        assert!(matches!(
            add(&mut db, 2, "Root2"),
            Err(MindmapError::MultipleRoots(_))
        ));
        // Shallower than base is also a root violation
        assert!(matches!(
            add(&mut db, 0, "Root3"),
            Err(MindmapError::MultipleRoots(_))
        ));
    }
}
