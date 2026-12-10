//! Mermaid parity integration tests for the flowchart plugin.
//!
//! Every example here is taken from (or closely modeled on) the mermaid.js
//! flowchart documentation (`packages/mermaid/src/docs/syntax/flowchart.md`).

use figurehead::core::{Database, Direction, EdgeType, NodeShape, Parser, Renderer};
use figurehead::plugins::flowchart::{FlowchartDatabase, FlowchartParser, FlowchartRenderer};

fn parse(input: &str) -> FlowchartDatabase {
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser
        .parse(input, &mut db)
        .unwrap_or_else(|e| panic!("parse failed for input:\n{}\nerror: {}", input, e));
    db
}

fn render(db: &FlowchartDatabase) -> String {
    FlowchartRenderer::new().render(db).unwrap()
}

// =========================================================================
// Quoted labels
// =========================================================================

#[test]
fn quoted_node_label_with_parens() {
    // From mermaid docs: id1["This is the (text) in the box"]
    let db = parse("flowchart LR\n    id1[\"This is the (text) in the box\"]");
    assert_eq!(
        db.get_node("id1").unwrap().label,
        "This is the (text) in the box"
    );
}

#[test]
fn quoted_edge_label() {
    let db = parse("flowchart LR\n    A -->|\"quoted (label)\"| B");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].label, Some("quoted (label)".to_string()));
}

#[test]
fn quoted_label_with_semicolon_and_comma() {
    let db = parse("flowchart LR\n    A[\"a;b,c\"] --> B");
    assert_eq!(db.get_node("A").unwrap().label, "a;b,c");
}

#[test]
fn entity_codes_decoded() {
    // From mermaid docs: A["A double quote:#quot;"] --> B["A dec char:#9829;"]
    let db = parse("flowchart LR\n    A[\"A double quote:#quot;\"] --> B[\"A dec char:#9829;\"]");
    assert_eq!(db.get_node("A").unwrap().label, "A double quote:\"");
    assert_eq!(db.get_node("B").unwrap().label, "A dec char:\u{2665}");
}

#[test]
fn html_named_entities_decoded() {
    // Mermaid decodes HTML entities in labels (utils.entityDecode)
    let db = parse("flowchart LR\n    A[\"a &amp; b &lt;c&gt; &quot;q&quot;\"] --> B");
    assert_eq!(db.get_node("A").unwrap().label, "a & b <c> \"q\"");
}

#[test]
fn html_common_named_entities_decoded() {
    let db = parse(
        "flowchart LR\n    A[\"x&nbsp;y &copy; &reg; &trade; &deg; &plusmn; &times; &divide;\"]",
    );
    // nbsp is rendered as a plain space so ascii output stays ascii
    assert_eq!(db.get_node("A").unwrap().label, "x y © ® ™ ° ± × ÷");

    let db = parse("flowchart LR\n    B[\"&laquo;&hellip;&mdash;&ndash;&bull;&middot;&raquo;\"]");
    assert_eq!(db.get_node("B").unwrap().label, "«…—–•·»");

    let db = parse("flowchart LR\n    C[\"&sect;&para;&micro;&euro;&pound;&yen;&cent;&apos;\"]");
    assert_eq!(db.get_node("C").unwrap().label, "§¶µ€£¥¢'");
}

#[test]
fn html_numeric_entities_decoded() {
    let db = parse("flowchart LR\n    A[\"heart &#9829; hex &#x2665;\"] --> B");
    assert_eq!(
        db.get_node("A").unwrap().label,
        "heart \u{2665} hex \u{2665}"
    );
}

#[test]
fn unknown_or_bare_ampersands_left_literal() {
    let db = parse("flowchart LR\n    A[\"Fish & Chips; &bogusname; &amp\"] --> B");
    assert_eq!(
        db.get_node("A").unwrap().label,
        "Fish & Chips; &bogusname; &amp"
    );
}

// =========================================================================
// Shapes
// =========================================================================

#[test]
fn stadium_shape() {
    // From mermaid docs: id1([This is the text in the box])
    let db = parse("flowchart LR\n    id1([This is the text in the box])");
    assert_eq!(db.get_node("id1").unwrap().shape, NodeShape::Stadium);
}

#[test]
fn double_circle_shape() {
    // From mermaid docs: id1(((This is the text in the circle)))
    let db = parse("flowchart TD\n    id1(((This is the text in the circle)))");
    assert_eq!(db.get_node("id1").unwrap().shape, NodeShape::DoubleCircle);
}

#[test]
fn parallelogram_alt_and_trapezoid_alt() {
    // From mermaid docs lean-left / trapezoid-alt examples
    let db = parse("flowchart TD\n    A[\\Go shopping\\]\n    B[\\Go shopping/]");
    assert_eq!(db.get_node("A").unwrap().shape, NodeShape::ParallelogramAlt);
    assert_eq!(db.get_node("A").unwrap().label, "Go shopping");
    assert_eq!(db.get_node("B").unwrap().shape, NodeShape::TrapezoidAlt);
}

#[test]
fn all_classic_shapes_still_work() {
    let db = parse(
        "graph TD\n A[rect]\n B(round)\n C{diam}\n D((circ))\n E[[sub]]\n F{{hex}}\n G[(cyl)]\n H[/para/]\n I[/trap\\]\n J>asym]",
    );
    assert_eq!(db.node_count(), 10);
    assert_eq!(db.get_node("C").unwrap().shape, NodeShape::Diamond);
    assert_eq!(db.get_node("G").unwrap().shape, NodeShape::Cylinder);
}

