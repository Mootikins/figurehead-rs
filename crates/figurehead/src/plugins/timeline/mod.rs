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

use crate::core::{
    first_word, header_confidence, Diagnostics, DiagramPipeline, RenderConfig, Source,
};
use anyhow::Result;

/// Pipeline for the `timeline` diagram type
pub struct TimelinePipeline;

impl DiagramPipeline for TimelinePipeline {
    fn name(&self) -> &'static str {
        "timeline"
    }

    fn description(&self) -> &'static str {
        "Timelines"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["timeline"]
    }

    fn confidence(&self, input: &str) -> f64 {
        let source = Source::new(input);
        let line = parser::content_lines(&source)
            .next()
            .map_or("", |line| line.text);
        header_confidence(&first_word(line).to_ascii_lowercase(), self.headers())
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let diagram = TimelineParser::new().parse(input, diagnostics)?;
        let layout = TimelineLayoutAlgorithm::new()
            .with_max_width(config.max_width)
            .layout(&diagram);
        Ok(TimelineRenderer::with_config(*config).render(&layout))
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
            .render(
                "timeline\n title T\n 2002 : LinkedIn\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(output.contains("2002"));
        assert!(output.contains("LinkedIn"));
        assert!(output.contains('T'));
    }
}
