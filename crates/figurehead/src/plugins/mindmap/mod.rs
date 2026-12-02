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

use crate::core::{Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `mindmap` diagram type
pub struct MindmapPipeline;

impl DiagramPipeline for MindmapPipeline {
    fn name(&self) -> &'static str {
        "mindmap"
    }

    fn description(&self) -> &'static str {
        "Mind maps"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["mindmap"]
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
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
        Ok(renderer.render(&database))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pipeline_renders_tree() {
        let pipeline = MindmapPipeline;
        let out = pipeline
            .render(
                "mindmap\n  Root\n    A\n    B\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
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
            .render(
                "mindmap\n",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }
}
