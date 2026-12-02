//! State diagram plugin
//!
//! Implements state machine visualization with ASCII art.
//!
//! Syntax examples:
//! ```text
//! stateDiagram-v2
//!     [*] --> Idle
//!     Idle --> Processing : start
//!     Processing --> Done : complete
//!     Done --> [*]
//! ```

mod database;
mod detector;
mod layout;
mod parser;
mod renderer;

pub use database::{
    NotePosition, StateDatabase, StateKind, StateNote, END_TERMINAL, START_TERMINAL,
};
pub use detector::StateDetector;
pub use layout::{Orientation, StateLayoutAlgorithm, StateLayoutResult};
pub use parser::StateParser;
pub use renderer::StateRenderer;

use crate::core::{Detector, DiagramPipeline, Parser, RenderConfig};
use anyhow::Result;

/// Pipeline for the state diagram type
pub struct StatePipeline;

impl DiagramPipeline for StatePipeline {
    fn name(&self) -> &'static str {
        "state"
    }

    fn description(&self) -> &'static str {
        "State diagrams with composite states"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["stateDiagram", "stateDiagram-v2"]
    }

    fn confidence(&self, input: &str) -> f64 {
        StateDetector::new().confidence(input)
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let mut database = StateDatabase::new();
        StateParser::new().parse(input, &mut database)?;
        StateRenderer::with_style(config.style).render(&database)
    }
}
