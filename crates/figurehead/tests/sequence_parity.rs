//! Mermaid feature-parity integration tests for the sequence plugin.
//!
//! Each test uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/sequenceDiagram.md) and
//! exercises the full parse -> layout -> render pipeline.

use figurehead::core::{CharacterSet, Parser};
use figurehead::plugins::sequence::{
    ArrowHead, LineStyle, SequenceDatabase, SequenceItem, SequenceParser, SequenceRenderer,
};

fn parse(input: &str) -> SequenceDatabase {
    let mut db = SequenceDatabase::new();
    SequenceParser::new().parse(input, &mut db).unwrap();
    db
}

fn render(input: &str) -> String {
    let db = parse(input);
    SequenceRenderer::new().render(&db).unwrap()
}

fn render_ascii(input: &str) -> String {
    let db = parse(input);
    SequenceRenderer::with_style(CharacterSet::Ascii)
        .render(&db)
        .unwrap()
}

// ---------------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------------

#[test]
fn note_right_of_participant() {
    let output =
        render("sequenceDiagram\n    participant John\n    Note right of John: Text in note");
    assert!(output.contains("Text in note"));
    // The note is boxed
    assert!(output.contains('┌') && output.contains('└'));
}

#[test]
fn note_left_of_first_participant() {
    let output = render(
        "sequenceDiagram\n    Alice->John: Hello John, how are you?\n    Note left of Alice: prepares",
    );
    assert!(output.contains("prepares"));
    // The note box must sit fully left of Alice's lifeline: the box's text
    // row appears before the first lifeline column
    let note_line = output.lines().find(|l| l.contains("prepares")).unwrap();
    assert!(note_line.trim_start().starts_with('│'));
}

#[test]
fn note_over_two_participants_spans_lifelines() {
    let output = render(
        "sequenceDiagram\n    Alice->John: Hello John, how are you?\n    Note over Alice,John: A typical interaction",
    );
    assert!(output.contains("A typical interaction"));

    // Find lifeline columns from a message-free row and check that the note's
    // top border covers both
    let border_line = output
        .lines()
        .find(|l| l.contains("A typical interaction"))
        .unwrap();
    // Note interior hides the lifelines it spans
    assert!(!border_line.contains("│ │"));
}

#[test]
fn note_multiline_br() {
    let output =
        render("sequenceDiagram\n    Alice->>Bob: hi\n    Note over Alice: line one<br/>line two");
    assert!(output.contains("line one"));
    assert!(output.contains("line two"));
    assert!(!output.contains("<br/>"));
}

// ---------------------------------------------------------------------------
// Blocks: loop / alt / opt / par / critical / break / rect, incl. nesting
// ---------------------------------------------------------------------------

#[test]
fn loop_block_renders_labeled_frame() {
    let output = render(
        "sequenceDiagram\n    Alice->John: Hello John, how are you?\n    loop Every minute\n        John-->Alice: Great!\n    end",
    );
    assert!(output.contains("loop Every minute"));
    assert!(output.contains("Great!"));
    // Frame corners
    assert!(output.contains("┌─"));
    assert!(output.contains("─┐"));
    assert!(output.contains("└─"));
    // The frame must enclose the message: label row is above the Great! row
    let label_row = output
        .lines()
        .position(|l| l.contains("loop Every minute"))
        .unwrap();
    let msg_row = output.lines().position(|l| l.contains("Great!")).unwrap();
    // Frame borders start at column 0 (participant header borders are indented)
    let bottom_row = output.lines().position(|l| l.starts_with('└')).unwrap();
    assert!(label_row < msg_row && msg_row < bottom_row);
}

#[test]
fn alt_else_block_renders_divider() {
    let output = render(
        "sequenceDiagram\n    Alice->>Bob: How are you?\n    alt is sick\n        Bob->>Alice: Not so good :(\n    else is well\n        Bob->>Alice: Fresh like a daisy\n    end",
    );
    assert!(output.contains("alt is sick"));
    assert!(output.contains("is well"));
    assert!(output.contains("Not so good"));
    assert!(output.contains("Fresh like a daisy"));
    // Divider row uses dashed fill with side connectors
    assert!(output.contains('├'));
    assert!(output.contains('┤'));
}

#[test]
fn empty_last_section_keeps_the_bottom_border() {
    let out = render("sequenceDiagram\nA->>B: x\nalt one\nB->>A: y\nelse two\nend\n");
    assert!(!out.contains('├') && !out.contains("two"), "{out}");
    assert!(out.contains("└────"), "{out}");
}