#[test]
fn stadium_renders_distinctly() {
    let db = parse("flowchart LR\n    id1([Start])");
    let output = render(&db);
    assert!(output.contains("Start"));
    assert!(
        output.contains('(') && output.contains(')'),
        "stadium should use parenthesis walls:\n{}",
        output
    );
}

// =========================================================================
// Node ids (NODE_STRING)
// =========================================================================

#[test]
fn digit_first_node_id() {
    let db = parse("flowchart LR\n    1a[One] --> b");
    assert!(db.has_node("1a"));
    assert_eq!(db.get_node("1a").unwrap().label, "One");
}

#[test]
fn kebab_case_node_id() {
    let db = parse("flowchart LR\n    my-node[Test] --> other-node");
    assert!(db.has_node("my-node"));
    assert!(db.has_node("other-node"));
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn dotted_node_id() {
    let db = parse("flowchart LR\n    a.b --> c.d");
    assert!(db.has_node("a.b"));
    assert!(db.has_node("c.d"));
}

#[test]
fn uppercase_end_is_valid_node() {
    let db = parse("graph TD\n    Start --> End");
    assert!(db.has_node("End"));
}

// =========================================================================
// Edges
// =========================================================================

#[test]
fn ampersand_multi_node_edges() {
    // From mermaid docs: a --> b & c--> d
    let db = parse("flowchart TB\n    a --> b & c--> d");
    assert_eq!(db.node_count(), 4);
    assert_eq!(db.edge_count(), 4); // a->b, a->c, b->d, c->d
    assert_eq!(db.edges_between("a", "b").len(), 1);
    assert_eq!(db.edges_between("a", "c").len(), 1);
    assert_eq!(db.edges_between("b", "d").len(), 1);
    assert_eq!(db.edges_between("c", "d").len(), 1);
}

#[test]
fn ampersand_both_sides() {
    // From mermaid docs: A & B--> C & D
    let db = parse("flowchart TB\n    A & B--> C & D");
    assert_eq!(db.edge_count(), 4);
    assert_eq!(db.edges_between("A", "C").len(), 1);
    assert_eq!(db.edges_between("B", "D").len(), 1);
}

#[test]
fn mid_link_text() {
    // From mermaid docs: A-- This is the text! ---B
    let db = parse("flowchart LR\n    A-- This is the text! ---B");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].label, Some("This is the text!".to_string()));
    assert_eq!(edges[0].edge_type, EdgeType::Line);
}

#[test]
fn mid_link_text_arrow() {
    // From mermaid docs: A-- text -->B
    let db = parse("flowchart LR\n    A-- text -->B");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].label, Some("text".to_string()));
    assert_eq!(edges[0].edge_type, EdgeType::Arrow);
}

#[test]
fn mid_link_text_dotted() {
    // From mermaid docs: A-. text .-> B
    let db = parse("flowchart LR\n    A-. text .-> B");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].label, Some("text".to_string()));
    assert_eq!(edges[0].edge_type, EdgeType::DottedArrow);
}

#[test]
fn mid_link_text_thick() {
    // From mermaid docs: A== text ==>B
    let db = parse("flowchart LR\n    A== text ==>B");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].label, Some("text".to_string()));
    assert_eq!(edges[0].edge_type, EdgeType::ThickArrow);
}

#[test]
fn extended_length_links() {
    // From mermaid docs: B ---->|No| E[End]  /  A -----> B
    let db = parse("flowchart TD\n    B ---->|No| E[End2]\n    A -----> B");
    assert_eq!(db.edge_count(), 2);
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].edge_type, EdgeType::Arrow);
    assert_eq!(edges[0].label, Some("No".to_string()));
    assert_eq!(edges[1].edge_type, EdgeType::Arrow);
}

#[test]
fn extended_dotted_and_thick_links() {
    let db = parse("flowchart TD\n    A -..- B\n    C ====> D\n    E ---- F");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].edge_type, EdgeType::DottedLine);
    assert_eq!(edges[1].edge_type, EdgeType::ThickArrow);
    assert_eq!(edges[2].edge_type, EdgeType::Line);
}

#[test]
fn bidirectional_arrows() {
    // From mermaid docs: A <--> B  /  B o--o C  /  C x--x D
    let db = parse("flowchart LR\n    A <--> B\n    B o--o C\n    C x--x D");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].edge_type, EdgeType::BiArrow);
    assert_eq!(edges[1].edge_type, EdgeType::BiOpenArrow);
    assert_eq!(edges[2].edge_type, EdgeType::BiCrossArrow);
}

#[test]
fn bidirectional_dotted_and_thick() {
    let db = parse("flowchart LR\n    A <-.-> B\n    C <==> D");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].edge_type, EdgeType::BiDottedArrow);
    assert_eq!(edges[1].edge_type, EdgeType::BiThickArrow);
}

#[test]
fn left_headed_arrow_reverses_edge() {
    // `A <-- B` means the arrow points at A, i.e. an edge B -> A
    let db = parse("flowchart LR\n    A <-- B");
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].from, "B");
    assert_eq!(edges[0].to, "A");
    assert_eq!(edges[0].edge_type, EdgeType::Arrow);
}

