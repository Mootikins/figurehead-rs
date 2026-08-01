//! Treemap diagram plugin
//!
//! Implements the mermaid `treemap-beta` diagram type as a
//! [`DiagramPipeline`].
//!
//! Syntax:
//!
//! ```text
//! treemap-beta
//! "Section"
//!     "Leaf": 12
//!     "Nested Section"
//!         "Deep Leaf": 30
//! ```
//!
//! Rendered as a slice-and-dice treemap in a fixed-width character box:
//! split direction alternates by depth, region area is proportional to
//! subtree value, and regions too small to draw collapse into an ellipsis
//! cell with a value legend below. `:::class` selectors and `classDef`
//! statements are parsed and ignored.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{TreemapDatabase, TreemapError, TreemapNode};
pub use parser::{ParsedTreemap, TreemapParser, TreemapRow};
pub use renderer::TreemapRenderer;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `treemap` diagram type
pub struct TreemapPipeline;

const KEYWORDS: &[&str] = &["treemap", "treemap-beta"];

impl DiagramPipeline for TreemapPipeline {
    fn name(&self) -> &'static str {
        "treemap"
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
        let process_span = span!(Level::INFO, "process_treemap", input_len = input.len());
        let _enter = process_span.enter();

        let parsed = TreemapParser::new().parse(input)?;
        let db = TreemapDatabase::from_rows(&parsed.rows)?;
        let computed = layout::compute(&db);
        let output = TreemapRenderer::new(*config).render(&computed, parsed.title.as_deref());
        info!(output_len = output.len(), "Treemap pipeline completed");
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_treemap_headers() {
        assert!(TreemapPipeline.confidence("treemap-beta\n\"A\": 1") > 0.5);
        assert!(TreemapPipeline.confidence("treemap\n\"A\": 1") > 0.5);
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(TreemapPipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(TreemapPipeline.confidence("treemaps\n"), 0.0);
    }

    #[test]
    fn full_pipeline() {
        let out = TreemapPipeline
            .process(
                "treemap-beta\n\"Category A\"\n    \"Item A1\": 10\n    \"Item A2\": 20\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains("Category A"));
        assert!(out.contains("Item A1"));
        assert!(out.contains("20"));
    }

    #[test]
    fn empty_body_is_error() {
        assert!(TreemapPipeline
            .process("treemap-beta\n", &RenderConfig::default())
            .is_err());
    }
}
