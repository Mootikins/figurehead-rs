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

use crate::core::{DiagramPipeline, RenderConfig};
use crate::plugins::pie::first_content_word;
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `sankey` diagram type
pub struct SankeyPipeline;

const KEYWORDS: &[&str] = &["sankey", "sankey-beta"];

impl DiagramPipeline for SankeyPipeline {
    fn name(&self) -> &'static str {
        "sankey"
    }

    fn confidence(&self, input: &str) -> f64 {
        match first_content_word(input) {
            Some(word) if KEYWORDS.contains(&word.as_str()) => 0.9,
            _ => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_sankey", input_len = input.len());
        let _enter = process_span.enter();

        let diagram = SankeyParser::new().parse(input)?;
        let output = SankeyRenderer::new(*config).render(&diagram)?;
        info!(output_len = output.len(), "Sankey pipeline completed");
        Ok(output)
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
            .process(
                "sankey-beta\nBio-conversion,Losses,26.862\nBio-conversion,Solid,280.322\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains("Bio-conversion"));
        assert!(out.contains("280.322"));
        assert!(out.contains("Node totals"));
    }
}