#[test]
fn opt_block() {
    let output = render(
        "sequenceDiagram\n    Alice->>Bob: Hello\n    opt Extra response\n        Bob->>Alice: Thanks for asking\n    end",
    );
    assert!(output.contains("opt Extra response"));
    assert!(output.contains("Thanks for asking"));
}

#[test]
fn par_and_block() {
    let output = render(
        "sequenceDiagram\n    par Alice to Bob\n        Alice->>Bob: Hello guys!\n    and Alice to John\n        Alice->>John: Hello guys!\n    end\n    Bob-->>Alice: Hi Alice!\n    John-->>Alice: Hi Alice!",
    );
    assert!(output.contains("par Alice to Bob"));
    assert!(output.contains("Alice to John"));
}

#[test]
fn critical_option_block() {
    let output = render(
        "sequenceDiagram\n    critical Establish a connection to the DB\n        Service-->DB: connect\n    option Network timeout\n        Service-->Service: Log error\n    end",
    );
    assert!(output.contains("critical Establish a connection to the DB"));
    assert!(output.contains("Network timeout"));
    assert!(output.contains("Log error"));
}

#[test]
fn break_block() {
    let output = render(
        "sequenceDiagram\n    Consumer-->API: Book something\n    break when the booking process fails\n        API-->Consumer: show failure\n    end",
    );
    assert!(output.contains("break when the booking process fails"));
    assert!(output.contains("show failure"));
}

#[test]
fn rect_block_renders_plain_frame() {
    let output = render(
        "sequenceDiagram\n    rect rgb(191, 223, 255)\n        Alice->>John: Hello\n    end",
    );
    // Unlabeled frame, rgb args not rendered
    assert!(!output.contains("rgb"));
    assert!(output.contains("Hello"));
    assert!(output.contains('┌'));
}

#[test]
fn nested_blocks_are_inset() {
    let output = render(
        "sequenceDiagram\n    loop outer\n        alt inner\n            A->>B: one\n        else other\n            B->>A: two\n        end\n    end",
    );
    assert!(output.contains("loop outer"));
    assert!(output.contains("alt inner"));
    let outer_row = output.lines().find(|l| l.contains("loop outer")).unwrap();
    let inner_row = output.lines().find(|l| l.contains("alt inner")).unwrap();
    // Outer frame starts at column 0; inner frame is inset
    assert_eq!(outer_row.find('┌'), Some(0));
    assert!(inner_row.find('┌').unwrap() > 0);
    // Inner frame's rows are inside the outer frame's side borders
    assert!(inner_row.starts_with('│'));
}

#[test]
fn block_keywords_are_case_insensitive() {
    let db = parse("sequenceDiagram\n    Loop every minute\n    A->>B: hi\n    End");
    assert!(db
        .items()
        .iter()
        .any(|i| matches!(i, SequenceItem::BlockStart { .. })));
    assert!(db
        .items()
        .iter()
        .any(|i| matches!(i, SequenceItem::BlockEnd)));
}

// ---------------------------------------------------------------------------
// Activations
// ---------------------------------------------------------------------------

#[test]
fn activation_arrow_suffixes() {
    let input =
        "sequenceDiagram\n    Alice->>+John: Hello John, how are you?\n    John-->>-Alice: Great!";
    let db = parse(input);
    // '+John' must not create a bogus participant
    let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(names, vec!["Alice", "John"]);

    let output = render(input);
    // Activation bar rendered on John's lifeline
    assert!(output.contains('║'));
}

#[test]
fn activate_deactivate_statements() {
    let output = render(
        "sequenceDiagram\n    Alice->>John: Hello John, how are you?\n    activate John\n    John-->>Alice: Great!\n    deactivate John",
    );
    assert!(output.contains('║'));
}

#[test]
fn stacked_activations_do_not_panic() {
    let output = render(
        "sequenceDiagram\n    Alice->>+John: Hello John, how are you?\n    Alice->>+John: John, can you hear me?\n    John-->>-Alice: Hi Alice, I can hear you!\n    John-->>-Alice: I feel great!",
    );
    assert!(output.contains("I feel great!"));
    assert!(output.contains('║'));
}

// ---------------------------------------------------------------------------
// Comments and lenient input handling
// ---------------------------------------------------------------------------

