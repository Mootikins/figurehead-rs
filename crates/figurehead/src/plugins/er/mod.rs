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
pub use layout::{ErLayoutAlgorithm, ErLayoutResult, PlacedEdge, PlacedEntity};
pub use parser::{ErParser, ParsedEntity, Statement};
pub use renderer::ErRenderer;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{debug, info, span, Level};

/// Pipeline for the `erDiagram` diagram type
pub struct ErPipeline;

const KEYWORDS: &[&str] = &["erDiagram"];

impl DiagramPipeline for ErPipeline {
    fn name(&self) -> &'static str {
        "er"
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
        let process_span = span!(Level::INFO, "er_process", input_len = input.len());
        let _enter = process_span.enter();

        let body = preprocess(input);
        debug!(body_len = body.len(), "preprocessed er input");

        let statements = ErParser::new().parse_body(&body)?;
        let db = build_database(statements);
        if db.entities().is_empty() {
            anyhow::bail!("er diagram contains no entities");
        }
        info!(
            entities = db.entities().len(),
            relationships = db.relationships().len(),
            "parsed er diagram"
        );

        let layout = ErLayoutAlgorithm::new().layout(&db)?;
        ErRenderer::new(config.style).render(&layout)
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

/// Normalize line endings, strip YAML frontmatter, `%%` comments, and the
/// `erDiagram` header. A central preprocessor may already handle some of
/// this; the plugin tolerates it all regardless.
fn preprocess(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = normalized.lines().collect();

    // Strip YAML frontmatter delimited by `---` lines at the top
    let first_content = lines.iter().position(|l| !l.trim().is_empty());
    if let Some(start) = first_content {
        if lines[start].trim() == "---" {
            if let Some(end) = lines[start + 1..].iter().position(|l| l.trim() == "---") {
                lines.drain(start..=start + 1 + end);
            }
        }
    }

    let mut out = Vec::new();
    let mut header_seen = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("%%") {
            continue;
        }
        if !header_seen {
            if let Some(rest) = trimmed.strip_prefix("erDiagram") {
                header_seen = true;
                if !rest.trim().is_empty() {
                    out.push(rest.trim().to_string());
                }
                continue;
            }
        }
        out.push(line.to_string());
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::CharacterSet;

    fn process(input: &str) -> String {
        ErPipeline.process(input, &RenderConfig::default()).unwrap()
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
            .process("erDiagram\n  A ||--o{ B : has", &config)
            .unwrap();
        assert!(!out.contains('┌'));
        assert!(out.contains('+'));
    }

    #[test]
    fn test_process_empty_fails() {
        assert!(ErPipeline
            .process("erDiagram\n", &RenderConfig::default())
            .is_err());
    }

    #[test]
    fn test_preprocess_strips_header_and_frontmatter() {
        let body = preprocess("---\nconfig: x\n---\nerDiagram\n  A ||--|| B : x\n");
        assert!(!body.contains("erDiagram"));
        assert!(!body.contains("config"));
        assert!(body.contains("A ||--|| B : x"));
    }
}
