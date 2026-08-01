//! Parity tests for the treemap diagram plugin
//!
//! Uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/treemap.md).

use figurehead::core::{CharacterSet, RenderConfig};
use figurehead::plugins::orchestrator::Orchestrator;

fn convert(input: &str) -> anyhow::Result<String> {
    Orchestrator::with_all_plugins().process(input)
}

fn convert_with_style(input: &str, style: CharacterSet) -> anyhow::Result<String> {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    Orchestrator::all_plugins(config).process(input)
}

// ---------------------------------------------------------------------------
// Doc examples
// ---------------------------------------------------------------------------

const BASIC: &str = r#"treemap-beta
"Category A"
    "Item A1": 10
    "Item A2": 20
"Category B"
    "Item B1": 15
    "Item B2": 25
"#;

#[test]
fn doc_basic_treemap() {
    let out = convert(BASIC).unwrap();
    for label in [
        "Category A",
        "Item A1",
        "Item A2",
        "Category B",
        "Item B1",
        "Item B2",
    ] {
        assert!(out.contains(label), "missing {label} in:\n{out}");
    }
    for value in ["10", "20", "15", "25"] {
        assert!(out.contains(value), "missing value {value} in:\n{out}");
    }
}

#[test]
fn doc_syntax_example() {
    let input = r#"treemap-beta
"Section 1"
    "Leaf 1.1": 12
    "Section 1.2"
      "Leaf 1.2.1": 12
"Section 2"
    "Leaf 2.1": 20
    "Leaf 2.2": 25
"#;
    let out = convert(input).unwrap();
    for label in ["Section 1", "Leaf 1.1", "Section 1.2", "Section 2"] {
        assert!(out.contains(label), "missing {label} in:\n{out}");
    }
}

#[test]
fn doc_hierarchical_treemap() {
    let input = r#"treemap-beta
"Products"
    "Electronics"
        "Phones": 50
        "Computers": 30
        "Accessories": 20
    "Clothing"
        "Men's": 40
        "Women's": 40
"#;
    let out = convert(input).unwrap();
    for label in ["Products", "Electronics", "Phones", "Clothing", "Women's"] {
        assert!(out.contains(label), "missing {label} in:\n{out}");
    }
    // Section totals are computed from leaves (d3 sum semantics).
    assert!(out.contains("180"), "missing Products total in:\n{out}");
    assert!(out.contains("100"), "missing Electronics total in:\n{out}");
}

#[test]
fn doc_styling_example_classes_ignored() {
    let input = r#"treemap-beta
"Section 1"
    "Leaf 1.1": 12
    "Section 1.2":::class1
      "Leaf 1.2.1": 12
"Section 2"
    "Leaf 2.1": 20:::class1
    "Leaf 2.2": 25
    "Leaf 2.3": 12

classDef class1 fill:red,color:blue,stroke:#FFD600;
"#;
    let out = convert(input).unwrap();
    assert!(
        out.contains("Section 1.2"),
        "missing styled section:\n{out}"
    );
    assert!(out.contains("Leaf 2.1"), "missing styled leaf:\n{out}");
    assert!(!out.contains("class1"), "class leaked into output:\n{out}");
    assert!(!out.contains(":::"), "selector leaked into output:\n{out}");
}

#[test]
fn doc_classdef_important_example() {
    let input = r#"treemap-beta
"Main"
    "A": 20
    "B":::important
        "B1": 10
        "B2": 15
    "C": 5

classDef important fill:#f96,stroke:#333,stroke-width:2px;
"#;
    let out = convert(input).unwrap();
    for label in ["Main", "B1", "B2"] {
        assert!(out.contains(label), "missing {label} in:\n{out}");
    }
    assert!(!out.contains("important"), "classDef leaked:\n{out}");
}

#[test]
fn doc_theme_frontmatter_example() {
    let input = r#"---
config:
    theme: 'forest'
---
treemap-beta
"Category A"
    "Item A1": 10
    "Item A2": 20
"Category B"
    "Item B1": 15
    "Item B2": 25
"#;
    let out = convert(input).unwrap();
    assert!(out.contains("Item A1"), "missing Item A1 in:\n{out}");
}

#[test]
fn doc_budget_example_value_formatting() {
    let input = r#"treemap-beta
"Budget"
    "Operations"
        "Salaries": 700000
        "Equipment": 200000
        "Supplies": 100000
    "Marketing"
        "Advertising": 400000
        "Events": 100000
"#;
    let out = convert(input).unwrap();
    assert!(out.contains("Budget"), "missing Budget in:\n{out}");
    // Default valueFormat is ',' — thousands separators.
    assert!(
        out.contains("700,000") || out.contains("Salaries"),
        "missing Salaries in:\n{out}"
    );
    assert!(
        out.contains("1,500,000"),
        "missing grouped total in:\n{out}"
    );
}

