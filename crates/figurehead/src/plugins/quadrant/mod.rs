//! Quadrant diagram plugin
//!
//! Implements the mermaid `quadrantChart` diagram type as a [`DiagramPipeline`].
//!
//! Supported syntax:
//! - `title <text>`
//! - `x-axis <left> [--> <right>]`
//! - `y-axis <bottom> [--> <top>]`
//! - `quadrant-1 .. quadrant-4 <text>` (1 = TR, 2 = TL, 3 = BL, 4 = BR)
//! - Points `Name[:::class]: [x, y]` with x, y in [0, 1] and optional
//!   trailing style properties (`radius`, `color`, `stroke-color`,
//!   `stroke-width`) — styling is parsed and ignored
//! - `classDef`, `accTitle`, `accDescr` — parsed and ignored

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{QuadrantDatabase, QuadrantPoint};
pub use layout::{layout, PlacedLabel, PlacedPoint, QuadrantLayoutResult};
pub use parser::QuadrantParser;
pub use renderer::QuadrantRenderer;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `quadrantChart` diagram type
pub struct QuadrantPipeline;

const KEYWORDS: &[&str] = &["quadrantChart"];

impl DiagramPipeline for QuadrantPipeline {
    fn name(&self) -> &'static str {
        "quadrant"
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
        let process_span = span!(Level::INFO, "process_quadrant", input_len = input.len());
        let _enter = process_span.enter();
        info!("Processing quadrant chart");

        let db = QuadrantParser::new().parse(input)?;
        let layout_result = layout::layout(&db);
        let output = QuadrantRenderer::new(*config).render(&db, &layout_result);

        info!("Quadrant chart processing completed");
        Ok(output)
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn test_confidence_detects_header() {
        let pipeline = QuadrantPipeline;
        assert!(pipeline.confidence("quadrantChart\n title Hi") > 0.5);
        assert!(pipeline.confidence("%% comment\nquadrantChart") > 0.5);
        assert_eq!(pipeline.confidence("pie\n a: 1"), 0.0);
        assert_eq!(pipeline.confidence(""), 0.0);
    }

    #[test]
    fn test_full_pipeline() {
        let pipeline = QuadrantPipeline;
        let input = "quadrantChart\n title T\n x-axis A --> B\n P: [0.5, 0.5]";
        let output = pipeline.process(input, &RenderConfig::default()).unwrap();
        assert!(output.contains('T'));
        assert!(output.contains('●'));
    }

    #[test]
    fn test_invalid_input_errors() {
        let pipeline = QuadrantPipeline;
        assert!(pipeline
            .process("quadrantChart\n garbage line", &RenderConfig::default())
            .is_err());
    }
}
