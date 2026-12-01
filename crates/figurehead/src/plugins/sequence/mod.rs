//! Sequence diagram plugin
//!
//! Implements UML sequence diagram visualization with ASCII art.
//!
//! Syntax examples:
//! ```text
//! sequenceDiagram
//!     Alice->>Bob: Hello
//!     Bob-->>Alice: Hi there
//! ```

mod database;
mod detector;
mod layout;
mod parser;
mod renderer;

pub use database::{
    ArrowHead, ArrowType, BlockKind, LineStyle, Message, Note, NotePosition, Participant,
    ParticipantBox, ParticipantKind, SequenceDatabase, SequenceItem,
};
pub use detector::SequenceDetector;
pub use layout::{SequenceLayoutAlgorithm, SequenceLayoutResult};
pub use parser::SequenceParser;
pub use renderer::SequenceRenderer;

use crate::core::{Detector, Diagram, DiagramPipeline, Parser, RenderConfig};
use anyhow::Result;
use std::sync::Arc;

/// Sequence diagram implementation
pub struct SequenceDiagram;

impl Diagram for SequenceDiagram {
    type Database = SequenceDatabase;
    type Parser = SequenceParser;
    type Renderer = SequenceRenderer;

    fn detector() -> Arc<dyn Detector> {
        Arc::new(SequenceDetector::new())
    }

    fn create_parser() -> Self::Parser {
        SequenceParser::new()
    }

    fn create_database() -> Self::Database {
        SequenceDatabase::new()
    }

    fn create_renderer() -> Self::Renderer {
        SequenceRenderer::new()
    }

    fn name() -> &'static str {
        "sequence"
    }

    fn version() -> &'static str {
        "0.1.0"
    }
}

/// Pipeline for the sequence diagram type
pub struct SequencePipeline;

impl DiagramPipeline for SequencePipeline {
    fn name(&self) -> &'static str {
        "sequence"
    }

    fn description(&self) -> &'static str {
        "Sequence diagrams"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["sequenceDiagram"]
    }

    fn confidence(&self, input: &str) -> f64 {
        SequenceDetector::new().confidence(input)
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let mut database = SequenceDatabase::new();
        SequenceParser::new().parse(input, &mut database)?;
        SequenceRenderer::with_style(config.style).render(&database)
    }
}