#[test]
fn doc_market_share_decimal_values() {
    let input = r#"treemap-beta
"Market Share"
    "Company A": 0.35
    "Company B": 0.25
    "Company C": 0.15
    "Others": 0.25
"#;
    let out = convert(input).unwrap();
    for label in ["Company A", "Company B", "0.35"] {
        assert!(out.contains(label), "missing {label} in:\n{out}");
    }
}

// ---------------------------------------------------------------------------
// Rendering properties
// ---------------------------------------------------------------------------

#[test]
fn bare_treemap_keyword_is_accepted() {
    let out = convert("treemap\n\"A\"\n    \"A1\": 5\n").unwrap();
    assert!(out.contains("A1"), "missing A1 in:\n{out}");
}

#[test]
fn ascii_mode_is_pure_ascii() {
    let out = convert_with_style(BASIC, CharacterSet::Ascii).unwrap();
    assert!(out.is_ascii(), "non-ascii chars in ascii mode:\n{out}");
    assert!(out.contains('+'), "missing ascii borders:\n{out}");
}

#[test]
fn unicode_mode_uses_box_drawing() {
    let out = convert_with_style(BASIC, CharacterSet::Unicode).unwrap();
    assert!(
        out.contains('┌') && out.contains('─'),
        "missing box chars:\n{out}"
    );
}

#[test]
fn area_is_proportional_to_value() {
    // Category B (40) must get a wider column than Category A (30).
    let out = convert(BASIC).unwrap();
    let first_line = out.lines().find(|l| l.contains("Category A")).unwrap();
    let chars: Vec<char> = first_line.chars().collect();
    let char_pos = |needle: &str| -> usize {
        let pattern: Vec<char> = needle.chars().collect();
        chars
            .windows(pattern.len())
            .position(|w| w == pattern.as_slice())
            .unwrap_or_else(|| panic!("{needle} not on line: {first_line}"))
    };
    let a_start = char_pos("Category A");
    let b_start = char_pos("Category B");
    let a_width = b_start - a_start;
    let b_width = chars.len() - b_start;
    assert!(
        b_width > a_width,
        "B ({b_width}) should be wider than A ({a_width}):\n{out}"
    );
}

#[test]
fn output_fits_in_78_columns() {
    use unicode_width::UnicodeWidthStr;
    let out = convert(BASIC).unwrap();
    for line in out.lines() {
        assert!(line.width() <= 78, "line exceeds 78 cols: '{line}'\n{out}");
    }
}

#[test]
fn output_height_is_bounded() {
    let mut input = String::from("treemap-beta\n");
    for s in 0..6 {
        input.push_str(&format!("\"Section {s}\"\n"));
        for l in 0..6 {
            input.push_str(&format!("    \"Leaf {s}-{l}\": {}\n", l + 1));
        }
    }
    let out = convert(&input).unwrap();
    // 24 rows of map plus legend lines; the map itself must stay bounded.
    let map_lines = out
        .lines()
        .take_while(|l| !l.starts_with("Legend:"))
        .filter(|l| !l.is_empty())
        .count();
    assert!(map_lines <= 24, "map too tall ({map_lines} lines):\n{out}");
}

#[test]
fn tiny_regions_merge_with_legend() {
    let mut input = String::from("treemap-beta\n\"S\"\n");
    for i in 0..40 {
        input.push_str(&format!("    \"Leaf number {i}\": {}\n", i + 1));
    }
    let out = convert(&input).unwrap();
    assert!(out.contains("Legend:"), "missing legend:\n{out}");
    // Legend entries carry values.
    assert!(
        out.lines()
            .any(|l| l.trim_start().starts_with("Leaf number") && l.contains(':')),
        "legend has no value entries:\n{out}"
    );
}

#[test]
fn title_statement_is_rendered() {
    let out = convert("treemap-beta\ntitle My Treemap\n\"A\": 5\n").unwrap();
    assert!(out.contains("My Treemap"), "missing title:\n{out}");
}

#[test]
fn comments_and_blank_lines_tolerated() {
    let input = "%% comment\ntreemap-beta\n%% another\n\n\"A\"\n    \"A1\": 3 %% inline\n";
    let out = convert(input).unwrap();
    assert!(out.contains("A1"), "missing A1 in:\n{out}");
}

#[test]
fn crlf_input_is_tolerated() {
    let input = "treemap-beta\r\n\"A\"\r\n    \"A1\": 3\r\n";
    let out = convert(input).unwrap();
    assert!(out.contains("A1"), "missing A1 in:\n{out}");
}

#[test]
fn invalid_statement_is_an_error() {
    assert!(convert("treemap-beta\nnot a quoted name\n").is_err());
}

#[test]
fn detection_via_orchestrator() {
    // Ensure the orchestrator routes treemap-beta to the treemap plugin and
    // not to another diagram type.
    let out = convert("treemap-beta\n\"Only\"\n    \"Child\": 1\n").unwrap();
    assert!(out.contains("Only"), "unexpected output:\n{out}");
}
