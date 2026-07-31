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

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `journey` diagram type
pub struct JourneyPipeline;

const KEYWORDS: &[&str] = &["journey"];

impl DiagramPipeline for JourneyPipeline {
    fn name(&self) -> &'static str {
        "journey"
    }

    fn confidence(&self, input: &str) -> f64 {
        let first_line = input
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with("%%"));
        match first_line {
            Some(line) => {
                let header = line.split_whitespace().next().unwrap_or("");
                if KEYWORDS.contains(&header) {
                    0.9
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_journey", input_len = input.len());
        let _enter = process_span.enter();

        let db = parse_journey(input)?;
        let output = JourneyRenderer::new(config.style).render(&db)?;
        info!(output_len = output.len(), "journey pipeline completed");
        Ok(output)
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
            .process(
                "journey\ntitle T\nsection S\nTask: 3: Me\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains("Task"));
        assert!(out.contains("3/5 :-|"));
    }
}
