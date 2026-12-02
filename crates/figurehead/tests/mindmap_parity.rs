//! Integration tests for mindmap diagram parity with mermaid.js
//!
//! Examples taken from mermaid docs: packages/mermaid/src/docs/syntax/mindmap.md

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::mindmap::MindmapPipeline;

fn render(input: &str) -> String {
    let pipeline = MindmapPipeline;
    pipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("mindmap render failed: {e}\ninput:\n{input}"))
}

fn render_ascii(input: &str) -> String {
    let pipeline = MindmapPipeline;
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..Default::default()
    };
    pipeline
        .render(input, &config, &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("mindmap render failed: {e}\ninput:\n{input}"))
}

// ---------------------------------------------------------------------------
// Basic hierarchy
// ---------------------------------------------------------------------------

#[test]
fn simple_hierarchy_renders_all_nodes() {
    let out = render("mindmap\n    Root\n        A\n            B\n            C\n");
    assert!(out.contains("Root"), "missing Root in:\n{out}");
    assert!(out.contains('A'), "missing A in:\n{out}");
    assert!(out.contains('B'), "missing B in:\n{out}");
    assert!(out.contains('C'), "missing C in:\n{out}");
}

#[test]
fn root_is_leftmost_and_children_branch_right() {
    let out = render("mindmap\n  Root\n    A\n    B\n");
    // Use char columns, not byte offsets: connector glyphs are multi-byte.
    let char_col = |needle: char| -> usize {
        out.lines()
            .find_map(|l| l.chars().position(|c| c == needle))
            .unwrap_or_else(|| panic!("{needle:?} not found in:\n{out}"))
    };
    let root_col = char_col('R');
    let a_col = char_col('A');
    let b_col = char_col('B');
    assert!(root_col < a_col, "Root should be left of A:\n{out}");
    assert!(root_col < b_col, "Root should be left of B:\n{out}");
    // Siblings align at the same column
    assert_eq!(a_col, b_col, "siblings should align:\n{out}");
}

