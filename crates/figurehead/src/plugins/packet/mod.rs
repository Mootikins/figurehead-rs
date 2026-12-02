//! Packet diagram plugin
//!
//! Implements the mermaid `packet` / `packet-beta` diagram type as a
//! [`DiagramPipeline`].
//!
//! Syntax:
//!
//! ```text
//! packet
//! title <text>
//! start-end: "Field"
//! start: "Field"
//! +bits: "Field"
//! ```
//!
//! Rendered as the classic RFC 791 style packet box diagram: 32 bits per row,
//! a bit ruler, a byte-offset gutter, and fields wrapping across rows.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{PacketDiagram, PacketField, RawField};
pub use layout::{layout as packet_layout, PacketRow, RowSegment, BITS_PER_ROW};
pub use parser::PacketParser;
pub use renderer::PacketRenderer;

use crate::core::{header_confidence, Diagnostics, DiagramPipeline, RenderConfig};
use crate::plugins::pie::first_content_word;
use anyhow::Result;

/// Pipeline for the `packet` diagram type
pub struct PacketPipeline;

impl DiagramPipeline for PacketPipeline {
    fn name(&self) -> &'static str {
        "packet"
    }

    fn description(&self) -> &'static str {
        "Packet diagrams (RFC-style bit layouts)"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["packet", "packet-beta"]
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
        let diagram = PacketParser::new().parse(input)?;
        Ok(PacketRenderer::new(*config).render(&diagram))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_packet_headers() {
        assert!(PacketPipeline.confidence("packet\n0-7: \"A\"") > 0.5);
        assert!(PacketPipeline.confidence("packet-beta\n0-7: \"A\"") > 0.5);
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(PacketPipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(PacketPipeline.confidence("packets\n"), 0.0);
    }

    #[test]
    fn full_pipeline() {
        let out = PacketPipeline
            .render(
                "packet\ntitle UDP\n+16: \"Source Port\"\n+16: \"Destination Port\"\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains("UDP"));
        assert!(out.contains("Source Port"));
    }
}
