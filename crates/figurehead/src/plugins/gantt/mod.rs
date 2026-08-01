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

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `gantt` diagram type
pub struct GanttPipeline;

const KEYWORDS: &[&str] = &["gantt"];

impl DiagramPipeline for GanttPipeline {
    fn name(&self) -> &'static str {
        "gantt"
    }

    fn confidence(&self, input: &str) -> f64 {
        let first_line = input
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with("%%"));
        match first_line {
            Some(line) => {
                let header = line.split_whitespace().next().unwrap_or("");
                if KEYWORDS.contains(&header.to_ascii_lowercase().as_str()) {
                    0.9
                } else {
                    0.0
                }
            }
            None => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_gantt", input_len = input.len());
        let _enter = process_span.enter();

        let database = GanttParser::new().parse(input)?;
        let output = GanttRenderer::new(*config).render(&database);
        info!("gantt pipeline completed");
        Ok(output)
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
            .process(
                "gantt\n title T\n dateFormat YYYY-MM-DD\n a :2014-01-01, 3d",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains('░'));
        assert!(out.contains("2014-01-01"));
    }

    #[test]
    fn process_reports_errors() {
        assert!(GanttPipeline
            .process("pie\n \"a\": 1", &RenderConfig::default())
            .is_err());
    }

    #[test]
    fn process_config_only_renders_empty_chart() {
        let out = GanttPipeline
            .process(
                "gantt\n  tickInterval 1week\n  weekday monday\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.is_empty());
    }
}