#[test]
fn open_and_cross_heads_render_distinctly() {
    let db = parse("flowchart LR\n    A --o B");
    let output = render(&db);
    assert!(output.contains('o'), "expected o head in:\n{}", output);

    let db = parse("flowchart LR\n    A --x B");
    let output = render(&db);
    assert!(output.contains('x'), "expected x head in:\n{}", output);
}

#[test]
fn bidirectional_renders_both_heads() {
    let db = parse("flowchart LR\n    A <--> B");
    let output = render(&db);
    // Unicode arrows at both ends
    assert!(
        output.contains('◀') && output.contains('▶'),
        "expected both arrow heads in:\n{}",
        output
    );
}

#[test]
fn edge_id_prefix() {
    // From mermaid docs: A e1@--> B
    let db = parse("flowchart LR\n    A e1@--> B");
    assert_eq!(db.edge_count(), 1);
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].from, "A");
    assert_eq!(edges[0].to, "B");
}

#[test]
fn edge_property_statement_ignored() {
    // From mermaid docs:
    //   A e1@--> B
    //   e1@{ animate: true }
    let db = parse("flowchart LR\n    A e1@--> B\n    e1@{ animate: true }");
    assert_eq!(db.edge_count(), 1);
    assert!(
        !db.has_node("e1"),
        "edge property target must not be a node"
    );
}

// =========================================================================
// Bare nodes and chains
// =========================================================================

#[test]
fn bare_node_statement() {
    // From mermaid docs: flowchart LR\n id
    let db = parse("flowchart LR\n    id1");
    assert_eq!(db.node_count(), 1);
    assert_eq!(db.get_node("id1").unwrap().label, "id1");
}

#[test]
fn chain_with_labels() {
    // From mermaid docs: A -- text --> B -- text2 --> C
    let db = parse("flowchart LR\n    A -- text --> B -- text2 --> C");
    assert_eq!(db.edge_count(), 2);
    let edges: Vec<_> = db.edges().collect();
    assert_eq!(edges[0].label, Some("text".to_string()));
    assert_eq!(edges[1].label, Some("text2".to_string()));
}

#[test]
fn multi_chain_with_ampersand() {
    // From mermaid docs: A --> B & C --> D chains through both
    let db = parse("flowchart LR\n    a --> b & c --> d");
    assert_eq!(db.edge_count(), 4);
}

// =========================================================================
// <br> line breaks
// =========================================================================

#[test]
fn br_line_breaks_in_labels() {
    let db = parse("graph TD\n    A[Line1<br>Line2]");
    assert_eq!(db.get_node("A").unwrap().label, "Line1\nLine2");

    let output = render(&db);
    assert!(
        !output.contains("<br>"),
        "literal <br> in output:\n{}",
        output
    );
    assert!(output.contains("Line1"));
    assert!(output.contains("Line2"));
}

#[test]
fn br_variants() {
    let db = parse("graph TD\n    A[a<br/>b] --> B[c<br />d]");
    assert_eq!(db.get_node("A").unwrap().label, "a\nb");
    assert_eq!(db.get_node("B").unwrap().label, "c\nd");
}

// =========================================================================
// Subgraphs
// =========================================================================

#[test]
fn subgraph_unquoted_title_canonical_docs_example() {
    // The canonical docs example:
    // flowchart TB
    //     c1-->a2
    //     subgraph one
    //     a1-->a2
    //     end
    let input = "flowchart TB\n    c1-->a2\n    subgraph one\n    a1-->a2\n    end";
    let db = parse(input);
    assert_eq!(db.subgraph_count(), 1);
    let sg = db.get_subgraph("subgraph_0").unwrap();
    assert_eq!(sg.title, "one");
    assert!(sg.members.contains(&"a1".to_string()));
    assert_eq!(db.edge_count(), 2);
}

#[test]
fn subgraph_multi_word_title() {
    let db = parse("flowchart TB\n    subgraph My Working Group\n    a1-->a2\n    end");
    assert_eq!(
        db.get_subgraph("subgraph_0").unwrap().title,
        "My Working Group"
    );
}

#[test]
fn subgraph_explicit_id() {
    // From mermaid docs: subgraph ide1 [one]
    let db = parse("flowchart TB\n    subgraph ide1 [one]\n    a1-->a2\n    end");
    assert_eq!(db.subgraph_count(), 1);
    assert_eq!(db.get_subgraph("subgraph_0").unwrap().title, "one");
}

