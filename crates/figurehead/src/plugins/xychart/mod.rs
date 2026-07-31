//! XyChart diagram plugin
//!
//! Implements the mermaid `xychart` diagram type as a [`DiagramPipeline`]:
//! bar and line charts over a categorical or numeric x axis, rendered as
//! terminal charts with y-axis ticks, bar columns, and line markers.

pub mod database;
pub mod layout;
pub mod parser;
pub mod renderer;

pub use database::{Orientation, Series, SeriesKind, XAxis, XyChartDatabase, YAxis};
pub use parser::{XyChartError, XyChartParser};
pub use renderer::XyChartRenderer;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `xychart` diagram type
pub struct XyChartPipeline;

const KEYWORDS: &[&str] = &["xychart", "xychart-beta"];

impl DiagramPipeline for XyChartPipeline {
    fn name(&self) -> &'static str {
        "xychart"
    }

    fn confidence(&self, input: &str) -> f64 {
        let first_line = input
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with("%%"));
        match first_line {
            Some(line) => {
                let header = line.split_whitespace().next().unwrap_or("");
                if KEYWORDS.contains(&header.to_ascii_lowercase().as_str()) {
                    0.9
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_xychart", input_len = input.len());
        let _enter = process_span.enter();

        let database = XyChartParser::new().parse(input)?;
        let output = XyChartRenderer::new(*config).render(&database);
        info!("xychart pipeline completed");
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confidence_detects_header_variants() {
        assert!(XyChartPipeline.confidence("xychart\n bar [1]") > 0.5);
        assert!(XyChartPipeline.confidence("xychart-beta horizontal\n bar [1]") > 0.5);
        assert!(XyChartPipeline.confidence("  XYCHART\n bar [1]") > 0.5);
        assert_eq!(XyChartPipeline.confidence("flowchart LR\n A-->B"), 0.0);
    }

    #[test]
    fn process_full_pipeline() {
        let out = XyChartPipeline
            .process(
                "xychart\n title \"T\"\n bar [1, 2, 3]",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains('█'));
    }
}
