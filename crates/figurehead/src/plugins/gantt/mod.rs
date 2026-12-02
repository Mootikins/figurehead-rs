//! Gantt diagram plugin
//!
//! Implements the mermaid `gantt` diagram type as a [`DiagramPipeline`]:
//! sections, task scheduling (dates, durations, `after`/`until`
//! dependencies, excluded days) and a classic terminal gantt rendering
//! with a date-scale header and one bar row per task.

pub mod database;
pub mod date;
pub mod parser;
pub mod renderer;

pub use database::{Excludes, GanttDatabase, Task, TaskTags, WeekendStart};
pub use parser::{GanttError, GanttParser};
pub use renderer::GanttRenderer;

use crate::core::{first_word, header_confidence, Diagnostics, DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `gantt` diagram type
pub struct GanttPipeline;

impl DiagramPipeline for GanttPipeline {
    fn name(&self) -> &'static str {
        "gantt"
    }

    fn description(&self) -> &'static str {
        "Gantt charts"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["gantt"]
    }

    fn confidence(&self, input: &str) -> f64 {
        header_confidence(&first_word(input).to_ascii_lowercase(), self.headers())
    }

    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let database = GanttParser::new().parse(input)?;
        Ok(GanttRenderer::new(*config).render(&database))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confidence_detects_header() {
        assert!(GanttPipeline.confidence("gantt\n a :2014-01-01, 1d") > 0.5);
        assert!(GanttPipeline.confidence("  GANTT\n a :2014-01-01, 1d") > 0.5);
        assert!(GanttPipeline.confidence("%% note\ngantt\n a :2014-01-01, 1d") > 0.5);
        assert_eq!(GanttPipeline.confidence("flowchart LR\n A-->B"), 0.0);
        assert_eq!(GanttPipeline.confidence("ganttchart\n x"), 0.0);
    }

    #[test]
    fn process_full_pipeline() {
        let out = GanttPipeline
            .render(
                "gantt\n title T\n dateFormat YYYY-MM-DD\n a :2014-01-01, 3d",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.contains('░'));
        assert!(out.contains("2014-01-01"));
    }

    #[test]
    fn process_reports_errors() {
        assert!(GanttPipeline
            .render(
                "pie\n \"a\": 1",
                &RenderConfig::default(),
                &mut Diagnostics::default()
            )
            .is_err());
    }

    #[test]
    fn process_config_only_renders_empty_chart() {
        let out = GanttPipeline
            .render(
                "gantt\n  tickInterval 1week\n  weekday monday\n",
                &RenderConfig::default(),
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert!(out.is_empty());
    }
}
