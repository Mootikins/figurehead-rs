//! Timeline diagram plugin
//!
//! Implements the mermaid `timeline` diagram type as a [`DiagramPipeline`].
//!
//! Syntax:
//! ```text
//! timeline
//!     title History of Social Media Platform
//!     section Early days
//!     2002 : LinkedIn
//!     2004 : Facebook : Google
//!          : Orkut
//! ```
//!
//! Periods flow left-to-right along a horizontal spine; events stack
//! beneath their period. Section headers span their periods. Wide
//! timelines wrap onto multiple bands.

mod layout;
mod parser;
mod renderer;

pub use layout::{TimelineLayout, TimelineLayoutAlgorithm};
pub use parser::{TimelineDiagram, TimelineParser, TimelinePeriod, TimelineSection};
pub use renderer::TimelineRenderer;

use crate::core::{DiagramPipeline, RenderConfig, Source};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `timeline` diagram type
pub struct TimelinePipeline;

const KEYWORDS: &[&str] = &["timeline"];

impl DiagramPipeline for TimelinePipeline {
    fn name(&self) -> &'static str {
        "timeline"
    }

    fn confidence(&self, input: &str) -> f64 {
        match parser::content_lines(&Source::new(input)).next() {
            Some(line) => {
                let header = line.text.split_whitespace().next().unwrap_or("");
                if KEYWORDS.iter().any(|k| header.eq_ignore_ascii_case(k)) {
                    0.9
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_timeline", input_len = input.len());
        let _enter = process_span.enter();

        let diagram = TimelineParser::new().parse(input)?;
        let layout = TimelineLayoutAlgorithm::new().layout(&diagram);
        let output = TimelineRenderer::with_config(*config).render(&layout);
        info!("Timeline pipeline completed");
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_confidence_detects_timeline() {
        let pipeline = TimelinePipeline;
        assert!(pipeline.confidence("timeline\n 2002 : A\n") > 0.5);
        assert!(pipeline.confidence("  timeline\n") > 0.5);
        assert!(pipeline.confidence("%% comment\ntimeline\n") > 0.5);
        assert!(pipeline.confidence("---\ntitle: x\n---\ntimeline\n") > 0.5);
        assert_eq!(pipeline.confidence("pie\n a: 1\n"), 0.0);
        assert_eq!(pipeline.confidence(""), 0.0);
    }

    #[test]
    fn test_process_full_pipeline() {
        let pipeline = TimelinePipeline;
        let output = pipeline
            .process(
                "timeline\n title T\n 2002 : LinkedIn\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(output.contains("2002"));
        assert!(output.contains("LinkedIn"));
        assert!(output.contains('T'));
    }
}