#[test]
fn subgraph_direction_statement() {
    // From mermaid docs:
    // flowchart LR
    //   subgraph TOP
    //     direction TB
    //     subgraph B1
    //         direction RL
    //         i1 -->f1
    //     end
    //   end
    let input = "flowchart LR\n  subgraph TOP\n    direction TB\n    subgraph B1\n        direction RL\n        i1 -->f1\n    end\n  end";
    let db = parse(input);
    assert!(db.has_node("i1"));
    assert!(db.has_node("f1"));
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn subgraph_full_title_visible() {
    let db = parse("graph TD\n    subgraph \"My Group\"\n        A --> B\n    end");
    let output = render(&db);
    assert!(
        output.contains("My Group"),
        "full subgraph title should be visible:\n{}",
        output
    );
}

// =========================================================================
// @{ shape: ... } metadata
// =========================================================================

#[test]
fn shape_metadata_basic() {
    // From mermaid docs: A@{ shape: rect }
    let db = parse("flowchart RL\n    A@{ shape: rect }");
    assert_eq!(db.get_node("A").unwrap().shape, NodeShape::Rectangle);
}

#[test]
fn shape_metadata_with_label() {
    // From mermaid docs: B@{ shape: rounded, label: "Stop" }
    let db = parse("flowchart TD\n    B@{ shape: rounded, label: \"Stop\" }");
    let node = db.get_node("B").unwrap();
    assert_eq!(node.shape, NodeShape::RoundedRect);
    assert_eq!(node.label, "Stop");
}

#[test]
fn shape_metadata_aliases() {
    let db = parse(
        "flowchart TD\n    A@{ shape: cyl }\n    B@{ shape: diam }\n    C@{ shape: stadium }\n    D@{ shape: dbl-circ }",
    );
    assert_eq!(db.get_node("A").unwrap().shape, NodeShape::Cylinder);
    assert_eq!(db.get_node("B").unwrap().shape, NodeShape::Diamond);
    assert_eq!(db.get_node("C").unwrap().shape, NodeShape::Stadium);
    assert_eq!(db.get_node("D").unwrap().shape, NodeShape::DoubleCircle);
}

#[test]
fn shape_metadata_approximated_shape() {
    // From mermaid docs: C@{ shape: manual-file, label: "File Handling" }
    let db = parse("flowchart TD\n    C@{ shape: manual-file, label: \"File Handling\" }");
    let node = db.get_node("C").unwrap();
    assert_eq!(node.label, "File Handling");
    // manual-file approximates to some renderable shape - just must not error
}

#[test]
fn shape_metadata_in_edge() {
    // From mermaid docs example: D@{shape: rounded} --> E
    let db = parse("flowchart TD\n    D@{ shape: rounded } --> E");
    assert_eq!(db.get_node("D").unwrap().shape, NodeShape::RoundedRect);
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn icon_metadata_gracefully_ignored() {
    // From mermaid docs: A@{ icon: "fa:user", form: "square", label: "icon", pos: "t", h: 60 }
    let db = parse(
        "flowchart TD\n    A@{ icon: \"fa:user\", form: \"square\", label: \"icon label\", pos: \"t\", h: 60 }",
    );
    let node = db.get_node("A").unwrap();
    assert_eq!(node.label, "icon label");
}

// =========================================================================
// Styling statements
// =========================================================================

#[test]
fn classdef_default() {
    let db = parse("graph LR\n    classDef default fill:#f9f,stroke:#333\n    A --> B");
    let style = db.resolve_node_style("A").expect("default class applies");
    assert!(style.fill.is_some());
}

#[test]
fn classdef_multiple_names() {
    let db = parse(
        "graph LR\n    classDef firstClass,secondClass fill:#f00\n    A:::firstClass --> B:::secondClass",
    );
    assert!(db.has_class("firstClass"));
    assert!(db.has_class("secondClass"));
    assert!(db.resolve_node_style("B").is_some());
}

#[test]
fn linkstyle_default() {
    let db = parse("graph LR\n    A --> B\n    linkStyle default stroke:red");
    let edges: Vec<_> = db.edges().collect();
    assert!(edges[0].style.is_some());
}

#[test]
fn linkstyle_interpolate_no_warning_fatal() {
    // Curve config is meaningless in ASCII: parse and discard
    let db = parse("graph LR\n    A --> B\n    linkStyle 0 interpolate basis");
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn style_before_node_definition_creates_node() {
    // mermaid's styleStatement calls addVertex - order independence
    let db = parse("graph LR\n    style Z fill:#f00\n    A --> B");
    assert!(db.has_node("Z"));
    assert!(db.resolve_node_style("Z").is_some());
}

#[test]
fn class_before_node_definition_creates_node() {
    let db = parse("graph LR\n    classDef red fill:#f00\n    class Q red\n    A --> B");
    assert!(db.has_node("Q"));
    assert!(db
        .get_node("Q")
        .unwrap()
        .classes
        .contains(&"red".to_string()));
}

// =========================================================================
// Graceful ignores
// =========================================================================

#[test]
fn click_statements_ignored() {
    let input = "graph LR\n    A --> B\n    click A callback \"Tooltip for a callback\"\n    click B href \"https://www.github.com\" \"This is a tooltip\" _blank";
    let db = parse(input);
    assert_eq!(db.node_count(), 2);
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn accessibility_statements_ignored() {
    let input = "graph LR\n    accTitle: Big Decisions\n    accDescr: Flow chart of the decisions\n    A --> B";
    let db = parse(input);
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn accdescr_multiline_block_ignored() {
    let input = "graph LR\n    accDescr {\n        A multi line description\n    }\n    A --> B";
    let db = parse(input);
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn fontawesome_labels_parse() {
    // From mermaid docs: B["fa:fa-twitter for peace"]
    let db = parse("flowchart TD\n    B[\"fa:fa-twitter for peace\"]");
    assert!(db.get_node("B").unwrap().label.contains("for peace"));
}

#[test]
fn frontmatter_tolerated() {
    let input = "---\ntitle: Node with text\nconfig:\n  flowchart:\n    htmlLabels: false\n---\nflowchart LR\n    id1[Hello]";
    let db = parse(input);
    assert!(db.has_node("id1"));
}

#[test]
fn crlf_and_indentation_tolerated() {
    let input = "flowchart LR\r\n    A --> B\r\n\r\n    B --> C\r\n";
    let db = parse(input);
    assert_eq!(db.edge_count(), 2);
}

#[test]
fn init_directive_ignored() {
    let input = "%%{init: {\"flowchart\": {\"htmlLabels\": false}} }%%\nflowchart LR\n    A --> B";
    let db = parse(input);
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn flowchart_elk_header() {
    let db = parse("flowchart-elk TD\n    A --> B");
    assert_eq!(db.direction(), Direction::TopDown);
    assert_eq!(db.edge_count(), 1);
}

#[test]
fn legacy_direction_tokens() {
    let db = parse("graph >\n    A --> B");
    assert_eq!(db.direction(), Direction::LeftRight);
    let db = parse("graph v\n    A --> B");
    assert_eq!(db.direction(), Direction::TopDown);
}

#[test]
fn markdown_strings() {
    // From mermaid docs: a("`The **cat** in the hat`") -- "`The **dog** in the hog`" --> b
    let input = "flowchart LR\n    a(\"`The **cat** in the hat`\") -- \"`The **dog** in the hog`\" --> b{{\"`The **lion** in the town`\"}}";
    let db = parse(input);
    assert_eq!(db.get_node("a").unwrap().label, "The cat in the hat");
    assert_eq!(db.get_node("b").unwrap().label, "The lion in the town");
}

#[test]
fn multi_line_markdown_strings() {
    // From mermaid docs (Markdown Strings): a label can continue on the next line.
    let input = "flowchart LR\nsubgraph \"One\"\n  a(\"`The **cat**\n  in the hat`\") -- \"edge label\" --> b{{\"`The **dog** in the hog`\"}}\nend\nsubgraph \"`**Two**`\"\n  c(\"`The **cat**\n  in the hat`\") -- \"`Bold **edge label**`\" --> d(\"The dog in the hog\")\nend\n";
    let db = parse(input);
    assert_eq!(db.get_node("a").unwrap().label, "The cat\nin the hat");
    assert_eq!(db.get_node("c").unwrap().label, "The cat\nin the hat");
    assert_eq!(db.edge_count(), 2);
    assert_eq!(db.direction(), Direction::LeftRight);

    let db = parse("flowchart TD\n    A[\"`one\n\n    two`\"] --> B[\"`three`\"]");
    assert_eq!(db.get_node("A").unwrap().label, "one\ntwo");
    assert_eq!(db.get_node("B").unwrap().label, "three");
}

#[test]
fn vertex_with_properties() {
    // Undocumented jison rule: A[|borders:no|text]
    let db = parse("graph TD\n    A[|borders:no|text]");
    assert_eq!(db.get_node("A").unwrap().label, "text");
}

#[test]
fn ellipse_shape() {
    // id1(-This is the text in the ellipse-)
    let db = parse("flowchart LR\n    id1(-This is an ellipse-)");
    assert_eq!(db.get_node("id1").unwrap().label, "This is an ellipse");
}

// =========================================================================
// Full docs examples end-to-end
// =========================================================================

#[test]
fn docs_example_full_flowchart() {
    // The classic docs decision-flow example with quoted labels and stadium
    let input = r#"flowchart TD
    A[Start] --> B{Is it?}
    B -->|Yes| C[OK]
    C --> D[Rethink]
    D --> B
    B ---->|No| E[End]"#;
    let db = parse(input);
    assert_eq!(db.node_count(), 5);
    assert_eq!(db.edge_count(), 5);
    let output = render(&db);
    assert!(output.contains("Start"));
    assert!(output.contains("Rethink"));
}

#[test]
fn docs_example_subgraphs() {
    let input = r#"flowchart TB
    c1-->a2
    subgraph one
    a1-->a2
    end
    subgraph two
    b1-->b2
    end
    subgraph three
    c1-->c2
    end"#;
    let db = parse(input);
    assert_eq!(db.subgraph_count(), 3);
    assert_eq!(db.edge_count(), 4);
    let output = render(&db);
    assert!(output.contains("one"));
    assert!(output.contains("two"));
    assert!(output.contains("three"));
}

#[test]
fn docs_example_new_shapes_via_metadata() {
    let input = r#"flowchart RL
    A@{ shape: manual-file, label: "File Handling"}
    B@{ shape: manual-input, label: "User Input"}
    C@{ shape: docs, label: "Multiple Documents"}
    D@{ shape: procs, label: "Process Automation"}
    E@{ shape: paper-tape, label: "Paper Records"}"#;
    let db = parse(input);
    assert_eq!(db.node_count(), 5);
    assert_eq!(db.get_node("B").unwrap().label, "User Input");
    let output = render(&db);
    assert!(output.contains("Paper Records"));
}

#[test]
fn render_ascii_character_set_respected() {
    use figurehead::core::CharacterSet;
    let db = parse("flowchart LR\n    A([Start]) <--> B[End2]");
    let renderer = FlowchartRenderer::with_style(CharacterSet::Ascii);
    let output = renderer.render(&db).unwrap();
    assert!(
        !output.contains('─') && !output.contains('│') && !output.contains('╭'),
        "ascii output must not contain unicode box chars:\n{}",
        output
    );
}

// =============================================================================
// A quoted label on more than one line (Mermaid's string state reads line ends)
// =============================================================================

#[test]
fn quoted_label_on_two_lines_gives_two_text_rows() {
    let output = render(&parse("flowchart TD\n    A[\"first\nsecond\"] --> B\n"));
    let first = output.lines().position(|l| l.contains("first")).unwrap();
    let second = output.lines().position(|l| l.contains("second")).unwrap();
    assert_eq!(second, first + 1, "{output}");
    assert!(output.contains('B'), "{output}");
}

#[test]
fn unclosed_quote_does_not_take_the_next_lines() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let mut diagnostics = Diagnostics::default();
    let output = Orchestrator::with_all_plugins()
        .process_with(
            "flowchart TD\n    A[\"open --> B\n    C --> D\n",
            &mut diagnostics,
        )
        .unwrap();
    assert!(output.contains('C') && output.contains('D'), "{output}");
    let lines: Vec<_> = diagnostics.items().iter().map(|d| d.line).collect();
    assert_eq!(lines, [Some(2)]);
}

#[test]
fn a_skip_after_a_label_on_two_lines_has_the_right_line() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let mut diagnostics = Diagnostics::default();
    Orchestrator::with_all_plugins()
        .process_with(
            "flowchart TD\n    A[\"x\ny\"] --> B\n    @@@\n",
            &mut diagnostics,
        )
        .unwrap();
    let lines: Vec<_> = diagnostics.items().iter().map(|d| d.line).collect();
    assert_eq!(lines, [Some(4)]);
}

#[test]
fn quoted_label_on_two_lines_drops_the_indentation() {
    let db = parse("flowchart TD\n    A[\"first\n        second\"] --> B\n");
    assert_eq!(db.get_node("A").unwrap().label, "first\nsecond");
}

#[test]
fn click_tooltip_on_two_lines_is_not_skipped() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let mut diagnostics = Diagnostics::default();
    let input = "flowchart TD\n    A --> B\n    click A \"/url\" \"AAA\n    6000\"\n    B --> C\n";
    let output = Orchestrator::with_all_plugins()
        .process_with(input, &mut diagnostics)
        .unwrap();
    assert!(diagnostics.items().is_empty(), "{:?}", diagnostics.items());
    assert!(output.contains('C'), "{output}");
}

// =============================================================================
// Deep nests (limit 5, parser part)
// =============================================================================

fn nested_flowchart(depth: usize) -> String {
    let mut input = String::from("flowchart TD\n");
    for level in 0..depth {
        input.push_str(&format!("subgraph S{level}\n"));
    }
    input.push_str("A --> B\n");
    input.push_str(&"end\n".repeat(depth));
    input
}

/// Run `f` on a thread with a small stack, as a program that embeds the
/// library can have. A debug build with incremental compilation can need
/// about 300 KiB for one statement, so the stack is 1 MiB. The old parser
/// used the stack for each level and failed at 10000 levels.
fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_flowchart_nested_48_levels_deep_renders_on_a_small_stack() {
    on_small_stack(|| {
        let db = parse(&nested_flowchart(48));
        assert_eq!(db.subgraphs().count(), 48);
        let output = render(&db);
        assert!(output.contains('A'));
    });
}

#[test]
fn a_flowchart_with_48_nested_directions_renders_on_a_small_stack() {
    on_small_stack(|| {
        let output = render(&parse(&nested_with_directions(48)));
        assert!(output.contains("N47"));
    });
}

#[test]
#[ignore = "stress test: 10000 nested subgraphs"]
fn a_flowchart_nested_10000_levels_deep_parses_and_drops_on_a_small_stack() {
    on_small_stack(|| {
        let db = parse(&nested_flowchart(10_000));
        assert_eq!(db.subgraphs().count(), 10_000);
        drop(db);
    });
}

#[test]
#[ignore = "stress test: 1000 nested subgraphs"]
fn a_flowchart_nested_1000_levels_deep_renders_on_a_small_stack() {
    on_small_stack(|| {
        let output = render(&parse(&nested_flowchart(1000)));
        assert!(output.contains('A'));
    });
}

/// A flowchart with `depth` nested subgraphs whose directions alternate
/// (TB, LR), one node in each
fn nested_with_directions(depth: usize) -> String {
    let mut input = String::from("flowchart TB\n");
    for level in 0..depth {
        let d = if level % 2 == 0 { "TB" } else { "LR" };
        input.push_str(&format!("subgraph S{level}\ndirection {d}\nN{level}\n"));
    }
    input.push_str(&"end\n".repeat(depth));
    input
}

#[test]
#[ignore = "stress test: 300 nested directions"]
fn a_flowchart_with_300_nested_directions_renders_on_a_small_stack() {
    // Each subgraph has its own layout (item B12): a work list, not a
    // recursion, so the stack does not grow with the depth.
    on_small_stack(|| {
        let output = render(&parse(&nested_with_directions(300)));
        assert!(output.contains("N299"));
    });
}

/// Mermaid docs, "Limitation": a link to the subgraph keeps its direction,
/// and a link into it gives the direction of the graph.
#[test]
fn a_subgraph_keeps_its_direction_unless_a_link_crosses_its_border() {
    let output = render(&parse(
        "flowchart LR\n  subgraph subgraph1\n    direction TB\n    top1[top] --> bottom1[bottom]\n  end\n  subgraph subgraph2\n    direction TB\n    top2[top] --> bottom2[bottom]\n  end\n  outside --> subgraph1\n  outside ---> top2\n",
    ));
    let lines: Vec<&str> = output.lines().collect();
    let (top, bottom) = (
        |l: &&str| l.contains(" top "),
        |l: &&str| l.contains(" bottom "),
    );
    // subgraph2: LR, top and bottom in one row
    assert!(lines.iter().any(|l| top(l) && bottom(l)), "{output}");
    // subgraph1: TB, bottom below top
    let top = lines.iter().position(|l| top(l) && !bottom(l));
    let bottom = lines.iter().position(|l| bottom(l) && !l.contains(" top "));
    assert!(
        matches!((top, bottom), (Some(t), Some(b)) if t < b),
        "{output}"
    );
}

#[test]
fn a_subgraph_without_end_is_reported_and_keeps_its_members() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let mut diagnostics = Diagnostics::default();
    let output = Orchestrator::with_all_plugins()
        .process_with(
            "flowchart TD\n  subgraph S\n  A --> B\n  end\n  end\n  subgraph T\n  C\n",
            &mut diagnostics,
        )
        .unwrap();
    assert!(output.contains('A') && output.contains('C'), "{output}");
    let skips: Vec<String> = diagnostics
        .items()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        skips,
        [
            "Line 5: 'end': not a valid flowchart statement",
            "Line 6: 'subgraph T': a subgraph needs 'end'"
        ]
    );
}

#[test]
fn node_ids_that_start_with_a_keyword_are_nodes() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let input = "flowchart LR\n  endpoint --> B\n  subgraph S\n    end_x --> ending\n  end   \n  %% a comment\n  accTitleNode --> directionX\n  subgraphs --> C\n";
    let mut diagnostics = Diagnostics::default();
    let output = Orchestrator::with_all_plugins()
        .process_with(input, &mut diagnostics)
        .unwrap();
    assert!(diagnostics.items().is_empty(), "{:?}", diagnostics.items());
    for id in [
        "endpoint",
        "end_x",
        "ending",
        "accTitleNode",
        "directionX",
        "subgraphs",
    ] {
        assert!(output.contains(id), "{id}:\n{output}");
    }
    let db = parse(input);
    assert_eq!(db.subgraphs().count(), 1);
}

#[test]
fn a_node_id_that_starts_with_acc_descr_does_not_open_a_block() {
    let db = parse("flowchart LR\n  accDescrX --> B{x\n  C --> D\n");
    assert!(db.get_node("C").is_some());
}

#[test]
fn a_quote_that_takes_lines_of_other_statements_does_not_lose_them() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let input = "flowchart TD\n  A[\"open\n  B-->C\n  D[\"x\"]-->E\n";
    let mut diagnostics = Diagnostics::default();
    let output = Orchestrator::with_all_plugins()
        .process_with(input, &mut diagnostics)
        .unwrap();
    for id in ['B', 'C', 'x', 'E'] {
        assert!(output.contains(id), "{id}:\n{output}");
    }
    let skips: Vec<String> = diagnostics
        .items()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        skips,
        ["Line 2: 'A[\"open': not a valid flowchart statement"]
    );
}

