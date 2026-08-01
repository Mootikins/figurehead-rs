//! Pie diagram plugin
//!
//! Implements the mermaid `pie` diagram type as a [`DiagramPipeline`].
//!
//! Syntax:
//!
//! ```text
//! pie [showData] [title <text>]
//!     "Label" : <positive number>
//! ```
//!
//! Rendered as a labeled horizontal bar breakdown (a circular pie is wasteful
//! in a terminal): title line, then one row per slice with a proportional bar,
//! percentage, and (with `showData`) the raw value, sorted descending by value
//! like mermaid.

mod database;
mod parser;
mod renderer;

pub use database::{PieChart, PieSlice};
pub use parser::PieParser;
pub use renderer::PieRenderer;

// Shared markup preprocessing (comments, frontmatter, CRLF, indentation).
// Also used by the packet and info plugins; it lives here because `core` is
// frozen while these plugins are developed in parallel.
pub(crate) use parser::content_lines;

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;
use tracing::{info, span, Level};

/// Pipeline for the `pie` diagram type
pub struct PiePipeline;

const KEYWORDS: &[&str] = &["pie"];

impl DiagramPipeline for PiePipeline {
    fn name(&self) -> &'static str {
        "pie"
    }

    fn confidence(&self, input: &str) -> f64 {
        match first_content_word(input) {
            Some(word) if KEYWORDS.contains(&word.as_str()) => 0.9,
            _ => 0.0,
        }
    }

    fn process(&self, input: &str, config: &RenderConfig) -> Result<String> {
        let process_span = span!(Level::INFO, "process_pie", input_len = input.len());
        let _enter = process_span.enter();

        let chart = PieParser::new().parse(input)?;
        let output = PieRenderer::new(*config).render(&chart);
        info!(output_len = output.len(), "Pie pipeline completed");
        Ok(output)
    }
}

/// First word of the first meaningful content line, skipping blank lines,
/// `%%` comments, and a leading YAML frontmatter block.
pub(crate) fn first_content_word(input: &str) -> Option<String> {
    parser::content_lines(input)
        .first()
        .and_then(|(_, line)| line.split_whitespace().next().map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_pie_header() {
        assert!(PiePipeline.confidence("pie\n  \"A\" : 1") > 0.5);
        assert!(PiePipeline.confidence("pie title X\n  \"A\" : 1") > 0.5);
    }

    #[test]
    fn does_not_detect_other_diagrams() {
        assert_eq!(PiePipeline.confidence("graph LR; A-->B"), 0.0);
        assert_eq!(PiePipeline.confidence("pieChart\n"), 0.0);
    }

    #[test]
    fn detects_through_frontmatter() {
        assert!(PiePipeline.confidence("---\nconfig: {}\n---\npie\n") > 0.5);
    }

    #[test]
    fn full_pipeline() {
        let out = PiePipeline
            .process(
                "pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n",
                &RenderConfig::default(),
            )
            .unwrap();
        assert!(out.contains("Pets"));
        assert!(out.contains("Dogs"));
        assert!(out.contains('%'));
    }
}
