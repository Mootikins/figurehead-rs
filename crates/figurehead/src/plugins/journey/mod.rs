//! Journey diagram plugin
//!
//! Implements the mermaid `journey` (user-journey) diagram type as a
//! [`DiagramPipeline`]. Supports the full journey grammar: `title`,
//! `section` groups, and task lines `Task name: score: Actor1, Actor2`.
//! Accessibility statements (`accTitle`, `accDescr`) are parsed and ignored.

pub mod database;
pub mod parser;
pub mod renderer;

pub use database::{JourneyDatabase, JourneySection, JourneyTask};
pub use parser::{parse_journey, JourneyParseError};
pub use renderer::JourneyRenderer;

use crate::core::{Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `journey` diagram type
pub struct JourneyPipeline;

impl DiagramPipeline for JourneyPipeline {
    fn name(&self) -> &'static str {
        "journey"
    }

    fn description(&self) -> &'static str {
        "User journey diagrams"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["journey"]
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let db = parse_journey(input, diagnostics)?;
        JourneyRenderer::new(config.style).render(&db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_name() {
        assert_eq!(JourneyPipeline.name(), "journey");
    }

    #[test]
    fn full_pipeline_renders() {
        let out = JourneyPipeline
            .render(
                "journey\ntitle T\nsection S\nTask: 3: Me\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains("Task"));
        assert!(out.contains("3/5 :-|"));
    }
}
