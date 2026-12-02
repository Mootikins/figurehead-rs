//! Block diagram plugin
//!
//! Implements the mermaid `block` / `block-beta` diagram type as a
//! [`DiagramPipeline`]. Block diagrams give the author full control of a
//! CSS-grid-like layout:
//!
//! ```text
//! block-beta
//!   columns 3
//!   a["A label"] b:2
//!   block:group
//!     c d
//!   end
//!   space e
//!   a --> e
//! ```
//!
//! Rendered as a fixed cell grid per `columns`, each block a box spanning its
//! width, nested blocks as boxes-within-boxes, block arrows as fat line
//! arrows, and edges overlaid between block borders.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{ArrowDir, ArrowHead, Block, BlockDiagram, BlockEdge, BlockShape};
pub use layout::{BlockLayout, BlockLayoutEngine, PlacedBlock};
pub use parser::BlockParser;
pub use renderer::BlockRenderer;

use crate::core::{header_confidence, Diagnostics, DiagramPipeline, RenderConfig};
use crate::plugins::pie::first_content_word;
use anyhow::Result;

/// Pipeline for the `block` diagram type
pub struct BlockPipeline;

impl DiagramPipeline for BlockPipeline {
    fn name(&self) -> &'static str {
        "block"
    }

    fn description(&self) -> &'static str {
        "Block diagrams (block-beta)"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["block", "block-beta"]
    }

    fn confidence(&self, input: &str) -> f64 {
        header_confidence(&first_content_word(input), self.headers())
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let diagram = BlockParser::new().parse(input, diagnostics)?;
        let layout = BlockLayoutEngine::new().layout(&diagram);
        Ok(BlockRenderer::new(*config).render(&diagram, &layout, diagnostics))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_block_header() {
        assert!(BlockPipeline.confidence("block\n  a b c") > 0.5);
        assert!(BlockPipeline.confidence("block-beta\n  a") > 0.5);
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(BlockPipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(BlockPipeline.confidence("blockchain\n"), 0.0);
    }

    #[test]
    fn detects_through_frontmatter_and_comments() {
        assert!(BlockPipeline.confidence("---\ntitle: x\n---\n%% hi\nblock\n a") > 0.5);
    }

    #[test]
    fn full_pipeline() {
        let out = BlockPipeline
            .render(
                "block\n  columns 2\n  a b c\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains(" a "));
        assert!(out.contains(" c "));
    }

    #[test]
    fn empty_input_is_error() {
        assert!(BlockPipeline
            .render("", &RenderConfig::default(), &mut Diagnostics::default())
            .is_err());
    }
}
