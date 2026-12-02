//! Sankey diagram plugin
//!
//! Implements the mermaid `sankey` diagram type as a [`DiagramPipeline`].
//!
//! Syntax:
//!
//! ```text
//! sankey-beta
//! source,target,value
//! ```
//!
//! The body is RFC4180 CSV with exactly three columns. Proportional ASCII
//! ribbons are infeasible, so the renderer emits a flow table: one
//! `source ══value══▶ target` line per link, grouped by topological stage
//! with value-proportional connector thickness, plus per-node totals.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{SankeyDiagram, SankeyLink};
pub use layout::assign_stages;
pub use parser::SankeyParser;
pub use renderer::SankeyRenderer;

use crate::core::{header_confidence, Diagnostics, DiagramPipeline, RenderConfig};
use crate::plugins::pie::first_content_word;
use anyhow::Result;

/// Pipeline for the `sankey` diagram type
pub struct SankeyPipeline;

impl DiagramPipeline for SankeyPipeline {
    fn name(&self) -> &'static str {
        "sankey"
    }

    fn description(&self) -> &'static str {
        "Sankey flow diagrams"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["sankey", "sankey-beta"]
    }

    fn confidence(&self, input: &str) -> f64 {
        header_confidence(&first_content_word(input), self.headers())
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let diagram = SankeyParser::new().parse(input)?;
        SankeyRenderer::new(*config).render(&diagram)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_sankey_headers() {
        assert!(SankeyPipeline.confidence("sankey-beta\nA,B,1") > 0.5);
        assert!(SankeyPipeline.confidence("sankey\nA,B,1") > 0.5);
        assert!(SankeyPipeline.confidence("---\nconfig: {}\n---\nsankey-beta\n") > 0.5);
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(SankeyPipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(SankeyPipeline.confidence("sankeyChart\n"), 0.0);
    }

    #[test]
    fn full_pipeline() {
        let out = SankeyPipeline
            .render(
                "sankey-beta\nBio-conversion,Losses,26.862\nBio-conversion,Solid,280.322\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains("Bio-conversion"));
        assert!(out.contains("280.322"));
        assert!(out.contains("Node totals"));
    }
}
