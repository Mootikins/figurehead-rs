//! Architecture diagram plugin
//!
//! Implements the mermaid `architecture` diagram type as a [`DiagramPipeline`].

use crate::core::{DiagramPipeline, RenderConfig};
use anyhow::Result;

/// Pipeline for the `architecture` diagram type
pub struct ArchitecturePipeline;

const KEYWORDS: &[&str] = &["architecture", "architecture-beta"];

impl DiagramPipeline for ArchitecturePipeline {
    fn name(&self) -> &'static str {
        "architecture"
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
            "architecture diagrams are not implemented yet"
        ))
    }
}