#[test]
fn comment_lines_are_stripped() {
    let db = parse(
        "sequenceDiagram\n    Alice->>John: Hello John, how are you?\n    %% this is a comment\n    John-->>Alice: Great!",
    );
    assert_eq!(db.message_count(), 2);
}

#[test]
fn comment_containing_arrow_is_not_a_message() {
    let db = parse("sequenceDiagram\n    %% Alice->>Bob: old msg\n    Alice->>Bob: real");
    assert_eq!(db.message_count(), 1);
    assert_eq!(db.participant_count(), 2);
    assert!(db.participants().iter().all(|p| !p.id.contains('%')));
}

#[test]
fn crlf_blank_lines_and_indentation() {
    let db =
        parse("sequenceDiagram\r\n\r\n        Alice->>Bob: Hello\r\n\r\n    Bob-->>Alice: Hi\r\n");
    assert_eq!(db.message_count(), 2);
}

#[test]
fn yaml_frontmatter_is_tolerated() {
    let db = parse(
        "---\ntitle: Order flow\nconfig:\n  sequence:\n    mirrorActors: true\n---\nsequenceDiagram\n    A->>B: Hi",
    );
    assert_eq!(db.message_count(), 1);
    assert_eq!(db.participant_count(), 2);
}

#[test]
fn init_directive_is_ignored() {
    let db = parse(
        "%%{init: { \"sequence\": { \"mirrorActors\": false }}}%%\nsequenceDiagram\n    A->>B: Hi",
    );
    assert_eq!(db.message_count(), 1);
}

// ---------------------------------------------------------------------------
// Self-messages
// ---------------------------------------------------------------------------

#[test]
fn self_message_renders_loop_back() {
    let output = render("sequenceDiagram\n    John->>John: Fight against hypochondria");
    assert!(output.contains("Fight against hypochondria"));
    // Loop-back corner shapes
    assert!(output.contains('╮'));
    assert!(output.contains('╯'));
    // The label must not overwrite the lifeline column entirely: the row
    // containing the label also contains the loop connector
    let label_row = output
        .lines()
        .find(|l| l.contains("Fight against hypochondria"))
        .unwrap();
    assert!(label_row.contains('│'));
}

#[test]
fn self_message_ascii() {
    let output = render_ascii("sequenceDiagram\n    John->>John: thinking");
    assert!(output.contains("thinking"));
    assert!(output.contains('+'));
    assert!(output.contains('<'));
}

// ---------------------------------------------------------------------------
// Autonumber
// ---------------------------------------------------------------------------

#[test]
fn autonumber_prefixes_messages() {
    let output = render(
        "sequenceDiagram\n    autonumber\n    Alice->>John: Hello John, how are you?\n    John-->>Alice: Great!",
    );
    assert!(output.contains("1. Hello John, how are you?"));
    assert!(output.contains("2. Great!"));
}

#[test]
fn autonumber_start_step_and_off() {
    let output = render(
        "sequenceDiagram\n    autonumber 10 10\n    A->>B: first\n    B->>A: second\n    autonumber off\n    A->>B: third",
    );
    assert!(output.contains("10. first"));
    assert!(output.contains("20. second"));
    assert!(output.contains("third"));
    assert!(!output.contains("30. third"));
}

// ---------------------------------------------------------------------------
// Arrow types
// ---------------------------------------------------------------------------

#[test]
fn cross_arrows() {
    let db = parse("sequenceDiagram\n    Alice-xCarl: We are too many\n    Carl--xAlice: sorry");
    let msgs: Vec<_> = db.messages().collect();
    assert_eq!(msgs[0].arrow.head, ArrowHead::Cross);
    assert_eq!(msgs[0].arrow.line, LineStyle::Solid);
    assert_eq!(msgs[1].arrow.head, ArrowHead::Cross);
    assert_eq!(msgs[1].arrow.line, LineStyle::Dotted);

    let output = render("sequenceDiagram\n    Alice-xCarl: We are too many");
    assert!(output.contains('✗'));
    let ascii = render_ascii("sequenceDiagram\n    Alice-xCarl: We are too many");
    assert!(ascii.contains('x'));
}

#[test]
fn bidirectional_arrows() {
    let db = parse("sequenceDiagram\n    Alice<<->>John: Hi\n    Alice<<-->>John: Bye");
    let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(names, vec!["Alice", "John"]);
    let msgs: Vec<_> = db.messages().collect();
    assert_eq!(msgs[0].arrow.head, ArrowHead::Bidirectional);
    assert_eq!(msgs[1].arrow.line, LineStyle::Dotted);

    let output = render("sequenceDiagram\n    Alice<<->>John: Hi");
    // Heads at both ends
    assert!(output.contains('◀'));
    assert!(output.contains('▶'));
}