#[test]
fn doc_main_example_renders() {
    let input = r#"mindmap
  root((mindmap))
    Origins
      Long history
      ::icon(fa fa-book)
      Popularisation
        British popular psychology author Tony Buzan
    Research
      On effectiveness<br/>and features
      On Automatic creation
        Uses
            Creative techniques
            Strategic planning
            Argument mapping
    Tools
      Pen and paper
      Mermaid
"#;
    let out = render(input);
    for label in [
        "mindmap",
        "Origins",
        "Long history",
        "Popularisation",
        "Research",
        "Uses",
        "Creative techniques",
        "Strategic planning",
        "Argument mapping",
        "Tools",
        "Pen and paper",
        "Mermaid",
    ] {
        assert!(out.contains(label), "missing {label:?} in:\n{out}");
    }
    // icon decoration is parse-and-ignore
    assert!(
        !out.contains("fa fa-book"),
        "icon leaked into output:\n{out}"
    );
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

#[test]
fn square_shape_uses_square_corners() {
    let out = render("mindmap\n    id[I am a square]\n");
    assert!(out.contains("I am a square"), "{out}");
    assert!(
        out.contains('┌') && out.contains('┘'),
        "square borders:\n{out}"
    );
}

#[test]
fn rounded_shape_uses_rounded_corners() {
    let out = render("mindmap\n    id(I am a rounded square)\n");
    assert!(out.contains("I am a rounded square"), "{out}");
    assert!(
        out.contains('╭') && out.contains('╯'),
        "rounded borders:\n{out}"
    );
}

#[test]
fn circle_shape_uses_double_border() {
    let out = render("mindmap\n    id((I am a circle))\n");
    assert!(out.contains("I am a circle"), "{out}");
    assert!(
        out.contains('╔') && out.contains('╝'),
        "double borders:\n{out}"
    );
}

#[test]
fn bang_shape_renders() {
    let out = render("mindmap\n    id))I am a bang((\n");
    assert!(out.contains("I am a bang"), "{out}");
}

#[test]
fn cloud_shape_renders() {
    let out = render("mindmap\n    id)I am a cloud(\n");
    assert!(out.contains("I am a cloud"), "{out}");
    assert!(out.contains('~'), "cloud hint:\n{out}");
}

#[test]
fn hexagon_shape_renders() {
    let out = render("mindmap\n    id{{I am a hexagon}}\n");
    assert!(out.contains("I am a hexagon"), "{out}");
    assert!(
        out.contains('/') && out.contains('\\'),
        "hexagon hint:\n{out}"
    );
}

#[test]
fn default_shape_is_plain_text() {
    let out = render("mindmap\n    I am the default shape\n");
    assert!(out.contains("I am the default shape"), "{out}");
    assert!(
        !out.contains('┌'),
        "default shape should be borderless:\n{out}"
    );
}

#[test]
fn shape_ids_are_not_rendered() {
    let out = render("mindmap\n    myid[Label text]\n");
    assert!(out.contains("Label text"), "{out}");
    assert!(!out.contains("myid"), "id should not render:\n{out}");
}

// ---------------------------------------------------------------------------
// Decorations: icons and classes (parse-and-ignore)
// ---------------------------------------------------------------------------

#[test]
fn icon_decorations_are_ignored() {
    let input = "mindmap\n    Root\n        A\n        ::icon(fa fa-book)\n        B(B)\n        ::icon(mdi mdi-skull-outline)\n";
    let out = render(input);
    assert!(out.contains("Root") && out.contains('A') && out.contains('B'));
    assert!(!out.contains("fa-book"), "{out}");
    assert!(!out.contains("mdi"), "{out}");
}

#[test]
fn class_decorations_are_ignored() {
    let input =
        "mindmap\n    Root\n        A[A]\n        :::urgent large\n        B(B)\n        C\n";
    let out = render(input);
    assert!(out.contains("Root"));
    assert!(!out.contains("urgent"), "{out}");
}

#[test]
fn inline_class_after_shape_is_ignored() {
    let out = render("mindmap\n    Root\n        A[A]:::urgent\n");
    assert!(out.contains("Root"));
    assert!(!out.contains("urgent"), "{out}");
}

// ---------------------------------------------------------------------------
// Unclear (relative) indentation
// ---------------------------------------------------------------------------

#[test]
fn fuzzy_indentation_attaches_to_nearest_shallower_parent() {
    // From the docs: C is neither deeper than B nor aligned with it, so it
    // becomes a sibling of B under A.
    let fuzzy = render("mindmap\n    Root\n        A\n            B\n          C\n");
    let clean = render("mindmap\n    Root\n        A\n            B\n            C\n");
    assert_eq!(fuzzy, clean, "fuzzy:\n{fuzzy}\nclean:\n{clean}");
}

#[test]
fn root_may_be_indented() {
    let out = render("mindmap\n  Root\n    A\n");
    assert!(out.contains("Root") && out.contains('A'));
}

// ---------------------------------------------------------------------------
// Markdown strings and line breaks
// ---------------------------------------------------------------------------

#[test]
fn markdown_strings_render_without_markup() {
    let input = "mindmap\n    id1[\"`**Root** with\na second line\nUnicode works too: 🤓`\"]\n      id2[\"`The dog in **the** hog... a *very long text* that wraps to a new line`\"]\n      id3[Regular labels still works]\n";
    let out = render(input);
    assert!(out.contains("Root with"), "{out}");
    assert!(out.contains("a second line"), "{out}");
    assert!(out.contains("🤓"), "{out}");
    assert!(out.contains("The dog in the hog"), "{out}");
    assert!(out.contains("Regular labels still works"), "{out}");
    assert!(!out.contains('`'), "backticks leaked:\n{out}");
    assert!(!out.contains("**"), "bold markers leaked:\n{out}");
}

#[test]
fn br_tags_split_label_lines() {
    let out = render("mindmap\n    Root\n      On effectiveness<br/>and features\n");
    assert!(out.contains("On effectiveness"), "{out}");
    assert!(out.contains("and features"), "{out}");
    assert!(!out.contains("<br"), "{out}");
    // The two fragments are on different lines
    let eff_line = out.lines().position(|l| l.contains("On effectiveness"));
    let feat_line = out.lines().position(|l| l.contains("and features"));
    assert_ne!(eff_line, feat_line, "{out}");
}

#[test]
fn quoted_labels_render_without_quotes() {
    let out = render("mindmap\n    id[\"quoted label\"]\n");
    assert!(out.contains("quoted label"), "{out}");
    assert!(!out.contains('"'), "{out}");
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[test]
fn two_roots_is_an_error() {
    let pipeline = MindmapPipeline;
    let result = pipeline.render(
        "mindmap\nRoot\nRoot2\n",
        &RenderConfig::default(),
        &mut Diagnostics::default(),
    );
    assert!(result.is_err(), "two roots must be rejected");
    let msg = result.unwrap_err().to_string();
    assert!(msg.to_lowercase().contains("root"), "{msg}");
}

#[test]
fn empty_mindmap_is_an_error() {
    let pipeline = MindmapPipeline;
    let result = pipeline.render(
        "mindmap\n",
        &RenderConfig::default(),
        &mut Diagnostics::default(),
    );
    assert!(result.is_err(), "empty mindmap must be rejected");
}

// ---------------------------------------------------------------------------
// Input tolerance
// ---------------------------------------------------------------------------

#[test]
fn tolerates_comments_blank_lines_and_crlf() {
    let input =
        "%% leading comment\r\n\r\nmindmap\r\n  %% inner comment\r\n  Root\r\n\r\n    A\r\n";
    let out = render(input);
    assert!(out.contains("Root") && out.contains('A'), "{out}");
    assert!(!out.contains("comment"), "{out}");
}

#[test]
fn tolerates_yaml_frontmatter() {
    let input =
        "---\ntitle: My mindmap\nconfig:\n  layout: tidy-tree\n---\nmindmap\n  Root\n    A\n";
    let out = render(input);
    assert!(out.contains("Root") && out.contains('A'), "{out}");
    assert!(!out.contains("tidy-tree"), "{out}");
}

#[test]
fn tolerates_trailing_whitespace_lines() {
    let out = render("mindmap\n  Root\n    A\n   \n\t\n");
    assert!(out.contains("Root") && out.contains('A'), "{out}");
}

// ---------------------------------------------------------------------------
// Character sets
// ---------------------------------------------------------------------------

#[test]
fn ascii_mode_emits_only_ascii_structure() {
    let input = "mindmap\n  root((The Root))\n    A[Sq]\n    B(Rnd)\n    C{{Hex}}\n    D)Cloud(\n    E))Bang((\n    Plain\n";
    let out = render_ascii(input);
    assert!(out.is_ascii(), "non-ascii chars in ascii mode:\n{out}");
    for label in ["The Root", "Sq", "Rnd", "Hex", "Cloud", "Bang", "Plain"] {
        assert!(out.contains(label), "missing {label:?} in:\n{out}");
    }
}

#[test]
fn unicode_mode_uses_box_drawing_connectors() {
    let out = render("mindmap\n  Root\n    A\n    B\n");
    assert!(
        out.contains('├') || out.contains('┬') || out.contains('└'),
        "expected branch connectors:\n{out}"
    );
}

// ---------------------------------------------------------------------------
// Orchestrator routing
// ---------------------------------------------------------------------------

#[test]
fn mindmap_routes_through_public_render() {
    let out = figurehead::render("mindmap\n  Root\n    A\n    B\n").unwrap();
    assert!(
        out.contains("Root") && out.contains('A') && out.contains('B'),
        "{out}"
    );
}

// ---------------------------------------------------------------------------
// Header variants
// ---------------------------------------------------------------------------

#[test]
fn detection_confidence() {
    let pipeline = MindmapPipeline;
    assert!(pipeline.confidence("mindmap\n  Root\n") > 0.5);
    assert!(pipeline.confidence("graph LR; A-->B") < 0.1);
    assert_eq!(pipeline.name(), "mindmap");
}

#[test]
fn single_root_only_renders_box() {
    let out = render("mindmap\n  root((mindmap is fun))\n");
    assert!(out.contains("mindmap is fun"), "{out}");
}
