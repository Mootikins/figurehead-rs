//! Quadrant diagram plugin
//!
//! Implements the mermaid `quadrantChart` diagram type as a [`DiagramPipeline`].
//!
//! Supported syntax:
//! - `title <text>`
//! - `x-axis <left> [--> <right>]`
//! - `y-axis <bottom> [--> <top>]`
//! - `quadrant-1 .. quadrant-4 <text>` (1 = TR, 2 = TL, 3 = BL, 4 = BR)
//! - Points `Name[:::class]: [x, y]` with x, y in [0, 1] and optional
//!   trailing style properties (`radius`, `color`, `stroke-color`,
//!   `stroke-width`) — styling is parsed and ignored
//! - `classDef`, `accTitle`, `accDescr` — parsed and ignored

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{QuadrantDatabase, QuadrantPoint};
pub use layout::{layout, PlacedLabel, PlacedPoint, QuadrantLayoutResult};
pub use parser::QuadrantParser;
pub use renderer::QuadrantRenderer;

use crate::core::{Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `quadrantChart` diagram type
pub struct QuadrantPipeline;

impl DiagramPipeline for QuadrantPipeline {
    fn name(&self) -> &'static str {
        "quadrant"
    }

    fn description(&self) -> &'static str {
        "Quadrant charts"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["quadrantChart"]
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let db = QuadrantParser::new().parse(input)?;
        let layout_result = layout::layout(&db);
        Ok(QuadrantRenderer::new(*config).render(&db, &layout_result))
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn test_confidence_detects_header() {
        let pipeline = QuadrantPipeline;
        assert!(pipeline.confidence("quadrantChart\n title Hi") > 0.5);
        assert!(pipeline.confidence("%% comment\nquadrantChart") > 0.5);
        assert_eq!(pipeline.confidence("pie\n a: 1"), 0.0);
        assert_eq!(pipeline.confidence(""), 0.0);
    }

    #[test]
    fn test_full_pipeline() {
        let pipeline = QuadrantPipeline;
        let input = "quadrantChart\n title T\n x-axis A --> B\n P: [0.5, 0.5]";
        let output = pipeline
            .render(input, &RenderConfig::default(), &mut Diagnostics::default())
            .unwrap();
        assert!(output.contains('T'));
        assert!(output.contains('●'));
    }

    #[test]
    fn test_invalid_input_errors() {
        let pipeline = QuadrantPipeline;
        assert!(pipeline
            .render(
                "quadrantChart\n garbage line",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }
}
