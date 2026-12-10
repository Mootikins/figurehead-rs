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
pub use parser::{RequirementParser, Statement};
use renderer::RequirementRenderer;

use crate::core::{first_word, Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{debug, info};

/// Pipeline for the `requirementDiagram` diagram type
pub struct RequirementPipeline;

impl DiagramPipeline for RequirementPipeline {
    fn name(&self) -> &'static str {
        "requirement"
    }

    fn description(&self) -> &'static str {
        "Requirement diagrams"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["requirementDiagram", "requirement"]
    }

    fn confidence(&self, input: &str) -> f64 {
        match first_word(input) {
            "requirementDiagram" => 0.9,
            // This word can also be a type of requirement: `requirement name {`
            "requirement" => 0.8,
            _ => 0.0,
        }
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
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

        let mut layout = layout::layout(&database);
        if let Some(max_w) = config.max_width {
            if matches!(
                database.direction(),
                database::Direction::LeftRight | database::Direction::RightLeft
            ) && layout.width > max_w
            {
                database.set_direction(database::Direction::TopBottom);
                let td = layout::layout(&database);
                if td.width < layout.width {
                    layout = td;
                }
            }
        }
        diagnostics.layout(layout.problems.iter().cloned());
        let output = RequirementRenderer::new(config.style).render(&layout);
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
            .render(
                input,
                &config(CharacterSet::Unicode),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(output.contains("test_req"));
        assert!(output.contains("test_entity"));
        assert!(output.contains("satisfies"));
    }

    #[test]
    fn test_empty_diagram_renders_empty() {
        let pipeline = RequirementPipeline;
        let output = pipeline
            .render(
                "requirementDiagram\n",
                &config(CharacterSet::Unicode),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert_eq!(output, "");
    }

    #[test]
    fn test_invalid_input_errors() {
        let pipeline = RequirementPipeline;
        assert!(pipeline
            .render(
                "requirementDiagram\n???not valid???\n",
                &config(CharacterSet::Unicode),
                &mut Diagnostics::default()
            )
            .is_err());
    }
}
