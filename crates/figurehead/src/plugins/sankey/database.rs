//! Sankey diagram database
//!
//! Stores the parsed flow links of a sankey diagram. Nodes are implied by
//! their appearance in links, in order of first appearance.

use std::collections::{HashMap, HashSet};

/// A single flow link between two nodes
#[derive(Debug, Clone, PartialEq)]
pub struct SankeyLink {
    /// Source node label
    pub source: String,
    /// Target node label
    pub target: String,
    /// Flow value (non-negative)
    pub value: f64,
}

/// Parsed sankey diagram data
#[derive(Debug, Clone, Default)]
pub struct SankeyDiagram {
    /// Flow links in declaration order
    pub links: Vec<SankeyLink>,
}

impl SankeyDiagram {
    /// Create an empty diagram
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a flow link
    pub fn add_link(&mut self, source: String, target: String, value: f64) {
        self.links.push(SankeyLink {
            source,
            target,
            value,
        });
    }

    /// All node labels in order of first appearance (sources before targets
    /// within each link)
    pub fn nodes(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let mut nodes = Vec::new();
        for link in &self.links {
            for name in [link.source.as_str(), link.target.as_str()] {
                if seen.insert(name) {
                    nodes.push(name);
                }
            }
        }
        nodes
    }

    /// Total incoming flow per node
    pub fn totals_in(&self) -> HashMap<&str, f64> {
        let mut totals: HashMap<&str, f64> = HashMap::new();
        for link in &self.links {
            *totals.entry(link.target.as_str()).or_default() += link.value;
        }
        totals
    }

    /// Total outgoing flow per node
    pub fn totals_out(&self) -> HashMap<&str, f64> {
        let mut totals: HashMap<&str, f64> = HashMap::new();
        for link in &self.links {
            *totals.entry(link.source.as_str()).or_default() += link.value;
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagram() -> SankeyDiagram {
        let mut d = SankeyDiagram::new();
        d.add_link("A".into(), "B".into(), 10.0);
        d.add_link("A".into(), "C".into(), 5.0);
        d.add_link("B".into(), "C".into(), 10.0);
        d
    }

    #[test]
    fn nodes_in_appearance_order() {
        assert_eq!(diagram().nodes(), vec!["A", "B", "C"]);
    }

    #[test]
    fn totals() {
        let d = diagram();
        let inn = d.totals_in();
        let out = d.totals_out();
        assert_eq!(out["A"], 15.0);
        assert_eq!(inn["C"], 15.0);
        assert_eq!(inn.get("A"), None);
    }
}
