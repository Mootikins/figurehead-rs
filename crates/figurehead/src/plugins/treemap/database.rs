//! Treemap database: builds the node hierarchy from parsed rows
//!
//! Mirrors mermaid's `buildHierarchy` (`diagrams/treemap/utils.ts`): rows are
//! attached with an indent stack; a row's parent is the nearest earlier
//! *section* row with a strictly smaller indent level. Leaves never become
//! parents. Multiple root nodes are allowed.

use super::parser::TreemapRow;
use thiserror::Error;

/// Errors raised while building the treemap tree
#[derive(Debug, Error)]
pub enum TreemapError {
    /// The diagram contains no nodes at all
    #[error("treemap diagram contains no nodes")]
    Empty,
}

/// A single node in the treemap tree
#[derive(Debug, Clone)]
pub struct TreemapNode {
    /// Display name
    pub name: String,
    /// Explicit leaf value (sections have `None`)
    pub value: Option<f64>,
    /// Whether the row was a leaf (`"name": value`)
    pub is_leaf: bool,
    /// Indices of child nodes in insertion order
    pub children: Vec<usize>,
}

/// Arena-backed treemap forest
#[derive(Debug, Default)]
pub struct TreemapDatabase {
    nodes: Vec<TreemapNode>,
    roots: Vec<usize>,
    /// Diagram title, if any
    pub title: Option<String>,
}

impl TreemapDatabase {
    /// Build the tree from parsed rows
    pub fn from_rows(rows: &[TreemapRow]) -> Result<Self, TreemapError> {
        if rows.is_empty() {
            return Err(TreemapError::Empty);
        }
        let mut db = Self::default();
        // Stack of (node index, indent level); sections only.
        let mut stack: Vec<(usize, usize)> = Vec::new();

        for row in rows {
            let is_leaf = row.value.is_some();
            let index = db.nodes.len();
            db.nodes.push(TreemapNode {
                name: row.name.clone(),
                value: row.value,
                is_leaf,
                children: Vec::new(),
            });

            while stack.last().is_some_and(|&(_, level)| level >= row.indent) {
                stack.pop();
            }
            match stack.last() {
                None => db.roots.push(index),
                Some(&(parent, _)) => db.nodes[parent].children.push(index),
            }
            if !is_leaf {
                stack.push((index, row.indent));
            }
        }
        Ok(db)
    }

    /// All nodes in insertion order
    pub fn nodes(&self) -> &[TreemapNode] {
        &self.nodes
    }

    /// Root node indices (multiple roots are allowed)
    pub fn roots(&self) -> &[usize] {
        &self.roots
    }

    /// Node by arena index
    pub fn node(&self, index: usize) -> &TreemapNode {
        &self.nodes[index]
    }

    /// Effective value of a node: explicit value for leaves, sum of
    /// children's effective values for sections (d3 `sum()` semantics).
    pub fn effective_value(&self, index: usize) -> f64 {
        let node = &self.nodes[index];
        if node.children.is_empty() {
            node.value.unwrap_or(0.0).max(0.0)
        } else {
            node.children.iter().map(|&c| self.effective_value(c)).sum()
        }
    }

    /// Number of leaf nodes in the whole forest
    pub fn leaf_count(&self) -> usize {
        self.nodes.iter().filter(|n| n.children.is_empty()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(indent: usize, name: &str, value: Option<f64>) -> TreemapRow {
        TreemapRow {
            indent,
            name: name.to_string(),
            value,
        }
    }

    #[test]
    fn builds_two_root_sections() {
        let db = TreemapDatabase::from_rows(&[
            row(0, "A", None),
            row(4, "A1", Some(10.0)),
            row(0, "B", None),
            row(4, "B1", Some(15.0)),
        ])
        .unwrap();
        assert_eq!(db.roots(), &[0, 2]);
        assert_eq!(db.node(0).children, vec![1]);
        assert_eq!(db.node(2).children, vec![3]);
    }

    #[test]
    fn nested_sections() {
        let db = TreemapDatabase::from_rows(&[
            row(0, "Products", None),
            row(4, "Electronics", None),
            row(8, "Phones", Some(50.0)),
            row(8, "Computers", Some(30.0)),
            row(4, "Clothing", None),
            row(8, "Men's", Some(40.0)),
        ])
        .unwrap();
        assert_eq!(db.node(0).children, vec![1, 4]);
        assert_eq!(db.node(1).children, vec![2, 3]);
        assert_eq!(db.effective_value(0), 120.0);
        assert_eq!(db.effective_value(1), 80.0);
    }

    #[test]
    fn leaves_are_never_parents() {
        // Deeper row after a leaf attaches to the leaf's section parent.
        let db = TreemapDatabase::from_rows(&[
            row(0, "S", None),
            row(4, "L1", Some(1.0)),
            row(8, "L2", Some(2.0)),
        ])
        .unwrap();
        assert_eq!(db.node(0).children, vec![1, 2]);
    }

    #[test]
    fn empty_is_error() {
        assert!(matches!(
            TreemapDatabase::from_rows(&[]),
            Err(TreemapError::Empty)
        ));
    }

    #[test]
    fn section_without_leaves_has_zero_value() {
        let db = TreemapDatabase::from_rows(&[row(0, "S", None)]).unwrap();
        assert_eq!(db.effective_value(0), 0.0);
        assert_eq!(db.leaf_count(), 1);
    }
}
