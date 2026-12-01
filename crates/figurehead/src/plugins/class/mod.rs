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

use crate::core::{Detector, DiagramPipeline, Parser, RenderConfig};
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

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let mut database = ClassDatabase::new();
        ClassParser::new().parse(input, &mut database)?;
        debug!(
            class_count = database.class_count(),
            relationship_count = database.relationship_count(),
            "Parsing completed"
        );
        ClassRenderer::with_charset(config.style).render_database(&database)
    }
}
