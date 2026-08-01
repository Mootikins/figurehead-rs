//! Mermaid parity integration tests for the radar diagram plugin
//!
//! Each test uses real examples from the mermaid.js documentation
//! (packages/mermaid/src/docs/syntax/radar.md) and verifies the full
//! Input -> Detector -> Parser -> Renderer pipeline.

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
// Grades doc example (frontmatter title, two axis lines, max/min)
// =============================================================================

#[test]
fn test_grades_doc_example() {
    let input = r#"---
title: "Grades"
---
radar-beta
  axis m["Math"], s["Science"], e["English"]
  axis h["History"], g["Geography"], a["Art"]
  curve a["Alice"]{85, 90, 80, 70, 75, 90}
  curve b["Bob"]{70, 75, 85, 80, 90, 85}

  max 100
  min 0
"#;
    let output = render(input).unwrap();
    for axis in ["Math", "Science", "English", "History", "Geography", "Art"] {
        assert!(output.contains(axis), "missing axis {axis} in: {output}");
    }
    assert!(output.contains("Alice"));
    assert!(output.contains("Bob"));
    assert!(output.contains("85"));
    // Axes render in declaration order
    let math = output.find("Math").unwrap();
    let art = output.find("Art").unwrap();
    assert!(math < art);
}

// =============================================================================
// Restaurant comparison doc example (title statement, graticule polygon)
// =============================================================================

#[test]
fn test_restaurant_doc_example() {
    let input = r#"radar-beta
  title Restaurant Comparison
  axis food["Food Quality"], service["Service"], price["Price"]
  axis ambiance["Ambiance"]

  curve a["Restaurant A"]{4, 3, 2, 4}
  curve b["Restaurant B"]{3, 4, 3, 3}
  curve c["Restaurant C"]{2, 3, 4, 2}
  curve d["Restaurant D"]{2, 2, 4, 3}

  graticule polygon
  max 5
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Restaurant Comparison"));
    assert!(output.contains("Food Quality"));
    assert!(output.contains("Ambiance"));
    assert!(output.contains("Restaurant D"));
    assert!(output.contains("Scale: 0 to 5"));
}

// =============================================================================
// Syntax doc example: bare ids, multiple curves
// =============================================================================

#[test]
fn test_bare_axis_ids() {
    let input = "radar-beta\naxis A, B, C, D, E\ncurve c1{1,2,3,4,5}\ncurve c2{5,4,3,2,1}\n";
    let output = render(input).unwrap();
    assert!(output.contains("c1"));
    assert!(output.contains("c2"));
    assert!(output.contains('A'));
    assert!(output.contains('E'));
}

// =============================================================================
// Detailed (axis-named) entries doc example
// =============================================================================

#[test]
fn test_detailed_entries_doc_example() {
    let input = r#"radar-beta
  axis axis1, axis2, axis3
  curve id1["Label1"]{1, 2, 3}
  curve id2["Label2"]{4, 5, 6}, id3{7, 8, 9}
  curve id4{ axis3: 30, axis1: 20, axis2: 10 }
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Label1"));
    assert!(output.contains("Label2"));
    assert!(output.contains("id3"));
    assert!(output.contains("id4"));
    // id4's axis1 value is 20: appears on the axis1 row
    let axis1_row = output.lines().find(|l| l.contains("axis1")).unwrap();
    assert!(axis1_row.contains("20"), "expected 20 in: {axis1_row}");
    let axis3_row = output.lines().find(|l| l.contains("axis3")).unwrap();
    assert!(axis3_row.contains("30"), "expected 30 in: {axis3_row}");
}

// =============================================================================
// Options doc example
// =============================================================================

#[test]
fn test_options_doc_example() {
    let input = r#"radar-beta
  axis a, b
  curve c{1, 2}
  showLegend true
  max 100
  min 0
  graticule circle
  ticks 5
"#;
    let output = render(input).unwrap();
    assert!(output.contains("Scale: 0 to 100"));
}

#[test]
fn test_show_legend_false_hides_curve_names() {
    let input = "radar-beta\naxis a[\"Axis A\"]\ncurve c[\"My Curve\"]{3}\nshowLegend false\n";
    let output = render(input).unwrap();
    assert!(!output.contains("My Curve"));
    assert!(output.contains("Axis A"));
}

// =============================================================================
// Scale defaults: max defaults to data maximum, min to 0
// =============================================================================

#[test]
fn test_default_scale_from_data() {
    let input = "radar-beta\naxis a, b\ncurve c{2, 8}\n";
    let output = render(input).unwrap();
    assert!(output.contains("Scale: 0 to 8"));
}

// =============================================================================
// Character set handling
// =============================================================================

#[test]
fn test_ascii_style_is_pure_ascii() {
    let input = "radar-beta\ntitle T\naxis a[\"Axis\"]\ncurve c[\"Curve\"]{3}\nmax 5\n";
    let output = render_with_style(input, CharacterSet::Ascii).unwrap();
    assert!(
        output.is_ascii(),
        "ascii output contained non-ascii: {output}"
    );
    assert!(output.contains('#'));
}

#[test]
fn test_unicode_style_uses_blocks() {
    let input = "radar-beta\naxis a\ncurve c{3}\nmax 5\n";
    let output = render_with_style(input, CharacterSet::Unicode).unwrap();
    assert!(output.contains('█'));
}

// =============================================================================
// Error handling
// =============================================================================

#[test]
fn test_unknown_axis_reference_is_error() {
    assert!(render("radar-beta\naxis a\ncurve c{ missing: 1 }\n").is_err());
}

#[test]
fn test_invalid_statement_is_error() {
    assert!(render("radar-beta\nnot a statement\n").is_err());
}
