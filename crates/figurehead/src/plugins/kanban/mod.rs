//! Kanban diagram plugin
//!
//! Implements the mermaid `kanban` diagram type as a [`DiagramPipeline`].
//!
//! Syntax:
//! ```text
//! kanban
//!   todo[Todo]
//!     t1[Write the docs]
//!     t2[Fix the bug]@{ ticket: MC-2037, assigned: 'knsv', priority: 'High' }
//!   done[Done]
//!     t3[Ship it]
//! ```
//!
//! Columns render side by side as bordered boxes; cards render as inner
//! boxes with wrapped text and a metadata footer when present. Wide boards
//! wrap columns onto additional rows.

mod layout;
mod parser;
mod renderer;

pub use layout::{KanbanLayout, KanbanLayoutAlgorithm};
pub use parser::{KanbanBoard, KanbanCard, KanbanColumn, KanbanParser};
pub use renderer::KanbanRenderer;

use crate::core::{
    first_word, header_confidence, Diagnostics, DiagramPipeline, RenderConfig, Source,
};
use anyhow::Result;

/// Pipeline for the `kanban` diagram type
pub struct KanbanPipeline;

impl DiagramPipeline for KanbanPipeline {
    fn name(&self) -> &'static str {
        "kanban"
    }

    fn description(&self) -> &'static str {
        "Kanban boards"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["kanban"]
    }

    fn confidence(&self, input: &str) -> f64 {
        let source = Source::new(input);
        let line = source.lines().next().map_or("", |line| line.text);
        header_confidence(&first_word(line).to_ascii_lowercase(), self.headers())
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let board = KanbanParser::new().parse(input, diagnostics)?;
        let layout = KanbanLayoutAlgorithm::new(config.style.is_ascii())
            .with_max_width(config.max_width)
            .layout(&board);
        Ok(KanbanRenderer::with_config(*config).render(&layout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_confidence_detects_kanban() {
        let pipeline = KanbanPipeline;
        assert!(pipeline.confidence("kanban\n  todo[Todo]\n") > 0.5);
        assert!(pipeline.confidence("%% comment\nkanban\n") > 0.5);
        assert!(pipeline.confidence("---\nconfig: x\n---\nkanban\n") > 0.5);
        assert_eq!(pipeline.confidence("flowchart LR\n"), 0.0);
        assert_eq!(pipeline.confidence(""), 0.0);
    }

    #[test]
    fn test_process_full_pipeline() {
        let pipeline = KanbanPipeline;
        let output = pipeline
            .render(
                "kanban\n  todo[Todo]\n    t1[Task one]\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(output.contains("Todo"));
        assert!(output.contains("Task one"));
    }
}
