//! Integration tests for mermaid block diagram parity
//!
//! Examples taken from mermaid docs (packages/mermaid/src/docs/syntax/block.md)
//! and the upstream jison grammar (diagrams/block/parser/block.jison).

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::block::BlockPipeline;

fn render(input: &str) -> String {
    BlockPipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .expect("block diagram should render")
}

fn render_ascii(input: &str) -> String {
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..Default::default()
    };
    BlockPipeline
        .render(input, &config, &mut Diagnostics::default())
        .expect("block diagram should render in ascii")
}

/// Row index of the first output line containing `needle`
fn line_of(out: &str, needle: &str) -> usize {
    out.lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("missing '{needle}' in:\n{out}"))
}

#[test]
fn doc_example_simple_row() {
    // "block\n  a b c" produces a horizontal sequence of three blocks
    let out = render("block\n  a b c\n");
    let (a, b, c) = (
        line_of(&out, " a "),
        line_of(&out, " b "),
        line_of(&out, " c "),
    );
    assert_eq!(a, b, "a and b on the same row:\n{out}");
    assert_eq!(b, c, "b and c on the same row:\n{out}");
}

#[test]
fn doc_example_columns_wrap() {
    // columns 3 with four blocks: d wraps to a second row
    let out = render("block\n  columns 3\n  a b c d\n");
    assert!(
        line_of(&out, " d ") > line_of(&out, " a "),
        "d wraps below a:\n{out}"
    );
}

#[test]
fn doc_example_column_spans() {
    let out = render("block\n  columns 3\n  a[\"A label\"] b:2 c:2 d\n");
    assert!(out.contains("A label"), "labeled block:\n{out}");
    // b spans cols 2-3 of row 1; c spans cols 1-2 of row 2; d in col 3
    assert_eq!(line_of(&out, " b "), line_of(&out, "A label"));
    let (c, d) = (line_of(&out, " c "), line_of(&out, " d "));
    assert_eq!(c, d, "c and d share the second row:\n{out}");
}

#[test]
fn doc_example_composite_block() {
    let out = render("block\n    block\n      D\n    end\n    A[\"A: I am a wide one\"]\n");
    assert!(out.contains('╔'), "composite double frame:\n{out}");
    assert!(out.contains(" D "), "nested child:\n{out}");
    assert!(out.contains("A: I am a wide one"), "sibling label:\n{out}");
}

#[test]
fn doc_example_nested_grids() {
    let out = render(
        "block\n  columns 3\n  a:3\n  block:group1:2\n    columns 2\n    h i j k\n  end\n  g\n  block:group2:3\n    %% columns auto (default)\n    l m n o p q r\n  end\n",
    );
    for id in ["a", "h", "i", "j", "k", "g", "l", "r"] {
        assert!(out.contains(&format!(" {id} ")), "missing {id}:\n{out}");
    }
    // group1 wraps its 4 children into 2 columns: j below h
    assert!(line_of(&out, " j ") > line_of(&out, " h "), "wrap:\n{out}");
    // group2 is auto: l..r all on one row
    assert_eq!(
        line_of(&out, " l "),
        line_of(&out, " r "),
        "auto row:\n{out}"
    );
}

#[test]
fn doc_example_shapes_render() {
    for (decl, marker) in [
        ("id1(\"This is the text in the box\")", "╭"),
        ("id1([\"This is the text in the box\"])", "("),
        ("id1[[\"This is the text in the box\"]]", "│"),
        ("id1[(\"Database\")]", "├"),
        ("id1((\"This is the text in the circle\"))", "("),
        ("id1(((\"This is the text in the circle\")))", "(("),
        ("id1>\"This is the text in the box\"]", ">"),
        ("id1{\"This is the text in the box\"}", "<"),
        ("id1{{\"This is the text in the box\"}}", "/"),
        ("id1[/\"This is the text in the box\"/]", "/"),
        ("id1[\\\"This is the text in the box\"\\]", "\\"),
    ] {
        let out = render(&format!("block\n    {decl}\n"));
        assert!(
            out.contains("text in the") || out.contains("Database"),
            "{decl}:\n{out}"
        );
        assert!(out.contains(marker), "shape marker for {decl}:\n{out}");
    }
}

