//! Sankey stage assignment
//!
//! Assigns each node to a left-to-right stage (column) using longest-path
//! layering over the flow graph, mirroring d3-sankey's `computeNodeDepths`.
//! Circular links are an error, matching mermaid/d3-sankey behavior.

use super::database::SankeyDiagram;
use anyhow::{bail, Result};
use std::collections::HashMap;
use tracing::{debug, span, Level};

/// Compute the stage (column index) of every node.
///
/// Sources (no incoming links) are stage 0; every other node sits one stage
/// to the right of its furthest predecessor.
pub fn assign_stages(diagram: &SankeyDiagram) -> Result<HashMap<&str, usize>> {
    let layout_span = span!(
        Level::INFO,
        "layout_sankey",
        link_count = diagram.links.len()
    );
    let _enter = layout_span.enter();

    let nodes = diagram.nodes();
    let mut stages: HashMap<&str, usize> = nodes.iter().map(|&n| (n, 0)).collect();
    let mut indegree: HashMap<&str, usize> = HashMap::new();
    let mut targets: HashMap<&str, Vec<&str>> = HashMap::new();
    for link in &diagram.links {
        *indegree.entry(link.target.as_str()).or_default() += 1;
        targets
            .entry(link.source.as_str())
            .or_default()
            .push(link.target.as_str());
    }

    // Kahn's algorithm with longest-path relaxation
    let mut queue: Vec<&str> = nodes
        .iter()
        .copied()
        .filter(|n| !indegree.contains_key(n))
        .collect();
    let mut processed = 0usize;
    while let Some(node) = queue.pop() {
        processed += 1;
        let stage = stages[node];
        for &target in targets.get(node).into_iter().flatten() {
            let entry = stages.get_mut(target).expect("target is a known node");
            *entry = (*entry).max(stage + 1);
            let deg = indegree.get_mut(target).expect("target has indegree");
            *deg -= 1;
            if *deg == 0 {
                queue.push(target);
            }
        }
    }

    if processed < nodes.len() {
        bail!("circular link detected: sankey diagrams must not contain cycles");
    }

    debug!(
        node_count = nodes.len(),
        max_stage = stages.values().max().copied().unwrap_or(0),
        "Sankey stage assignment completed"
    );
    Ok(stages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_chain() {
        let mut d = SankeyDiagram::new();
        d.add_link("A".into(), "B".into(), 1.0);
        d.add_link("B".into(), "C".into(), 1.0);
        let stages = assign_stages(&d).unwrap();
        assert_eq!(stages["A"], 0);
        assert_eq!(stages["B"], 1);
        assert_eq!(stages["C"], 2);
    }

    #[test]
    fn longest_path_wins() {
        let mut d = SankeyDiagram::new();
        d.add_link("A".into(), "C".into(), 1.0);
        d.add_link("A".into(), "B".into(), 1.0);
        d.add_link("B".into(), "C".into(), 1.0);
        let stages = assign_stages(&d).unwrap();
        assert_eq!(stages["C"], 2);
    }

    #[test]
    fn cycle_is_error() {
        let mut d = SankeyDiagram::new();
        d.add_link("A".into(), "B".into(), 1.0);
        d.add_link("B".into(), "A".into(), 1.0);
        assert!(assign_stages(&d).is_err());
    }

    #[test]
    fn empty_diagram_ok() {
        let d = SankeyDiagram::new();
        assert!(assign_stages(&d).unwrap().is_empty());
    }
}
