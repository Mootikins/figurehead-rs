//! Mermaid parity integration tests for the sankey diagram plugin
//!
//! Each test uses real examples from the mermaid.js documentation
//! (packages/mermaid/src/docs/syntax/sankey.md) and verifies the full
//! Input -> Detector -> Parser -> Layout -> Renderer pipeline.

use figurehead::core::{CharacterSet, RenderConfig};
use figurehead::plugins::orchestrator::Orchestrator;
use figurehead::render;

fn render_with_style(input: &str, style: CharacterSet) -> anyhow::Result<String> {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    Orchestrator::all_plugins(config).process(input)
}

// =============================================================================
// Basic doc example
// =============================================================================

#[test]
fn test_basic_doc_example() {
    let input = r#"sankey

%% source,target,value
Electricity grid,Over generation / exports,104.453
Electricity grid,Heating and cooling - homes,113.726
Electricity grid,H2 conversion,27.14
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Electricity grid"));
    assert!(output.contains("Over generation / exports"));
    assert!(output.contains("104.453"));
    assert!(output.contains("113.726"));
    assert!(output.contains("27.14"));
    assert!(output.contains("Node totals"));
}

#[test]
fn test_sankey_beta_header() {
    let input = "sankey-beta\nA,B,10\n";
    let output = render(input).unwrap();
    assert!(output.contains('A'));
    assert!(output.contains('B'));
    assert!(output.contains("10"));
}

// =============================================================================
// Empty lines doc example
// =============================================================================

#[test]
fn test_empty_lines_doc_example() {
    let input = r#"sankey

Bio-conversion,Losses,26.862

Bio-conversion,Solid,280.322

Bio-conversion,Gas,81.144
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Bio-conversion"));
    assert!(output.contains("Losses"));
    assert!(output.contains("280.322"));
}

// =============================================================================
// Commas doc example (quoted fields)
// =============================================================================

#[test]
fn test_commas_doc_example() {
    let input = r#"sankey

Pumped heat,"Heating and cooling, homes",193.026
Pumped heat,"Heating and cooling, commercial",70.672
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Heating and cooling, homes"));
    assert!(output.contains("Heating and cooling, commercial"));
}

// =============================================================================
// Double quotes doc example (escaped quotes)
// =============================================================================

#[test]
fn test_double_quotes_doc_example() {
    let input = r#"sankey

Pumped heat,"Heating and cooling, ""homes""",193.026
Pumped heat,"Heating and cooling, ""commercial""",70.672
"#;
    let output = render(input).unwrap();
    assert!(output.contains(r#"Heating and cooling, "homes""#));
    assert!(output.contains(r#"Heating and cooling, "commercial""#));
}

// =============================================================================
// Flagship observable energy example (subset covering multiple stages)
// =============================================================================

#[test]
fn test_energy_doc_example_multi_stage() {
    let input = r#"sankey

Agricultural 'waste',Bio-conversion,124.729
Bio-conversion,Liquid,0.597
Bio-conversion,Losses,26.862
Bio-conversion,Solid,280.322
Bio-conversion,Gas,81.144
Biofuel imports,Liquid,35
Biomass imports,Solid,35
Coal imports,Coal,11.606
Coal reserves,Coal,63.965
Coal,Solid,75.571
Solid,Agriculture,0.882
Solid,Thermal generation,400.12
Solid,Industry,46.477
Thermal generation,Electricity grid,525.531
Thermal generation,Losses,787.129
Thermal generation,District heating,79.329
Nuclear,Thermal generation,839.978
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Agricultural 'waste'"));
    assert!(output.contains("Thermal generation"));
    assert!(output.contains("839.978"));
    assert!(output.contains("Electricity grid"));

    // Stage ordering: sources render before downstream nodes' flows
    let first_bio = output.find("Bio-conversion").unwrap();
    let thermal_flow = output.find("Thermal generation ").unwrap();
    assert!(first_bio < thermal_flow);
}

// =============================================================================
// Frontmatter config (parse-and-ignore) as in the docs example
// =============================================================================

#[test]
fn test_frontmatter_config_tolerated() {
    let input = r#"---
config:
  sankey:
    showValues: false
---
sankey

A,B,5
"#;
    let output = render(input).unwrap();
    assert!(output.contains('A'));
    assert!(output.contains('B'));
}

// =============================================================================
// Character set handling
// =============================================================================

#[test]
fn test_ascii_style_is_pure_ascii() {
    let input = "sankey-beta\nSource,Target,10\nTarget,Sink,4\n";
    let output = render_with_style(input, CharacterSet::Ascii).unwrap();
    assert!(
        output.is_ascii(),
        "ascii output contained non-ascii: {output}"
    );
    assert!(output.contains('>'));
}

#[test]
fn test_unicode_style_uses_arrows() {
    let input = "sankey-beta\nSource,Target,10\n";
    let output = render_with_style(input, CharacterSet::Unicode).unwrap();
    assert!(output.contains('▶'));
}

// =============================================================================
// Error handling
// =============================================================================

#[test]
fn test_wrong_column_count_is_error() {
    assert!(render("sankey-beta\nA,B\n").is_err());
    assert!(render("sankey-beta\nA,B,1,extra\n").is_err());
}

#[test]
fn test_non_numeric_value_is_error() {
    assert!(render("sankey-beta\nA,B,lots\n").is_err());
}

#[test]
fn test_circular_link_is_error() {
    let err = render("sankey-beta\nA,B,1\nB,A,1\n").unwrap_err();
    assert!(err.to_string().contains("circular"));
}

// =============================================================================
// Totals
// =============================================================================

#[test]
fn test_node_totals_are_summed() {
    let input = "sankey-beta\nA,C,1.5\nB,C,2.5\n";
    let output = render(input).unwrap();
    assert!(output.contains("Node totals"));
    // C receives 1.5 + 2.5 = 4
    let c_line = output
        .lines()
        .find(|l| l.trim_start().starts_with('C') && l.contains("in "))
        .unwrap();
    assert!(c_line.contains('4'), "expected total 4 in: {c_line}");
}
