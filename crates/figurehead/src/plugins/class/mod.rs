//! Class diagram plugin
//!
//! Implements class diagram parsing and rendering.

mod chumsky_parser;
mod database;
mod detector;
mod layout;
mod parser;
mod renderer;
pub(crate) mod router;

pub use chumsky_parser::ChumskyClassParser;
pub use database::{
    Class, ClassDatabase, ClassDirection, Classifier, HeadKind, LineStyle, Member, Namespace, Note,
    Relationship, RelationshipKind, Visibility,
};
pub use detector::ClassDetector;
pub use layout::{
    translate_generics, ClassLayoutAlgorithm, ClassLayoutResult, PositionedClass,
    PositionedNamespace, PositionedNote, PositionedRelationship,
};
pub use parser::ClassParser;
pub use renderer::ClassRenderer;

use crate::core::{Detector, Diagnostics, DiagramPipeline, Parser, RenderConfig};
use anyhow::Result;
use tracing::debug;

/// Pipeline for the class diagram type
pub struct ClassPipeline;

impl DiagramPipeline for ClassPipeline {
    fn name(&self) -> &'static str {
        "class"
    }

    fn description(&self) -> &'static str {
        "Class diagrams with relationships"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["classDiagram", "classDiagram-v2"]
    }

    fn confidence(&self, input: &str) -> f64 {
        ClassDetector::new().confidence(input)
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let mut database = ClassDatabase::new();
        ClassParser::new().parse_with(input, &mut database, diagnostics)?;
        debug!(
            class_count = database.class_count(),
            relationship_count = database.relationship_count(),
            "Parsing completed"
        );
        ClassRenderer::with_charset(config.style).render_database(&database)
    }
}
