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

use crate::core::{Detector, Diagnostics, DiagramPipeline, Parser, RenderConfig};
use anyhow::Result;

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

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let mut database = SequenceDatabase::new();
        SequenceParser::new().parse_with(input, &mut database, diagnostics)?;
        SequenceRenderer::with_style(config.style).render(&database)
    }
}
