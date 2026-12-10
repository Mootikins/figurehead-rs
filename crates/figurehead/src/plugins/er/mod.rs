//! Er diagram plugin
//!
//! Implements the mermaid `erDiagram` diagram type as a [`DiagramPipeline`]:
//! entity declarations with attribute blocks, relationships with crow's-foot
//! cardinalities (rendered as text markers like `1` / `0..N`), identifying
//! vs non-identifying lines, aliases, direction, and graceful ignoring of
//! style/classDef/class/title/accessibility statements.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{Attribute, Cardinality, Entity, ErDatabase, ErDirection, Relationship};
pub use parser::{ErParser, ParsedEntity, Statement};
use renderer::ErRenderer;

use crate::core::{diagram_body, Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{debug, info};

/// Pipeline for the `erDiagram` diagram type
pub struct ErPipeline;

impl DiagramPipeline for ErPipeline {
    fn name(&self) -> &'static str {
        "er"
    }

    fn description(&self) -> &'static str {
        "Entity-relationship diagrams"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["erDiagram"]
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let body = diagram_body(input, &["erDiagram"]);
        debug!(body_len = body.len(), "preprocessed er input");

        let statements = ErParser::new().parse_body(&body, diagnostics)?;
        let mut db = build_database(statements);
        if db.entities().is_empty() {
            anyhow::bail!("er diagram contains no entities");
        }
        info!(
            entities = db.entities().len(),
            relationships = db.relationships().len(),
            "parsed er diagram"
        );

        let mut layout = layout::layout(&db);
        if let Some(max_w) = config.max_width {
            if matches!(db.direction(), ErDirection::LR | ErDirection::RL) && layout.width > max_w {
                db.set_direction(ErDirection::TB);
                let td = layout::layout(&db);
                if td.width < layout.width {
                    layout = td;
                }
            }
        }
        diagnostics.layout(layout.problems.iter().cloned());
        Ok(ErRenderer::new(config.style).render(&layout))
    }
}

/// Build the database from parsed statements
fn build_database(statements: Vec<Statement>) -> ErDatabase {
    let mut db = ErDatabase::new();
    for stmt in statements {
        match stmt {
            Statement::Entity(e) => {
                db.ensure_entity(&e.name);
                if let Some(alias) = e.alias {
                    db.set_alias(&e.name, alias);
                }
                if !e.attributes.is_empty() {
                    db.add_attributes(&e.name, e.attributes);
                }
            }
            Statement::Relationship(rel) => db.add_relationship(rel),
            Statement::Direction(dir) => db.set_direction(dir),
            Statement::Ignored => {}
        }
    }
    db
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::CharacterSet;

    fn process(input: &str) -> String {
        ErPipeline
            .render(input, &RenderConfig::default(), &mut Diagnostics::default())
            .unwrap()
    }

    #[test]
    fn test_confidence_detects_header() {
        assert!(ErPipeline.confidence("erDiagram\n  A ||--o{ B : has") > 0.5);
        assert_eq!(ErPipeline.confidence("graph LR; A-->B"), 0.0);
    }

    #[test]
    fn test_confidence_skips_comments() {
        assert!(ErPipeline.confidence("%% comment\nerDiagram\n  A") > 0.5);
    }

    #[test]
    fn test_process_doc_example() {
        let out = process(
            "erDiagram\n    CUSTOMER ||--o{ ORDER : places\n    ORDER ||--|{ LINE-ITEM : contains\n    CUSTOMER }|..|{ DELIVERY-ADDRESS : uses",
        );
        assert!(out.contains("CUSTOMER"));
        assert!(out.contains("ORDER"));
        assert!(out.contains("LINE-ITEM"));
        assert!(out.contains("DELIVERY-ADDRESS"));
        assert!(out.contains("places"));
        assert!(out.contains("contains"));
        assert!(out.contains("uses"));
    }

    #[test]
    fn test_process_tolerates_frontmatter_and_comments() {
        let out = process(
            "---\ntitle: Order example\n---\nerDiagram\n%% a comment\n\n    CUSTOMER ||--o{ ORDER : places\r\n",
        );
        assert!(out.contains("CUSTOMER"));
        assert!(out.contains("ORDER"));
    }

    #[test]
    fn test_process_ascii_style() {
        let config = RenderConfig {
            style: CharacterSet::Ascii,
            ..Default::default()
        };
        let out = ErPipeline
            .render(
                "erDiagram\n  A ||--o{ B : has",
                &config,
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(!out.contains('┌'));
        assert!(out.contains('+'));
    }

    #[test]
    fn test_process_empty_fails() {
        assert!(ErPipeline
            .render(
                "erDiagram\n",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }

    #[test]
    fn test_diagram_body_strips_header_and_frontmatter() {
        let body = diagram_body(
            "---\nconfig: x\n---\nerDiagram\n  A ||--|| B : x\n",
            &["erDiagram"],
        );
        assert!(!body.contains("erDiagram"));
        assert!(!body.contains("config"));
        assert!(body.contains("A ||--|| B : x"));
    }
}
