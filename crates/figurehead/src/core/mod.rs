//! Core abstractions for diagram processing
//!
//! This module defines the fundamental traits that all diagram types must implement,
//! following the mermaid.js architecture with SOLID principles.

mod box_drawing;
mod canvas;
pub mod chumsky_utils;
mod database;
mod detector;
mod diagnostics;
// shortcut: no plugin uses the graph core before item B7 of the plan; remove the allow then.
#[allow(dead_code, unused_imports)]
pub(crate) mod graph;
// shortcut: only a test switch of the flowchart uses the layered core before phase P5 of the
// redesign; remove the allow then.
#[allow(dead_code)]
pub(crate) mod layered;
mod layout;
pub mod logging;
mod parser;
mod pipeline;
mod preprocess;
mod renderer;
mod source;
mod text;
mod types;

pub use box_drawing::*;
pub use canvas::*;
pub use chumsky_utils::*;
pub use database::*;
pub use detector::*;
pub(crate) use diagnostics::{invalid_statement, skip};
pub use diagnostics::{Diagnostic, DiagnosticKind, Diagnostics};
pub use layout::*;
pub use logging::*;
pub use parser::*;
pub use pipeline::*;
pub use preprocess::*;
pub use renderer::*;
pub(crate) use source::*;
pub use text::*;
pub use types::*;
