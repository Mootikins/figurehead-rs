//! Self-contained diagram pipeline trait for dynamic plugin registration
//!
//! `DiagramPipeline` bundles detection, parsing, layout, and rendering behind
//! a single object-safe interface so the orchestrator can host any number of
//! diagram types without per-type fields or match arms.

use crate::core::RenderConfig;
use anyhow::Result;

/// A self-contained diagram processing pipeline: detection + parse + render.
///
/// Implementing this trait lets a plugin register with the orchestrator in a
/// single line. The orchestrator scans registered pipelines during detection
/// and dispatches `process` on the best match.
pub trait DiagramPipeline: Send + Sync {
    /// Unique diagram type name (e.g. "pie")
    fn name(&self) -> &'static str;

    /// Detection confidence for the input (0.0 to 1.0)
    fn confidence(&self, input: &str) -> f64;

    /// Run the full parse → layout → render pipeline
    fn process(&self, input: &str, config: &RenderConfig) -> Result<String>;
}