#[test]
fn doc_example_block_arrows() {
    let out = render(
        "block\n  blockArrowId<[\"Label\"]>(right)\n  blockArrowId2<[\"Label\"]>(left)\n  blockArrowId3<[\"Label\"]>(up)\n  blockArrowId4<[\"Label\"]>(down)\n  blockArrowId5<[\"Label\"]>(x)\n  blockArrowId6<[\"Label\"]>(y)\n  blockArrowId7<[\"Label\"]>(x, down)\n",
    );
    for glyph in ['▶', '◀', '▲', '▼'] {
        assert!(out.contains(glyph), "missing {glyph}:\n{out}");
    }
    assert!(out.contains("Label"), "arrow labels:\n{out}");
}

#[test]
fn doc_example_space_blocks() {
    let out = render("block\n  columns 3\n  a space b\n  c   d   e\n");
    let (a, b) = (line_of(&out, " a "), line_of(&out, " b "));
    assert_eq!(a, b, "a and b share row around the space:\n{out}");
    assert_eq!(
        line_of(&out, " c "),
        line_of(&out, " e "),
        "second row:\n{out}"
    );

    // space:num syntax
    let out = render("block\n  ida space:3 idb idc\n");
    assert!(out.contains("ida") && out.contains("idc"), "{out}");
}

#[test]
fn doc_example_basic_link() {
    let out = render("block\n  A space B\n  A-->B\n");
    assert!(out.contains('▶'), "arrowhead:\n{out}");
    let arrow_line = out.lines().find(|l| l.contains('▶')).unwrap();
    assert!(arrow_line.contains('─'), "edge line before head:\n{out}");
}

#[test]
fn doc_example_link_with_text() {
    let out = render("block\n  A space:2 B\n  A-- \"X\" -->B\n");
    assert!(out.contains('X'), "edge label:\n{out}");
    assert!(out.contains('▶'), "arrowhead:\n{out}");
}

#[test]
fn doc_intro_example_full() {
    let out = render(
        "block\ncolumns 1\n  db((\"DB\"))\n  blockArrowId6<[\"&nbsp;&nbsp;&nbsp;\"]>(down)\n  block:ID\n    A\n    B[\"A wide one in the middle\"]\n    C\n  end\n  space\n  D\n  ID --> D\n  C --> D\n  style B fill:#969,stroke:#333,stroke-width:4px\n",
    );
    assert!(out.contains("DB"), "circle label:\n{out}");
    assert!(
        out.contains("A wide one in the middle"),
        "wide label:\n{out}"
    );
    assert!(out.contains('╔'), "composite frame:\n{out}");
    // Vertical flow: DB above the composite, composite above D
    assert!(line_of(&out, "DB") < line_of(&out, "A wide one"), "{out}");
    assert!(line_of(&out, "A wide one") < line_of(&out, " D "), "{out}");
    // Block arrow and both edges point down
    assert!(out.matches('▼').count() >= 3, "down arrows:\n{out}");
}

#[test]
fn doc_example_styling_statements_ignored() {
    let out = render(
        "block\n  A space B\n  A-->B\n  classDef blue fill:#6e6ce6,stroke:#333,stroke-width:4px;\n  class A blue\n  style B fill:#bbf,stroke:#f66,stroke-width:2px,color:#fff,stroke-dasharray: 5 5\n",
    );
    assert!(out.contains(" A ") && out.contains(" B "), "{out}");
    assert!(out.contains('▶'), "{out}");
}

#[test]
fn doc_example_edge_declaring_styled_nodes() {
    let out = render(
        "block\n  id1 space id2\n  id1(\"Start\")-->id2(\"Stop\")\n  style id1 fill:#636,stroke:#333,stroke-width:4px\n  style id2 fill:#bbf,stroke:#f66,stroke-width:2px,color:#fff,stroke-dasharray: 5 5\n",
    );
    assert!(out.contains("Start") && out.contains("Stop"), "{out}");
    assert!(out.contains('╭'), "round shape from edge statement:\n{out}");
}

