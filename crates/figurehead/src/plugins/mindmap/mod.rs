//! Mindmap diagram plugin
//!
//! Implements the mermaid `mindmap` diagram type as a [`DiagramPipeline`]:
//! an indentation-defined tree rendered as a left-to-right file-tree with
//! boxed nodes.
//!
//! Supported syntax (see mermaid docs `syntax/mindmap.md`):
//! - Header `mindmap`, indentation-relative hierarchy with fuzzy indents
//! - Node shapes: bare text, `id[square]`, `id(rounded)`, `id((circle))`,
//!   `id))bang((`, `id)cloud(`, `id{{hexagon}}`
//! - Markdown strings (`"`...`"`), quoted labels, and `<br/>` line breaks
//! - `::icon(...)` and `:::class` decorations are parsed and ignored

mod database;
mod parser;
mod renderer;

pub use database::{MindmapDatabase, MindmapError, MindmapNode};
pub use parser::{MindmapParseError, MindmapParser, NodeShape, ParsedStatement};
pub use renderer::MindmapRenderer;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `mindmap` diagram type
pub struct MindmapPipeline;

const KEYWORDS: &[&str] = &["mindmap"];

impl DiagramPipeline for MindmapPipeline {
    fn name(&self) -> &'static str {
        "mindmap"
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
        let pipeline_span = span!(Level::INFO, "mindmap_pipeline", input_len = input.len());
        let _enter = pipeline_span.enter();

        let parser = MindmapParser::new();
        let statements = parser.parse(input)?;

        let mut database = MindmapDatabase::new();
        for stmt in statements {
            database.add_node(stmt.indent, stmt.id, stmt.label, stmt.shape)?;
        }
        if database.node_count() == 0 {
            return Err(MindmapError::Empty.into());
        }

        let renderer = MindmapRenderer::new(config);
        let output = renderer.render(&database);
        info!(
            node_count = database.node_count(),
            "Mindmap pipeline completed"
        );
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pipeline_renders_tree() {
        let pipeline = MindmapPipeline;
        let out = pipeline
            .process("mindmap\n  Root\n    A\n    B\n", &RenderConfig::default())
            .unwrap();
        assert!(out.contains("Root"));
        assert!(out.contains('A'));
        assert!(out.contains('B'));
    }

    #[test]
    fn confidence_detects_mindmap_header() {
        let pipeline = MindmapPipeline;
        assert!(pipeline.confidence("mindmap\n  Root\n") > 0.5);
        assert_eq!(pipeline.confidence("pie\n"), 0.0);
    }

    #[test]
    fn empty_diagram_is_error() {
        let pipeline = MindmapPipeline;
        assert!(pipeline
            .process("mindmap\n", &RenderConfig::default())
            .is_err());
    }
}