// ---------------------------------------------------------------------------
// Title
// ---------------------------------------------------------------------------

#[test]
fn title_rendered_above_diagram() {
    let output = render("sequenceDiagram\n    title Animal Sounds\n    Dog->>Cat: Woof");
    let first_line = output.lines().next().unwrap();
    assert!(first_line.contains("Animal Sounds"));
}

#[test]
fn title_colon_form() {
    let output = render("sequenceDiagram\n    title: Animal Sounds\n    Dog->>Cat: Woof");
    assert!(output.lines().next().unwrap().contains("Animal Sounds"));
}

// ---------------------------------------------------------------------------
// Box participant grouping
// ---------------------------------------------------------------------------

#[test]
fn box_grouping_renders_box_around_headers() {
    let output = render(
        "sequenceDiagram\n    box Purple Alice & John\n    participant A\n    participant J\n    end\n    A->>J: Hello John, how are you?\n    J-->>A: Great!",
    );
    // Color word stripped, label shown
    assert!(output.contains("Alice & John"));
    assert!(!output.contains("Purple"));
    // Box appears above participant boxes: label is on the first line
    assert!(output.lines().next().unwrap().contains("Alice & John"));
}

#[test]
fn box_transparent_color_only_has_no_label() {
    let db = parse(
        "sequenceDiagram\n    box transparent Aqua\n    participant B\n    end\n    B->>C: hi",
    );
    assert_eq!(db.boxes().len(), 1);
    assert_eq!(db.boxes()[0].label, "");
    assert_eq!(db.boxes()[0].participants, vec!["B"]);
}

// ---------------------------------------------------------------------------
// Actor vs participant
// ---------------------------------------------------------------------------

#[test]
fn actor_renders_distinct_from_participant() {
    let output =
        render("sequenceDiagram\n    actor Alice\n    participant Bob\n    Alice->>Bob: Hi");
    // Actors get rounded corners in unicode style; participants square ones
    assert!(output.contains('╭'));
    assert!(output.contains('┌'));
}

// ---------------------------------------------------------------------------
// Labels: <br/>, entity codes, wrap prefix
// ---------------------------------------------------------------------------

#[test]
fn br_in_message_label_renders_two_lines() {
    let output = render("sequenceDiagram\n    Alice->John: Hello John,<br/>how are you?");
    assert!(output.contains("Hello John,"));
    assert!(output.contains("how are you?"));
    assert!(!output.contains("<br/>"));
    let l1 = output
        .lines()
        .position(|l| l.contains("Hello John,"))
        .unwrap();
    let l2 = output
        .lines()
        .position(|l| l.contains("how are you?"))
        .unwrap();
    assert_eq!(l2, l1 + 1);
}

#[test]
fn br_in_participant_alias_becomes_space() {
    let output =
        render("sequenceDiagram\n    participant Alice as Alice<br/>Johnson\n    Alice->>B: hi");
    assert!(output.contains("Alice Johnson"));
}

#[test]
fn entity_codes_decoded() {
    let output = render("sequenceDiagram\n    A->>B: I #9829; you#59; truly");
    assert!(output.contains("I ♥ you; truly"));
}

#[test]
fn wrap_prefix_stripped() {
    let output = render("sequenceDiagram\n    A->>B:wrap:This is a long message");
    assert!(output.contains("This is a long message"));
    assert!(!output.contains("wrap:"));
}

// ---------------------------------------------------------------------------
// Statement separators and case handling
// ---------------------------------------------------------------------------

#[test]
fn semicolon_statement_separator() {
    let db = parse("sequenceDiagram;Alice->>Bob: Hi;Bob-->>Alice: Yo");
    assert_eq!(db.message_count(), 2);
    let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(names, vec!["Alice", "Bob"]);
}

#[test]
fn keyword_case_insensitivity() {
    let db = parse("SequenceDiagram\nParticipant Alice\nAlice->>Bob: hi");
    assert_eq!(db.participants()[0].id, "Alice");
    assert_eq!(db.message_count(), 1);
}

// ---------------------------------------------------------------------------
// Graceful ignores
// ---------------------------------------------------------------------------

