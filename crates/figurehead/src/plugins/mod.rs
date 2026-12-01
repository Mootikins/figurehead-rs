//! Plugin implementations for different diagram types
//!
//! This module contains plugins for various Mermaid.js diagram types.
//! Each plugin implements the core traits for its specific diagram type.

pub mod architecture;
pub mod block;
pub mod c4;
pub mod class;
pub mod er;
pub mod flowchart;
pub mod gantt;
pub mod gitgraph;
pub mod info;
pub mod journey;
pub mod kanban;
pub mod mindmap;
pub mod orchestrator;
pub mod packet;
pub mod pie;
pub mod quadrant;
pub mod radar;
pub mod requirement;
pub mod sankey;
pub mod sequence;
pub mod state;
pub mod timeline;
pub mod treemap;
pub mod xychart;

pub use orchestrator::*;

use crate::core::DiagramPipeline;

/// Pipelines of all the diagram types
///
/// Add a new type here. The orchestrator's `all_plugins` constructors and the
/// CLI then use it.
///
/// If two confidence values are equal, the first pipeline wins. Thus the
/// types that can accept text without a header are first.
pub fn default_pipelines() -> Vec<Box<dyn DiagramPipeline>> {
    vec![
        Box::new(class::ClassPipeline),
        Box::new(flowchart::FlowchartPipeline),
        Box::new(gitgraph::GitGraphPipeline),
        Box::new(sequence::SequencePipeline),
        Box::new(state::StatePipeline),
        Box::new(architecture::ArchitecturePipeline),
        Box::new(block::BlockPipeline),
        Box::new(c4::C4Pipeline),
        Box::new(er::ErPipeline),
        Box::new(gantt::GanttPipeline),
        Box::new(radar::RadarPipeline),
        Box::new(sankey::SankeyPipeline),
        Box::new(treemap::TreemapPipeline),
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