#[test]
fn quoted_edge_label_on_two_lines() {
    for input in [
        "flowchart TD\n  A -- \"two\n  lines\" --> B\n",
        "flowchart TD\n  A -->|\"two\n  lines\"| B\n",
    ] {
        let db = parse(input);
        let edges: Vec<_> = db.edges().collect();
        assert_eq!(edges.len(), 1, "{input}");
        assert_eq!(edges[0].label.as_deref(), Some("two\nlines"), "{input}");
    }
}

#[test]
fn quoted_link_label_on_two_lines_shows_two_lines() {
    // Limit 2: a quoted link text on two lines showed as `twolines`.
    for input in [
        "flowchart TD\nA -- \"two\nlines\" --> B\n",
        "flowchart TD\nA -->|\"two\nlines\"| B\n",
    ] {
        let output = figurehead::render(input).unwrap();
        let lines: Vec<&str> = output.lines().map(str::trim).collect();
        let two = lines.iter().position(|l| *l == "two").expect(&output);
        assert_eq!(lines[two + 1], "lines", "{output}");
        assert!(!output.contains("twolines"), "{output}");
    }
}

/// Review of the B12 fixes, item 4 (docs/examples.md#4): each shape shows
/// each line of a `<br>` label inside the shape, on its own row.
#[test]
fn each_shape_holds_each_line_of_its_label() {
    use figurehead::core::{CharacterSet, DiamondStyle};
    let shapes = [
        ("((", "))"),
        ("(((", ")))"),
        ("{{", "}}"),
        ("[(", ")]"),
        ("[/", "/]"),
        ("[\\", "\\]"),
        ("[/", "\\]"),
        ("[\\", "/]"),
        ("{", "}"),
    ];
    for (open, close) in shapes {
        let input = format!("flowchart TB\n  A{open}first line<br>second line{close}\n");
        let db = parse(&input);
        for (renderer, tall) in [
            (FlowchartRenderer::new(), false),
            (
                FlowchartRenderer::with_styles(CharacterSet::Unicode, DiamondStyle::Tall),
                true,
            ),
        ] {
            let output = renderer.render(&db).unwrap();
            // A tall diamond has one row as wide as its text: it shows the
            // lines joined, inside the shape.
            let texts: &[&str] = if tall && open == "{" {
                &["first line second line"]
            } else {
                &["first line", "second line"]
            };
            for &text in texts {
                let row = output
                    .lines()
                    .find(|l| l.contains(text))
                    .unwrap_or_else(|| panic!("{open}{close}: no row with {text}:\n{output}"));
                let at = row.find(text).unwrap();
                let (before, after) = (&row[..at], &row[at + text.len()..]);
                let joined = texts.len() == 2 && row.contains("first line second line");
                assert!(
                    !joined && before.trim() != "" && after.trim() != "",
                    "{open}{close}: {text} is not inside the shape:\n{output}"
                );
            }
        }
    }
}

