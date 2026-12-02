//! Integration tests for mermaid xychart parity
//!
//! Examples taken from mermaid docs (packages/mermaid/src/docs/syntax/xyChart.md)
//! and the upstream jison grammar.

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::xychart::XyChartPipeline;

fn render(input: &str) -> String {
    XyChartPipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .expect("xychart should render")
}

fn render_ascii(input: &str) -> String {
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..Default::default()
    };
    XyChartPipeline
        .render(input, &config, &mut Diagnostics::default())
        .expect("xychart should render in ascii")
}

const SALES_REVENUE: &str = r#"xychart
    title "Sales Revenue"
    x-axis [jan, feb, mar, apr, may, jun, jul, aug, sep, oct, nov, dec]
    y-axis "Revenue (in $)" 4000 --> 11000
    bar [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
    line [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
"#;

#[test]
fn doc_example_sales_revenue() {
    let out = render(SALES_REVENUE);
    assert!(out.contains("Sales Revenue"), "missing title:\n{out}");
    assert!(out.contains("Revenue (in $)"), "missing y title:\n{out}");
    // Explicit y range endpoints appear as tick labels
    assert!(out.contains("11000"), "missing y max tick:\n{out}");
    assert!(out.contains("4000"), "missing y min tick:\n{out}");
    // Category labels
    for month in ["jan", "may", "dec"] {
        assert!(out.contains(month), "missing category {month}:\n{out}");
    }
    // Bars and line markers present
    assert!(out.contains('█'), "missing bar glyphs:\n{out}");
    assert!(out.contains('●'), "missing line markers:\n{out}");
}

#[test]
fn doc_example_simplest_line() {
    // "The only two things required are the chart name and one data set."
    let out = render("xychart\n    line [+1.3, .6, 2.4, -.34]");
    assert!(out.contains('●'), "missing line markers:\n{out}");
    // Auto y range derived from data: min/max appear as ticks
    assert!(out.contains("2.4"), "missing auto max tick:\n{out}");
    assert!(out.contains("-0.34"), "missing auto min tick:\n{out}");
}

#[test]
fn xychart_beta_header_accepted() {
    let out = render("xychart-beta\n    bar [1, 2, 3]");
    assert!(out.contains('█'), "missing bars:\n{out}");
}

#[test]
fn title_without_quotes() {
    let out = render("xychart\n    title Revenue\n    bar [10, 20]");
    assert!(out.contains("Revenue"), "missing unquoted title:\n{out}");
}

#[test]
fn numeric_x_axis_range() {
    let out = render("xychart\n    x-axis 0 --> 30\n    line [5, 10, 20, 30]");
    // Evenly spaced numeric labels derived from the range
    assert!(out.contains('0'), "missing range start label:\n{out}");
    assert!(out.contains("30"), "missing range end label:\n{out}");
    assert!(out.contains('●'), "missing markers:\n{out}");
}

#[test]
fn x_axis_title_with_band_data() {
    let out = render(
        "xychart\n    x-axis \"months of year\" [jan, \"cold feb\", mar]\n    bar [3, 1, 2]",
    );
    assert!(out.contains("months of year"), "missing x title:\n{out}");
    assert!(out.contains("jan"), "missing category:\n{out}");
    assert!(out.contains("cold"), "missing quoted category:\n{out}");
}

#[test]
fn y_axis_title_only_auto_range() {
    let out = render("xychart\n    y-axis \"Price in dollars\"\n    bar [12, 44, 27]");
    assert!(out.contains("Price in dollars"), "missing y title:\n{out}");
    assert!(out.contains("44"), "missing auto max tick:\n{out}");
}

#[test]
fn multiple_datasets_doc_example() {
    // From "Setting Colors for Lines and Bars" doc example (color config stripped)
    let input = r#"xychart
title "Different Colors in xyChart"
x-axis "categoriesX" ["Category 1", "Category 2", "Category 3", "Category 4"]
y-axis "valuesY" 0 --> 50
%% Black line
line [10,20,30,40]
%% Blue bar
bar [20,30,25,35]
%% Green bar
bar [15,25,20,30]
%% Red line
line [5,15,25,35]
"#;
    let out = render(input);
    assert!(out.contains("Different Colors in xyChart"), "{out}");
    assert!(out.contains("Category 1"), "missing categories:\n{out}");
    // Two bar datasets get distinct fills
    assert!(out.contains('█'), "missing first bar fill:\n{out}");
    assert!(out.contains('▓'), "missing second bar fill:\n{out}");
    // Two line datasets get distinct markers
    assert!(out.contains('●'), "missing first line marker:\n{out}");
    assert!(out.contains('○'), "missing second line marker:\n{out}");
    // Legend describes all four datasets
    assert!(out.contains("bar 1"), "missing legend entry:\n{out}");
    assert!(out.contains("line 2"), "missing legend entry:\n{out}");
}

#[test]
fn named_datasets_appear_in_legend() {
    let out = render("xychart\n    line \"revenue\" [10, 20, 30]\n    bar profit [5, 15, 25]");
    assert!(out.contains("revenue"), "missing named line legend:\n{out}");
    assert!(out.contains("profit"), "missing named bar legend:\n{out}");
}

#[test]
fn horizontal_orientation() {
    let input = "xychart horizontal\n    x-axis [alpha, beta, gamma]\n    bar [4, 8, 2]";
    let out = render(input);
    assert!(out.contains("alpha"), "missing category:\n{out}");
    assert!(out.contains('█'), "missing horizontal bars:\n{out}");
    // Values annotated at end of bars
    assert!(out.contains('8'), "missing value annotation:\n{out}");
    // alpha's bar row and beta's bar row are separate lines
    let alpha_line = out.lines().find(|l| l.contains("alpha")).unwrap();
    let beta_line = out.lines().find(|l| l.contains("beta")).unwrap();
    assert_ne!(alpha_line, beta_line);
}

#[test]
fn ascii_character_set_is_pure_ascii() {
    let out = render_ascii(SALES_REVENUE);
    assert!(out.is_ascii(), "output must be pure ASCII:\n{out}");
    assert!(out.contains('#'), "missing ascii bar fill:\n{out}");
    assert!(out.contains('*'), "missing ascii line marker:\n{out}");
}

#[test]
fn ascii_horizontal_is_pure_ascii() {
    let out =
        render_ascii("xychart horizontal\n    x-axis [a, b]\n    bar [1, 2]\n    line [2, 1]");
    assert!(out.is_ascii(), "output must be pure ASCII:\n{out}");
}

#[test]
fn vertical_keyword_accepted() {
    let out = render("xychart vertical\n    bar [1, 2, 3]");
    assert!(out.contains('█'), "{out}");
}

#[test]
fn tolerates_comments_blank_lines_crlf_and_indentation() {
    let input = "\r\n%% leading comment\r\n  xychart\r\n\r\n   %% another\r\n   title \"T\"\r\n   bar [1, 2] %% trailing comment\r\n";
    let out = render(input);
    assert!(out.contains('T'), "{out}");
    assert!(out.contains('█'), "{out}");
}

#[test]
fn tolerates_yaml_frontmatter() {
    let input = "---\nconfig:\n  themeVariables:\n    xyChart:\n      titleColor: '#ff0000'\n---\nxychart\n    title \"Themed\"\n    bar [1, 2, 3]";
    let out = render(input);
    assert!(out.contains("Themed"), "{out}");
}

#[test]
fn gracefully_ignores_acc_title_and_descr() {
    let input = "xychart\naccTitle: Accessible Title\naccDescr: Accessible Description\naccDescr {\n  multi line\n  description\n}\nbar [1, 2]";
    let out = render(input);
    assert!(out.contains('█'), "{out}");
    assert!(!out.contains("Accessible Title"), "{out}");
}

#[test]
fn semicolon_statement_separators() {
    let out = render("xychart; title \"Semi\"; bar [3, 1, 2]");
    assert!(out.contains("Semi"), "{out}");
    assert!(out.contains('█'), "{out}");
}

#[test]
fn negative_values_auto_range() {
    let out = render("xychart\n    bar [2.3, 45, .98, -3.4]");
    assert!(out.contains("45"), "missing max tick:\n{out}");
    assert!(out.contains("-3.4"), "missing min tick:\n{out}");
}

#[test]
fn single_data_point() {
    let out = render("xychart\n    bar [42]");
    assert!(out.contains('█'), "{out}");
    assert!(out.contains("42"), "{out}");
}

#[test]
fn equal_values_do_not_crash() {
    let out = render("xychart\n    line [5, 5, 5]");
    assert!(out.contains('●'), "{out}");
}

#[test]
fn invalid_statement_is_an_error() {
    let config = RenderConfig::default();
    let result = XyChartPipeline.render(
        "xychart\n    this is not valid\n",
        &config,
        &mut Diagnostics::default(),
    );
    assert!(result.is_err());
}

#[test]
fn no_data_is_an_error() {
    let config = RenderConfig::default();
    let result = XyChartPipeline.render(
        "xychart\n    title \"Empty\"\n",
        &config,
        &mut Diagnostics::default(),
    );
    assert!(result.is_err());
}

#[test]
fn orchestrator_dispatches_xychart() {
    let out = figurehead::render(SALES_REVENUE).expect("orchestrator should route xychart");
    assert!(out.contains("Sales Revenue"), "{out}");
    assert!(out.contains('█'), "{out}");
}

#[test]
fn detection_confidence() {
    assert!(XyChartPipeline.confidence("xychart\n bar [1]") > 0.5);
    assert!(XyChartPipeline.confidence("xychart-beta\n bar [1]") > 0.5);
    assert!(XyChartPipeline.confidence("%% comment\nxychart\n bar [1]") > 0.5);
    assert_eq!(XyChartPipeline.confidence("graph LR; A-->B"), 0.0);
}

#[test]
fn more_values_than_categories() {
    // Extra points beyond the declared categories still render
    let out = render("xychart\n    x-axis [a, b]\n    bar [1, 2, 3]");
    assert!(out.contains('█'), "{out}");
    assert!(out.contains('a'), "{out}");
}

#[test]
fn line_overlays_bar() {
    // Line markers drawn on top of the bar columns
    let out = render("xychart\n    bar [10, 20, 30]\n    line [10, 20, 30]");
    assert!(out.contains('█'), "{out}");
    assert!(out.contains('●'), "{out}");
}
