//! WebAssembly bindings for Figurehead
//!
//! This module provides WASM-compatible wrappers for diagram processing.
//! It uses conditional compilation to provide browser-friendly APIs.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
use crate::core::{CharacterSet, Database, Parser, RenderConfig, Renderer};
#[cfg(target_arch = "wasm32")]
use crate::plugins::flowchart::{FlowchartDatabase, FlowchartParser, FlowchartRenderer};
#[cfg(target_arch = "wasm32")]
use crate::plugins::Orchestrator;

#[cfg(target_arch = "wasm32")]
use console_error_panic_hook;

/// Initialize WASM module
///
/// Sets up panic hooks and logging for better error messages in the browser.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn init() {
    // Set up panic hook for better error messages
    console_error_panic_hook::set_once();

    // Initialize logging for WASM (logs to browser console)
    use crate::core::logging::init_logging;
    let _ = init_logging(Some("info"), None);
}

/// Render a Mermaid flowchart diagram to ASCII art
///
/// # Arguments
/// * `input` - Mermaid flowchart syntax (e.g., "graph LR; A-->B")
///
/// # Returns
/// * The ASCII art representation as a String
/// * Throws a JavaScript error if parsing or rendering fails
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn render_flowchart(input: &str) -> String {
    let parser = FlowchartParser::new();
    let mut database = FlowchartDatabase::new();

    parser
        .parse(input, &mut database)
        .map_err(|e| format!("Parse error: {}", e))
        .expect("Failed to parse diagram");

    let renderer = FlowchartRenderer::new();
    renderer
        .render(&database)
        .map_err(|e| format!("Render error: {}", e))
        .expect("Failed to render diagram")
}

/// Render a Mermaid flowchart diagram with a specific character set
///
/// # Arguments
/// * `input` - Mermaid flowchart syntax
/// * `style` - Character set style ("ascii", "unicode", "unicode-math", or "compact")
///
/// # Returns
/// * The ASCII art representation as a String
/// * Throws a JavaScript error if parsing or rendering fails
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn render_flowchart_with_style(input: &str, style: &str) -> String {
    let character_set: CharacterSet = style.parse().unwrap_or_else(|e| panic!("{}", e));

    let parser = FlowchartParser::new();
    let mut database = FlowchartDatabase::new();

    parser
        .parse(input, &mut database)
        .map_err(|e| format!("Parse error: {}", e))
        .expect("Failed to parse diagram");

    let renderer = FlowchartRenderer::with_style(character_set);
    renderer
        .render(&database)
        .map_err(|e| format!("Render error: {}", e))
        .expect("Failed to render diagram")
}

/// Parse a Mermaid flowchart and return node/edge counts
///
/// # Arguments
/// * `input` - Mermaid flowchart syntax
///
/// # Returns
/// * JSON string with node_count, edge_count, and direction
/// * Throws a JavaScript error if parsing fails
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn parse_flowchart(input: &str) -> String {
    let parser = FlowchartParser::new();
    let mut database = FlowchartDatabase::new();

    parser
        .parse(input, &mut database)
        .map_err(|e| format!("Parse error: {}", e))
        .expect("Failed to parse diagram");

    let result = serde_json::json!({
        "node_count": database.node_count(),
        "edge_count": database.edge_count(),
        "direction": format!("{:?}", database.direction()),
    });

    serde_json::to_string(&result).expect("Failed to serialize JSON")
}

/// Render any supported diagram type (auto-detects)
///
/// # Arguments
/// * `input` - Mermaid diagram syntax (flowchart, gitgraph, etc.)
///
/// # Returns
/// * The ASCII art representation as a String
/// * Throws a JavaScript error if parsing or rendering fails
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn render_diagram(input: &str) -> Result<String, JsValue> {
    Orchestrator::with_all_plugins()
        .process(input)
        .map_err(|e| JsValue::from_str(&format!("{}", e)))
}

/// Render any supported diagram type with a specific style (auto-detects)
///
/// # Arguments
/// * `input` - Mermaid diagram syntax (flowchart, gitgraph, etc.)
/// * `style` - Character set style ("ascii", "unicode", "unicode-math", or "compact")
///
/// # Returns
/// * The ASCII art representation as a String
/// * Throws a JavaScript error if parsing or rendering fails
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn render_diagram_with_style(input: &str, style: &str) -> Result<String, JsValue> {
    let character_set: CharacterSet = style.parse().map_err(|e: String| JsValue::from_str(&e))?;

    let config = RenderConfig {
        style: character_set,
        ..Default::default()
    };
    Orchestrator::all_plugins(config)
        .process(input)
        .map_err(|e| JsValue::from_str(&format!("{}", e)))
}

