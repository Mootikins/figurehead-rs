//! Requirement diagram plugin
//!
//! Implements the mermaid `requirementDiagram` diagram type as a
//! [`DiagramPipeline`]: chumsky parser -> database -> grid layout ->
//! ASCII/Unicode renderer.

mod database;
mod layout;
mod parser;
mod renderer;

pub use database::{
    Direction, Element, Node, Relationship, RelationshipKind, Requirement, RequirementDatabase,
    RequirementKind, RiskLevel, VerifyMethod,
};
pub use layout::{
    ArrowDirection, PositionedNode, PositionedRelationship, RequirementLayoutAlgorithm,
    RequirementLayoutResult,
};
pub use parser::{RequirementParser, Statement};
pub use renderer::RequirementRenderer;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{debug, info, span, Level};

/// Pipeline for the `requirementDiagram` diagram type
pub struct RequirementPipeline;

const KEYWORDS: &[&str] = &["requirementDiagram", "requirement"];

impl DiagramPipeline for RequirementPipeline {
    fn name(&self) -> &'static str {
        "requirement"
    }

    fn confidence(&self, input: &str) -> f64 {
        let first_line = input
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with("%%"));
        match first_line {
            Some(line) => {
                let header = line.split_whitespace().next().unwrap_or("");
                if header == KEYWORDS[0] {
                    0.9
                } else if KEYWORDS.contains(&header) {
                    // Bare `requirement` header (e.g. `requirement name {`)
                    0.8
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "requirement_process", input_len = input.len());
        let _enter = process_span.enter();

        let statements = RequirementParser::new().parse_diagram(input)?;

        let mut database = RequirementDatabase::new();
        for statement in statements {
            match statement {
                Statement::Requirement(requirement) => database.add_requirement(requirement),
                Statement::Element(element) => database.add_element(element),
                Statement::Relationship(relationship) => database.add_relationship(relationship),
                Statement::Direction(direction) => database.set_direction(direction),
                Statement::Ignored => {}
            }
        }
        debug!(
            nodes = database.node_count(),
            relationships = database.relationship_count(),
            direction = ?database.direction(),
            "parsed requirement diagram"
        );

        let layout = RequirementLayoutAlgorithm::new().layout(&database)?;
        let output = RequirementRenderer::new(config.style).render(&layout)?;
        info!(
            width = layout.width,
            height = layout.height,
            "rendered requirement diagram"
        );
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{CharacterSet, DiamondStyle};

    fn config(style: CharacterSet) -> RenderConfig {
        RenderConfig::new(style, DiamondStyle::default())
    }

    #[test]
    fn test_confidence() {
        let pipeline = RequirementPipeline;
        assert!(pipeline.confidence("requirementDiagram\n") > 0.8);
        assert!(pipeline.confidence("%% comment\nrequirementDiagram\n") > 0.8);
        assert!(pipeline.confidence("requirement test {\n") > 0.7);
        assert_eq!(pipeline.confidence("flowchart TD\n"), 0.0);
        assert_eq!(pipeline.confidence(""), 0.0);
    }

    #[test]
    fn test_full_pipeline() {
        let pipeline = RequirementPipeline;
        let input = "requirementDiagram\n\nrequirement test_req {\nid: 1\ntext: the test text.\nrisk: high\nverifymethod: test\n}\n\nelement test_entity {\ntype: simulation\n}\n\ntest_entity - satisfies -> test_req\n";
        let output = pipeline
            .process(input, &config(CharacterSet::Unicode))
            .unwrap();
        assert!(output.contains("test_req"));
        assert!(output.contains("test_entity"));
        assert!(output.contains("satisfies"));
    }

    #[test]
    fn test_empty_diagram_renders_empty() {
        let pipeline = RequirementPipeline;
        let output = pipeline
            .process("requirementDiagram\n", &config(CharacterSet::Unicode))
            .unwrap();
        assert_eq!(output, "");
    }

    #[test]
    fn test_invalid_input_errors() {
        let pipeline = RequirementPipeline;
        assert!(pipeline
            .process(
                "requirementDiagram\n???not valid???\n",
                &config(CharacterSet::Unicode)
            )
            .is_err());
    }
}
