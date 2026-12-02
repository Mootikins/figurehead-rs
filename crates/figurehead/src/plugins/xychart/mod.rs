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

use crate::core::{first_word, header_confidence, Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `xychart` diagram type
pub struct XyChartPipeline;

impl DiagramPipeline for XyChartPipeline {
    fn name(&self) -> &'static str {
        "xychart"
    }

    fn description(&self) -> &'static str {
        "XY charts (bar and line)"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["xychart", "xychart-beta"]
    }

    fn confidence(&self, input: &str) -> f64 {
        header_confidence(&first_word(input).to_ascii_lowercase(), self.headers())
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let database = XyChartParser::new().parse(input)?;
        Ok(XyChartRenderer::new(*config).render(&database))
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
            .render(
                "xychart\n title \"T\"\n bar [1, 2, 3]",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains('█'));
    }
}