#[test]
fn links_properties_details_ignored() {
    let db = parse(
        "sequenceDiagram\n    participant Alice\n    participant John\n    link Alice: Dashboard @ https://dashboard.contoso.com/alice\n    links John: {\"Dashboard\": \"https://dashboard.contoso.com/john\"}\n    properties Alice: {\"class\":\"internal\"}\n    details Alice: some text\n    Alice->>John: Hello",
    );
    assert_eq!(db.participant_count(), 2);
    assert_eq!(db.message_count(), 1);
}

#[test]
fn acc_title_and_multiline_acc_descr_ignored() {
    let db = parse(
        "sequenceDiagram\naccTitle: My diagram\naccDescr: short description\naccDescr {\n  a longer\n  description\n}\nA->>B: hi",
    );
    assert_eq!(db.message_count(), 1);
    assert_eq!(db.participant_count(), 2);
}

#[test]
fn participant_type_config_stripped_with_alias() {
    let db = parse(
        "sequenceDiagram\n    participant Alice@{ \"type\" : \"database\" }\n    participant API@{ \"type\": \"boundary\", \"alias\": \"Public API\" }\n    participant Ext@{ \"type\": \"control\", \"alias\": \"Cfg\" } as External Name\n    Alice->>API: q",
    );
    assert_eq!(db.participants()[0].id, "Alice");
    assert_eq!(db.participants()[0].label, "Alice");
    assert_eq!(db.participants()[1].label, "Public API");
    // Explicit `as` wins over config alias
    assert_eq!(db.participants()[2].label, "External Name");
}

#[test]
fn central_connection_arrows_degrade() {
    let db = parse("sequenceDiagram\n    Alice->>()John: Hello\n    John()->>Alice: How are you?");
    let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(names, vec!["Alice", "John"]);
    assert_eq!(db.message_count(), 2);
}

#[test]
fn create_destroy_do_not_corrupt() {
    let db = parse(
        "sequenceDiagram\n    Alice->>Bob: Hi Bob\n    create participant Carl\n    Alice->>Carl: Hi Carl!\n    destroy Carl\n    Alice-xCarl: We are too many",
    );
    let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(names, vec!["Alice", "Bob", "Carl"]);
    assert_eq!(db.message_count(), 3);
}

// ---------------------------------------------------------------------------
// ASCII character-set rendering of new features
// ---------------------------------------------------------------------------

#[test]
fn ascii_output_has_no_unicode() {
    let output = render_ascii(
        "sequenceDiagram\n    autonumber\n    actor Alice\n    Alice->>+John: Hello\n    loop check\n        John->>John: think\n    end\n    Note over Alice,John: interaction\n    John-->>-Alice: Great!",
    );
    assert!(output.is_ascii(), "output must be pure ASCII:\n{}", output);
    assert!(output.contains("loop check"));
    assert!(output.contains("interaction"));
    assert!(output.contains('#')); // activation bar
}

// ---------------------------------------------------------------------------
// Full docs example (smoke test)
// ---------------------------------------------------------------------------

#[test]
fn mermaid_docs_hero_example() {
    let output = render(
        "sequenceDiagram\n    Alice->>+John: Hello John, how are you?\n    Alice->>+John: John, can you hear me?\n    John-->>-Alice: Hi Alice, I can hear you!\n    John-->>-Alice: I feel great!",
    );
    assert!(output.contains("Alice"));
    assert!(output.contains("John"));
    assert!(output.contains("Hello John, how are you?"));
    assert!(output.contains("I feel great!"));
}

#[test]
fn mermaid_docs_loop_example() {
    let output = render(
        "sequenceDiagram\n    Alice->John: Hello John, how are you?\n    loop Every minute\n        John-->Alice: Great!\n    end",
    );
    assert!(output.contains("loop Every minute"));
    assert!(output.contains("Great!"));
}

/// Mermaid ends the message at `;` and draws `&lt` as text. It decodes only `#...;`.
#[test]
fn sequence_text_decodes_only_the_hash_form() {
    let output =
        figurehead::render("sequenceDiagram\n    A->>B: a &lt; b\n    A->>B: x &#35; #lt; y")
            .unwrap();
    assert!(output.contains("a &lt─"), "{output}");
    assert!(output.contains("x &# < y"), "{output}");
}

#[test]
fn sequence_accepts_breaks_in_any_letter_case() {
    let output = figurehead::render(
        "sequenceDiagram\n    participant A as One<BR  />Two\n    A->>A: first<Br>second",
    )
    .unwrap();
    assert!(output.contains("One Two"), "{output}");
    assert!(!output.contains("<Br>"), "{output}");
}
