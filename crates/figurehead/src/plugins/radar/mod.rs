//! Radar diagram plugin
//!
//! Implements the mermaid `radar-beta` diagram type as a [`DiagramPipeline`].
//!
//! Syntax:
//!
//! ```text
//! radar-beta
//!   title My Chart
//!   axis a["Axis A"], b["Axis B"]
//!   curve c1["Curve 1"]{1, 2}
//!   curve c2{a: 3, b: 4}
//!   max 5
//! ```
//!
//! A polar plot fights the character grid, so the renderer emits a
//! table-style profile: one row per axis with per-curve value bars (small
//! multiples), a legend header row, and a scale footer.

mod database;
mod parser;
mod renderer;

pub use database::{RadarAxis, RadarChart, RadarCurve};
pub use parser::RadarParser;
pub use renderer::RadarRenderer;

use crate::core::{header_confidence, DiagramPipeline, RenderConfig};
use crate::plugins::pie::first_content_word;
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `radar` diagram type
pub struct RadarPipeline;

impl DiagramPipeline for RadarPipeline {
    fn name(&self) -> &'static str {
        "radar"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["radar", "radar-beta"]
    }

    fn confidence(&self, input: &str) -> f64 {
        let word = first_content_word(input);
        header_confidence(word.trim_end_matches(':'), self.headers())
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_radar", input_len = input.len());
        let _enter = process_span.enter();

        let chart = RadarParser::new().parse(input)?;
        let output = RadarRenderer::new(*config).render(&chart);
        info!(output_len = output.len(), "Radar pipeline completed");
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_radar_headers() {
        assert!(RadarPipeline.confidence("radar-beta\naxis a\n") > 0.5);
        assert!(RadarPipeline.confidence("radar\naxis a\n") > 0.5);
        assert!(RadarPipeline.confidence("radar-beta:\naxis a\n") > 0.5);
        assert!(RadarPipeline.confidence("---\ntitle: x\n---\nradar-beta\n") > 0.5);
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(RadarPipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(RadarPipeline.confidence("radarChart\n"), 0.0);
    }

    #[test]
    fn full_pipeline() {
        let out = RadarPipeline
            .process(
                "radar-beta\n  title Grades\n  axis m[\"Math\"], s[\"Science\"]\n  curve a[\"Alice\"]{85, 90}\n  max 100\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains("Grades"));
        assert!(out.contains("Math"));
        assert!(out.contains("Alice"));
        assert!(out.contains("85"));
    }
}