#[test]
fn doc_example_system_architecture() {
    let out = render(
        "block\n  columns 3\n  Frontend blockArrowId6<[\" \"]>(right) Backend\n  space:2 down<[\" \"]>(down)\n  Disk left<[\" \"]>(left) Database[(\"Database\")]\n\n  classDef front fill:#696,stroke:#333;\n  classDef back fill:#969,stroke:#333;\n  class Frontend front\n  class Backend,Database back\n",
    );
    for label in ["Frontend", "Backend", "Disk", "Database"] {
        assert!(out.contains(label), "missing {label}:\n{out}");
    }
    assert!(
        out.contains('▶') && out.contains('◀') && out.contains('▼'),
        "{out}"
    );
}

#[test]
fn doc_example_business_process_flow() {
    let out = render(
        "block\n  columns 3\n  Start((\"Start\")) space:2\n  down<[\" \"]>(down) space:2\n  Decision{{\"Make Decision\"}} right<[\"Yes\"]>(right) Process1[\"Process A\"]\n  downAgain<[\"No\"]>(down) space r3<[\"Done\"]>(down)\n  Process2[\"Process B\"] r2<[\"Done\"]>(right) End((\"End\"))\n\n  style Start fill:#969;\n  style End fill:#696;\n",
    );
    for label in ["Start", "Make Decision", "Process A", "Process B", "End"] {
        assert!(out.contains(label), "missing {label}:\n{out}");
    }
    for label in ["Yes", "No", "Done"] {
        assert!(out.contains(label), "missing arrow label {label}:\n{out}");
    }
}

#[test]
fn ascii_mode_stays_pure_ascii() {
    let out = render_ascii(
        "block\ncolumns 1\n  db((\"DB\"))\n  arrow<[\"go\"]>(down)\n  block:ID\n    A B\n  end\n  space\n  D\n  ID --> D\n",
    );
    assert!(out.is_ascii(), "non-ascii characters in ascii mode:\n{out}");
    assert!(out.contains('v'), "ascii down arrowhead:\n{out}");
    assert!(out.contains('+'), "ascii corners:\n{out}");
}

#[test]
fn tolerates_crlf_comments_and_frontmatter() {
    let out = render("---\ntitle: Demo\n---\r\n%% comment\r\nblock\r\n  a b\r\n%% another\r\n");
    assert!(out.contains(" a ") && out.contains(" b "), "{out}");
}

#[test]
fn block_beta_header_works() {
    let out = render("block-beta\n  columns 2\n  a b c\n");
    assert!(out.contains(" c "), "{out}");
}

#[test]
fn open_link_has_no_arrowhead() {
    let out = render("block\n  A space B\n  A --- B\n");
    assert!(!out.contains('▶'), "open link must not draw a head:\n{out}");
    assert!(out.contains('─'), "open link line:\n{out}");
}

#[test]
fn invalid_header_is_error() {
    assert!(BlockPipeline
        .render(
            "graph LR\n  A-->B\n",
            &RenderConfig::default(),
            &mut Diagnostics::default()
        )
        .is_err());
}

#[test]
fn block_labels_decode_entities_one_time() {
    let output = figurehead::render("block\n  a[\"&amp;lt; #quot;x#quot;\"]").unwrap();
    assert!(output.contains("&lt; \"x\""), "{output}");
}

#[test]
fn block_labels_change_decoded_line_breaks_to_spaces() {
    let output = figurehead::render("block\n  a[\"one&#10;two#13;three\"]").unwrap();
    assert!(output.contains("one two three"), "{output}");
}

#[test]
fn block_labels_accept_uppercase_breaks_and_keep_escaped_breaks() {
    let output = figurehead::render("block\n  a[\"one<BR>two &lt;br&gt; three\"]").unwrap();
    assert!(output.contains("one two <br> three"), "{output}");
}
