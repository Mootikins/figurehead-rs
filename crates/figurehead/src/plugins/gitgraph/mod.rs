//! Git graph diagram plugin
//!
//! Implements git commit graph visualization with ASCII art syntax.
//!
//! Syntax examples:
//! - Linear: `*--*--*`
//! - With labels: `*[commit msg]--*[another]--*`
//! - Branches: `*--*--*` with branch labels
//! - Merges: `*--*--*` showing merge commits

mod config;
mod database;
mod detector;
mod errors;
mod layout;
mod parser;
mod renderer;
mod syntax_parser;

pub use config::GitGraphConfig;
pub use database::{CommitMeta, CommitType, GitGraphDatabase};
pub use detector::GitGraphDetector;
pub use errors::GitGraphError;
pub use layout::{GitGraphLayoutAlgorithm, GitGraphLayoutResult};
pub use parser::GitGraphParser;
pub use renderer::GitGraphRenderer;
pub use syntax_parser::GitGraphSyntaxParser;

use crate::core::{Detector, Diagram, DiagramPipeline, Parser, RenderConfig, Renderer};
use anyhow::Result;
use std::sync::Arc;

/// Git graph diagram implementation
pub struct GitGraphDiagram;

impl Diagram for GitGraphDiagram {
    type Database = GitGraphDatabase;
    type Parser = GitGraphParser;
    type Renderer = GitGraphRenderer;

    fn detector() -> Arc<dyn Detector> {
        Arc::new(GitGraphDetector::new())
    }

    fn create_parser() -> Self::Parser {
        GitGraphParser::new()
    }

    fn create_database() -> Self::Database {
        GitGraphDatabase::new()
    }

    fn create_renderer() -> Self::Renderer {
        GitGraphRenderer::new()
    }

    fn name() -> &'static str {
        "gitgraph"
    }

    fn version() -> &'static str {
        "0.1.0"
    }
}

/// Pipeline for the git graph type
pub struct GitGraphPipeline;

impl DiagramPipeline for GitGraphPipeline {
    fn name(&self) -> &'static str {
        "gitgraph"
    }

    fn description(&self) -> &'static str {
        "Git commit graphs with branch lanes"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["gitGraph"]
    }

    fn confidence(&self, input: &str) -> f64 {
        GitGraphDetector::new().confidence(input)
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let mut database = GitGraphDatabase::new();
        GitGraphParser::new().parse(input, &mut database)?;
        GitGraphRenderer::with_style(config.style).render(&database)
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::core::{Database, Parser, Renderer};

    #[test]
    fn test_full_pipeline() {
        let detector = GitGraphDiagram::detector();
        let parser = GitGraphDiagram::create_parser();
        let mut database = GitGraphDiagram::create_database();
        let renderer = GitGraphDiagram::create_renderer();

        let input = "gitGraph\n   commit\n   commit\n   commit";
        assert!(detector.detect(input));

        parser.parse(input, &mut database).unwrap();
        assert_eq!(database.node_count(), 3);
        assert_eq!(database.edge_count(), 2);

        let output = renderer.render(&database).unwrap();
        assert!(!output.is_empty());
    }
}
