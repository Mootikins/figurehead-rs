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

use crate::core::{DiagramPipeline, RenderConfig, Source};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `kanban` diagram type
pub struct KanbanPipeline;

const KEYWORDS: &[&str] = &["kanban"];

impl DiagramPipeline for KanbanPipeline {
    fn name(&self) -> &'static str {
        "kanban"
    }

    fn confidence(&self, input: &str) -> f64 {
        match Source::new(input).lines().next() {
            Some(line) => {
                let header = line.text.split_whitespace().next().unwrap_or("");
                if KEYWORDS.iter().any(|k| header.eq_ignore_ascii_case(k)) {
                    0.9
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_kanban", input_len = input.len());
        let _enter = process_span.enter();

        let board = KanbanParser::new().parse(input)?;
        let layout = KanbanLayoutAlgorithm::new(config.style.is_ascii()).layout(&board);
        let output = KanbanRenderer::with_config(*config).render(&layout);
        info!("Kanban pipeline completed");
        Ok(output)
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
            .process(
                "kanban\n  todo[Todo]\n    t1[Task one]\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(output.contains("Todo"));
        assert!(output.contains("Task one"));
    }
}
