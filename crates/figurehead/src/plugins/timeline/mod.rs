//! Timeline diagram plugin
//!
//! Implements the mermaid `timeline` diagram type as a [`DiagramPipeline`].

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `timeline` diagram type
pub struct TimelinePipeline;

const KEYWORDS: &[&str] = &["timeline", ];

impl DiagramPipeline for TimelinePipeline {
    fn name(&self) -> &'static str {
        "timeline"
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

    fn process(&self, _input: &str, _config: &RenderConfig) -> Result<String> {
        Err(anyhow::anyhow!(
            "timeline diagrams are not implemented yet"
        ))
    }
}
