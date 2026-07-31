//! Plugin implementations for different diagram types
//!
//! This module contains plugins for various Mermaid.js diagram types.
//! Each plugin implements the core traits for its specific diagram type.

pub mod class;
pub mod er;
pub mod flowchart;
pub mod gitgraph;
pub mod info;
pub mod journey;
pub mod kanban;
pub mod mindmap;
pub mod orchestrator;
pub mod packet;
pub mod pie;
pub mod quadrant;
pub mod requirement;
pub mod sequence;
pub mod state;
pub mod timeline;
pub mod xychart;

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
    vec![
        Box::new(er::ErPipeline),
        Box::new(info::InfoPipeline),
        Box::new(journey::JourneyPipeline),
        Box::new(kanban::KanbanPipeline),
        Box::new(mindmap::MindmapPipeline),
        Box::new(packet::PacketPipeline),
        Box::new(pie::PiePipeline),
        Box::new(quadrant::QuadrantPipeline),
        Box::new(requirement::RequirementPipeline),
        Box::new(timeline::TimelinePipeline),
        Box::new(xychart::XyChartPipeline),
    ]
}
