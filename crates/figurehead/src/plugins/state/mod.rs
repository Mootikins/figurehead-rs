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
    NotePosition, StateDatabase, StateKind, StateNote, StateScope, StateScopeMut, END_TERMINAL,
    START_TERMINAL,
};
pub use detector::StateDetector;
pub use parser::StateParser;
pub use renderer::StateRenderer;

use crate::core::{Detector, Diagnostics, DiagramPipeline, Parser, RenderConfig};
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

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let mut database = StateDatabase::new();
        StateParser::new().parse_with(input, &mut database, diagnostics)?;
        let renderer = StateRenderer::with_style(config.style);
        let choice_width = if config.style.is_ascii() { 2 } else { 1 };
        let mut placed = layout::layout(&database, choice_width);
        if let Some(max_w) = config.max_width {
            let horizontal = database
                .direction()
                .is_some_and(|d| d.eq_ignore_ascii_case("LR") || d.eq_ignore_ascii_case("RL"));
            if horizontal && placed.layout.as_ref().is_some_and(|l| l.size.w > max_w) {
                database.set_direction("TB");
                let td = layout::layout(&database, choice_width);
                let narrower = td
                    .layout
                    .as_ref()
                    .zip(placed.layout.as_ref())
                    .is_some_and(|(t, p)| t.size.w < p.size.w);
                if narrower {
                    placed = td;
                }
            }
        }
        renderer.render_placed(placed, &database, diagnostics)
    }
}