/// Review b4, B12 fixes round 2, minor 1: a trapezoid with two lines
/// widens from row to row, and each line has a free cell before and after
/// it, inside the slants of its row.
#[test]
fn a_trapezoid_widens_and_its_lines_keep_room() {
    for (input, open, close) in [
        (
            "flowchart TB\n  h[/trap A<br>longer line two\\]\n",
            '/',
            '\\',
        ),
        (
            "flowchart TB\n  h[\\trap A<br>longer line two/]\n",
            '\\',
            '/',
        ),
    ] {
        let output = render(&parse(input));
        let rows: Vec<&str> = output.lines().filter(|l| l.contains(open)).collect();
        let lefts: Vec<usize> = rows.iter().map(|l| l.find(open).unwrap()).collect();
        let widening = open == '/';
        for w in lefts.windows(2) {
            assert!(
                if widening { w[1] <= w[0] } else { w[1] >= w[0] },
                "{output}"
            );
        }
        for text in ["trap A", "longer line two"] {
            let row = output.lines().find(|l| l.contains(text)).expect("a row");
            let at = row.find(text).unwrap();
            let before = row[..at].trim_end_matches(' ');
            let after = row[at + text.len()..].trim_start_matches(' ');
            assert!(before.ends_with(open) && at - before.len() >= 1, "{output}");
            assert!(
                after.starts_with(close) && row[at + text.len()..].starts_with(' '),
                "{output}"
            );
        }
    }
}