/// Render a diagram and return JSON with output and any warnings
///
/// # Arguments
/// * `input` - Mermaid diagram syntax (flowchart, gitgraph, etc.)
/// * `style` - Character set style ("ascii", "unicode", "unicode-math", or "compact")
///
/// # Returns
/// * JSON string with fields: output, warnings, diagnostics, error.
///   `warnings` has each diagnostic as text. `diagnostics` has the same
///   items as objects `{ "kind": "skipped" | "layout", "text": ... }`.
#[cfg(any(target_arch = "wasm32", test))]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn render_diagram_json(input: &str, style: &str) -> String {
    use crate::core::{CharacterSet, DiagnosticKind, Diagnostics, RenderConfig};
    use crate::plugins::Orchestrator;

    let character_set: CharacterSet = match style.parse() {
        Ok(cs) => cs,
        Err(e) => {
            return serde_json::json!({
                "output": "",
                "warnings": [],
                "diagnostics": [],
                "error": e
            })
            .to_string();
        }
    };

    let config = RenderConfig {
        style: character_set,
        ..Default::default()
    };

    let mut diagnostics = Diagnostics::default();
    let result = Orchestrator::all_plugins(config).process_with(input, &mut diagnostics);
    let warnings: Vec<String> = diagnostics
        .items()
        .iter()
        .map(ToString::to_string)
        .collect();
    let kinds: Vec<serde_json::Value> = diagnostics
        .items()
        .iter()
        .map(|d| {
            let kind = match d.kind {
                DiagnosticKind::Skipped => "skipped",
                DiagnosticKind::Layout => "layout",
            };
            serde_json::json!({ "kind": kind, "text": d.to_string() })
        })
        .collect();
    let (output, error) = match result {
        Ok(output) => (output, None),
        Err(e) => (String::new(), Some(e.to_string())),
    };
    serde_json::json!({
        "output": output,
        "warnings": warnings,
        "diagnostics": kinds,
        "error": error
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::render_diagram_json;
    use serde_json::Value;

    fn json(input: &str) -> Value {
        serde_json::from_str(&render_diagram_json(input, "unicode")).unwrap()
    }

    #[test]
    fn warnings_name_a_skipped_class_statement() {
        let result = json("classDiagram\nclass A\n@@@ x\n");
        assert!(result["output"].as_str().unwrap().contains('A'), "{result}");
        assert!(result["error"].is_null(), "{result}");
        let warnings = result["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{result}");
        assert!(warnings[0].as_str().unwrap().contains("@@@ x"), "{result}");
    }

    #[test]
    fn diagnostics_give_the_kind() {
        let skipped = json("classDiagram\nclass A\n@@@ x\n");
        assert_eq!(skipped["diagnostics"][0]["kind"], "skipped", "{skipped}");
        let input: String = (0..8)
            .map(|k| format!("  A ||--o{{ B : \"relationship number {k}\"\n"))
            .fold("erDiagram\n".to_string(), |s, l| s + &l);
        let layout = json(&input);
        let items = layout["diagnostics"].as_array().unwrap();
        assert!(!items.is_empty(), "{layout}");
        assert!(items.iter().all(|d| d["kind"] == "layout"), "{layout}");
        assert_eq!(layout["warnings"].as_array().unwrap().len(), items.len());
    }

    #[test]
    fn warnings_stay_together_with_an_error() {
        let result = json("gitGraph\n  commit foo: \"x\"\n  checkout nope\n");
        assert_eq!(result["output"], "", "{result}");
        assert!(result["error"]
            .as_str()
            .unwrap()
            .contains("checkout branch"));
        let warnings = result["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{result}");
        assert!(
            warnings[0].as_str().unwrap().contains("commit foo"),
            "{result}"
        );
    }

    #[test]
    fn a_valid_diagram_gives_no_warnings() {
        let result = json("graph TD\nA-->B\n");
        assert_eq!(result["warnings"], serde_json::json!([]), "{result}");
        assert!(result["error"].is_null(), "{result}");
    }

    #[test]
    fn an_unknown_style_is_an_error() {
        let result: Value =
            serde_json::from_str(&render_diagram_json("graph TD\nA-->B\n", "bad")).unwrap();
        assert_eq!(result["output"], "");
        assert!(result["error"].is_string(), "{result}");
    }
}
