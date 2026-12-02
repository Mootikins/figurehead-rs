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

use crate::core::{Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `treemap` diagram type
pub struct TreemapPipeline;

impl DiagramPipeline for TreemapPipeline {
    fn name(&self) -> &'static str {
        "treemap"
    }

    fn description(&self) -> &'static str {
        "Treemaps"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["treemap", "treemap-beta"]
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let parsed = TreemapParser::new().parse(input)?;
        let db = TreemapDatabase::from_rows(&parsed.rows)?;
        let computed = layout::compute(&db);
        Ok(TreemapRenderer::new(*config).render(&computed, parsed.title.as_deref()))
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
            .render(
                "treemap-beta\n\"Category A\"\n    \"Item A1\": 10\n    \"Item A2\": 20\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains("Category A"));
        assert!(out.contains("Item A1"));
        assert!(out.contains("20"));
    }

    #[test]
    fn empty_body_is_error() {
        assert!(TreemapPipeline
            .render(
                "treemap-beta\n",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }
}