/// Review b4, B12 fixes round 3, item I1 (b12f3-loops-nolabel.mmd): a node
/// with six self loops grows for them, so each loop has a route.
#[test]
fn a_node_grows_for_its_self_loops() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let input = format!("flowchart LR\n{}", "    A --> A\n".repeat(6));
    let mut diagnostics = Diagnostics::default();
    let output = Orchestrator::with_all_plugins()
        .process_with(&input, &mut diagnostics)
        .unwrap();
    let failures: Vec<String> = diagnostics
        .items()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(failures.is_empty(), "{failures:?}\n{output}");
}

/// Review b4, B12 fixes round 4: b12-foot.mmd (two groups, each with six
/// labelled self loops) has no full empty row or column inside a group
/// beyond the normal padding (one cell inside the border, one row below
/// the title row), but for one line that a label needs.
#[test]
#[ignore = "layered core: a group keeps unused rows and columns"]
fn a_group_keeps_no_unused_pad() {
    let mut input = String::from("flowchart LR\n");
    for g in ["G1", "G2"] {
        input.push_str(&format!("  subgraph {g}\n    direction TB\n"));
        for k in 0..6 {
            input.push_str(&format!("    {g}a -->|label number {k} of {g}| {g}a\n"));
        }
        input.push_str("  end\n");
    }
    input.push_str("  G1a --> G2a\n");
    let output = render(&parse(&input));
    let grid: Vec<Vec<char>> = output.lines().map(|l| l.chars().collect()).collect();
    let at = |x: usize, y: usize| grid.get(y).and_then(|r| r.get(x)).copied().unwrap_or(' ');
    // Each group: from its top left corner to its bottom right corner
    for (y0, row) in grid.iter().enumerate() {
        for (x0, &c) in row.iter().enumerate() {
            if c != '╔' {
                continue;
            }
            let x1 = (x0 + 1..row.len())
                .find(|&x| row[x] == '╗')
                .expect("a corner");
            let y1 = (y0 + 1..grid.len())
                .find(|&y| at(x0, y) == '╚')
                .expect("a corner");
            let empty_row = |y: usize| (x0 + 1..x1).all(|x| at(x, y) == ' ');
            let empty_col = |x: usize| (y0 + 1..y1).all(|y| at(x, y) == ' ');
            // One padding row below the title row and above the bottom
            // border, one padding column inside each side
            let rows = (y0 + 2..y1 - 1).filter(|&y| empty_row(y)).count();
            let cols = (x0 + 2..x1 - 1).filter(|&x| empty_col(x)).count();
            // Few lines can stay: a trim that gives a label less room (a
            // new failure) is not taken. Since a labelled loop shares no
            // trunk (review of B16, item I1), G2 keeps 4 columns.
            assert!(
                rows + cols <= 4,
                "{rows} empty rows, {cols} empty columns:\n{output}"
            );
        }
    }
}

/// Review b4, B12 fixes round 5, item I1 (b12f4-groups10.mmd): ten groups
/// in LR, each with one node with four labelled self loops, in a chain.
/// The trim of unused room gives no label failure (none at db36981).
#[test]
fn ten_groups_with_loops_keep_their_labels() {
    use figurehead::core::Diagnostics;
    use figurehead::plugins::Orchestrator;
    let mut input = String::from("flowchart LR\n");
    for g in 0..10 {
        input.push_str(&format!("  subgraph G{g}\n    direction TB\n"));
        for k in 0..4 {
            input.push_str(&format!("    N{g} -->|label number {k} of G{g}| N{g}\n"));
        }
        input.push_str("  end\n");
        if g > 0 {
            input.push_str(&format!("  N{} --> N{g}\n", g - 1));
        }
    }
    let mut diagnostics = Diagnostics::default();
    let output = Orchestrator::with_all_plugins()
        .process_with(&input, &mut diagnostics)
        .unwrap();
    let failures: Vec<String> = diagnostics
        .items()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(failures.is_empty(), "{failures:?}\n{output}");
}
