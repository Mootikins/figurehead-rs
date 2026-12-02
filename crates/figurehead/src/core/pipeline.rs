//! Self-contained diagram pipeline trait for dynamic plugin registration
//!
//! `DiagramPipeline` bundles detection, parsing, layout, and rendering behind
//! a single object-safe interface so the orchestrator can host any number of
//! diagram types without per-type fields or match arms.

use crate::core::{Diagnostics, RenderConfig};
use anyhow::Result;

/// A self-contained diagram processing pipeline: detection + parse + render.
///
/// Implementing this trait lets a plugin register with the orchestrator in a
/// single line. The orchestrator scans registered pipelines during detection
/// and dispatches `render` on the best match.
pub trait DiagramPipeline: Send + Sync {
    /// Unique diagram type name (e.g. "pie")
    fn name(&self) -> &'static str;

    /// Short description for a list of the types
    fn description(&self) -> &'static str {
        ""
    }

    /// Keywords that select this type when one is the first word of the diagram
    /// (e.g. "packet" and "packet-beta")
    ///
    /// The keywords must be different from those of all other types.
    fn headers(&self) -> &'static [&'static str] {
        &[]
    }

    /// Detection confidence for the input (0.0 to 1.0)
    ///
    /// The orchestrator uses this only if no header selects a type. By default,
    /// the first word must be one of the [`headers`](Self::headers).
    fn confidence(&self, input: &str) -> f64 {
        header_confidence(first_word(input), self.headers())
    }

    /// Run the full parse → layout → render pipeline
    ///
    /// The pipeline records each part of the input that it skips in
    /// `diagnostics`, also if it then returns an error.
    fn render(
        &self,
        input: &str,
        config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> Result<String>;
}

/// First word that is not in a blank line or a comment line, or an empty string
pub(crate) fn first_word(input: &str) -> &str {
    input
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("%%"))
        .and_then(|line| line.split_whitespace().next())
        .unwrap_or("")
}

pub(crate) fn header_confidence(word: &str, headers: &[&str]) -> f64 {
    if headers.contains(&word) {
        0.9
    } else {
        0.0
    }
}
