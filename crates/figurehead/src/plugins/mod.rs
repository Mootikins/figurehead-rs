//! Plugin implementations for different diagram types
//!
//! This module contains plugins for various Mermaid.js diagram types.
//! Each plugin implements the core traits for its specific diagram type.

pub mod class;
pub mod flowchart;
pub mod gitgraph;
pub mod orchestrator;
pub mod sequence;
pub mod state;

pub use class::*;
pub use flowchart::*;
pub use gitgraph::*;
pub use orchestrator::*;
pub use sequence::*;
pub use state::*;

use crate::core::DiagramPipeline;

/// Default set of self-contained diagram pipelines
///
/// Diagram types implemented as [`DiagramPipeline`] register here; the
/// orchestrator's `all_plugins` constructors pick them up automatically.
pub fn default_pipelines() -> Vec<Box<dyn DiagramPipeline>> {
    Vec::new()
}
