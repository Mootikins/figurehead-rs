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
