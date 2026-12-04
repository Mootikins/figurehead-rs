//! Integration tests for mermaid state-diagram feature parity
//!
//! Each test uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/stateDiagram.md).

use figurehead::core::{Parser, StyleDefinition};
use figurehead::plugins::state::{
    NotePosition, StateDatabase, StateKind, StateParser, StateRenderer,
};
use figurehead::CharacterSet;

fn parse(input: &str) -> StateDatabase {
    let parser = StateParser::new();
    let mut db = StateDatabase::new();
    parser.parse(input, &mut db).expect("parse failed");
    db
}

fn render(input: &str) -> String {
    let db = parse(input);
    StateRenderer::new().render(&db).expect("render failed")
}

fn render_ascii(input: &str) -> String {
    let db = parse(input);
    StateRenderer::with_style(CharacterSet::Ascii)
        .render(&db)
        .expect("render failed")
}

// ---------------------------------------------------------------------------
// Colon description statement
// ---------------------------------------------------------------------------

#[test]
fn colon_description_statement_creates_and_labels_state() {
    let db = parse("stateDiagram-v2\n    s2 : This is a state description\n");
    let node = db.get_node("s2").expect("state s2 must exist");
    assert_eq!(node.label, "This is a state description");
}

#[test]
fn colon_description_applies_to_state_created_by_transition() {
    let output = render(
        "stateDiagram-v2\n    [*] --> NamedComposite\n    NamedComposite: Another Composite\n",
    );
    assert!(output.contains("Another Composite"));
    assert!(!output.contains("NamedComposite"));
}

// ---------------------------------------------------------------------------
// Standalone state declarations
// ---------------------------------------------------------------------------

#[test]
fn bare_identifier_declares_state() {
    let db = parse("stateDiagram-v2\n    stateId\n");
    assert!(db.get_node("stateId").is_some());
    assert!(render("stateDiagram-v2\n    stateId\n").contains("stateId"));
}

#[test]
fn state_keyword_declares_state() {
    let db = parse("stateDiagram-v2\n    state Configuring\n");
    assert!(db.get_node("Configuring").is_some());
}

#[test]
fn diagram_of_only_bare_states_renders() {
    let output = render("stateDiagram-v2\n    A\n    B\n");
    assert!(output.contains('A'));
    assert!(output.contains('B'));
}

// ---------------------------------------------------------------------------
// state "description" as id
// ---------------------------------------------------------------------------

#[test]
fn quoted_description_as_id() {
    let db = parse("stateDiagram-v2\n    state \"This is a state description\" as s2\n");
    assert_eq!(
        db.get_node("s2").unwrap().label,
        "This is a state description"
    );
}

#[test]
fn quoted_description_keywords_are_case_insensitive() {
    let db = parse("stateDiagram-v2\n    STATE \"desc\" AS s1\n");
    assert_eq!(db.get_node("s1").unwrap().label, "desc");
}

// ---------------------------------------------------------------------------
// Composite / nested states
// ---------------------------------------------------------------------------

#[test]
fn composite_state_parses_into_nested_database() {
    let db = parse(
        "stateDiagram-v2\n    [*] --> First\n    state First {\n        [*] --> second\n        second --> [*]\n    }\n",
    );
    assert_eq!(db.kind_of("First"), StateKind::Composite);
    let child = db.composite("First").expect("nested database");
    assert_eq!(child.transition_count(), 2);
    // Nested [*] terminals are scoped to the composite, not merged globally
    assert!(child.has_start_terminal());
    assert!(child.has_end_terminal());
    assert!(!db.has_end_terminal());
    // Inner states do not leak to the top level
    assert!(db.get_node("second").is_none());
}

#[test]
fn composite_renders_as_enclosing_box_with_children() {
    let output = render(
        "stateDiagram-v2\n    [*] --> First\n    state First {\n        [*] --> second\n        second --> [*]\n    }\n",
    );
    assert!(output.contains("First"));
    assert!(output.contains("second"));
    // Both the parent start terminal and the nested one are drawn
    assert!(output.matches('●').count() >= 2, "output:\n{output}");
    // Title separator row present
    assert!(output.contains('├'));
}

#[test]
fn multiple_nesting_layers() {
    let input = "stateDiagram-v2
    [*] --> First

    state First {
        [*] --> Second

        state Second {
            [*] --> second
            second --> Third

            state Third {
                [*] --> third
                third --> [*]
            }
        }
    }
";
    let db = parse(input);
    let first = db.composite("First").unwrap();
    let second = first.composite("Second").unwrap();
    let third = second.composite("Third").unwrap();
    assert_eq!(third.transition_count(), 2);

    let output = render(input);
    assert!(output.contains("Third"));
    assert!(output.contains("third"));
}

#[test]
fn transitions_between_composite_states() {
    let input = "stateDiagram-v2
    [*] --> First
    First --> Second
    First --> Third

    state First {
        [*] --> fir
        fir --> [*]
    }
    state Second {
        [*] --> sec
        sec --> [*]
    }
    state Third {
        [*] --> thi
        thi --> [*]
    }
";
    let db = parse(input);
    assert_eq!(db.transition_count(), 3);
    for id in ["First", "Second", "Third"] {
        assert_eq!(db.kind_of(id), StateKind::Composite);
    }
    let output = render(input);
    for label in ["fir", "sec", "thi"] {
        assert!(output.contains(label), "missing {label}:\n{output}");
    }
}

#[test]
fn named_composite_with_quoted_description() {
    let db =
        parse("stateDiagram-v2\n    state \"A pretty name\" as Named {\n        a --> b\n    }\n");
    assert_eq!(db.get_node("Named").unwrap().label, "A pretty name");
    let child = db.composite("Named").unwrap();
    assert_eq!(child.transition_count(), 1);
}

// ---------------------------------------------------------------------------
// Choice / fork / join pseudo-states
// ---------------------------------------------------------------------------

#[test]
fn choice_renders_as_diamond_without_label() {
    let input = "stateDiagram-v2
    state if_state <<choice>>
    [*] --> IsPositive
    IsPositive --> if_state
    if_state --> False: if n < 0
    if_state --> True : if n >= 0
";
    let db = parse(input);
    assert_eq!(db.kind_of("if_state"), StateKind::Choice);
    let output = render(input);
    assert!(output.contains('◇'), "output:\n{output}");
    assert!(!output.contains("if_state"));
    assert!(output.contains("if n < 0"));
    assert!(output.contains("if n >= 0"));
}

#[test]
fn fork_and_join_render_as_bars() {
    let input = "stateDiagram-v2
    state fork_state <<fork>>
      [*] --> fork_state
      fork_state --> State2
      fork_state --> State3

      state join_state <<join>>
      State2 --> join_state
      State3 --> join_state
      join_state --> State4
      State4 --> [*]
";
    let db = parse(input);
    assert_eq!(db.kind_of("fork_state"), StateKind::Fork);
    assert_eq!(db.kind_of("join_state"), StateKind::Join);
    let output = render(input);
    // A bar: a row of `═`, with the ports of its lines
    let bar = |l: &str| {
        l.trim()
            .chars()
            .all(|c| matches!(c, '═' | '╦' | '╩' | '╤' | '╧'))
    };
    let bars = output.lines().filter(|l| l.contains('═') && bar(l)).count();
    assert_eq!(bars, 2, "output:\n{output}");
    assert!(!output.contains("fork_state"));
    assert!(!output.contains("join_state"));
}

#[test]
fn fork_join_ascii_mode_uses_equals_bar() {
    let input = "stateDiagram-v2\n    state f <<fork>>\n    [*] --> f\n";
    let output = render_ascii(input);
    assert!(output.contains("====="), "output:\n{output}");
}

#[test]
fn double_bracket_modifier_variants_accepted() {
    let db = parse(
        "stateDiagram-v2\n    state c [[choice]]\n    state f [[fork]]\n    state j [[join]]\n",
    );
    assert_eq!(db.kind_of("c"), StateKind::Choice);
    assert_eq!(db.kind_of("f"), StateKind::Fork);
    assert_eq!(db.kind_of("j"), StateKind::Join);
}

// ---------------------------------------------------------------------------
// Cycles, back edges, self loops
// ---------------------------------------------------------------------------

#[test]
fn flagship_example_renders_all_transitions() {
    // First example in the mermaid stateDiagram docs
    let input = "stateDiagram-v2
    [*] --> Still
    Still --> [*]

    Still --> Moving
    Moving --> Still
    Moving --> Crash
    Crash --> [*]
";
    let output = render(input);
    for label in ["Still", "Moving", "Crash"] {
        assert!(output.contains(label));
    }
    // The upward Moving --> Still edge must produce a visible arrow
    let arrows = output.matches(['▼', '▲', '◀', '▶']).count();
    assert!(arrows >= 5, "expected at least 5 arrowheads:\n{output}");
}

#[test]
fn self_loop_is_rendered() {
    let output = render("stateDiagram-v2\n    A --> A : retry\n");
    assert!(output.contains(['▼', '▲', '◀', '▶']), "output:\n{output}");
    assert!(output.contains("retry"));
}

#[test]
fn back_edge_ascii_mode() {
    let output = render_ascii("stateDiagram-v2\n    Still --> Moving\n    Moving --> Still\n");
    assert!(output.contains('^'), "output:\n{output}");
    // No unicode leaks in ascii mode
    assert!(output.chars().all(|c| c.is_ascii() || c == '\n'));
}

// ---------------------------------------------------------------------------
// classDef / class / ::: / style statements
// ---------------------------------------------------------------------------

#[test]
fn class_suffix_on_transition_no_longer_corrupts_label() {
    let input = "stateDiagram-v2
    classDef badBadEvent fill:#f00,color:white,font-weight:bold
    [*] --> Still:::notMoving
    Crash:::badBadEvent --> [*]
";
    let db = parse(input);
    assert_eq!(db.transition_count(), 2);
    assert!(db.transitions().iter().all(|t| t.label.is_none()));
    assert_eq!(db.classes_of("Still"), ["notMoving".to_string()]);
    assert_eq!(db.classes_of("Crash"), ["badBadEvent".to_string()]);

    let output = render(input);
    assert!(!output.contains("::"), "output:\n{output}");
    assert!(!output.contains("badBadEvent"));
}

#[test]
fn classdef_statement_stores_style() {
    let db = parse("stateDiagram-v2\n    classDef movement font-style:italic\n    classDef badBadEvent fill:#f00,color:white\n    [*] --> Crash\n    class Crash badBadEvent\n");
    assert_eq!(db.class_defs().len(), 2);
    let style = db.resolved_style("Crash").expect("style resolved");
    assert!(style.fill.is_some());
    assert!(style.text_color.is_some());
}

#[test]
fn class_statement_applies_to_multiple_states() {
    let db = parse(
        "stateDiagram-v2
    classDef movement fill:#0f0
    Still --> Moving
    Moving --> Crash
    class Moving, Crash movement
",
    );
    assert_eq!(db.classes_of("Moving"), ["movement".to_string()]);
    assert_eq!(db.classes_of("Crash"), ["movement".to_string()]);
}

#[test]
fn style_statement_parsed_and_stored() {
    let db = parse("stateDiagram-v2\n    A --> B\n    style A fill:#f9f,stroke:#333\n");
    let style = db.resolved_style("A").expect("style stored");
    assert!(style.fill.is_some());
    assert_eq!(style, {
        let mut s = StyleDefinition::default();
        s.merge(&StyleDefinition::parse("fill:#f9f,stroke:#333"));
        s
    });
}

// ---------------------------------------------------------------------------
// Notes
// ---------------------------------------------------------------------------

#[test]
fn block_note_consumed_without_phantom_states() {
    // Doc example; note body contains text that must not become states
    let input = "stateDiagram-v2
    State1: The state with a note
    note right of State1
        Important information! You can write
        notes.
    end note
    State1 --> State2
    note left of State2 : This is the note to the left.
";
    let db = parse(input);
    assert_eq!(db.notes().len(), 2);
    assert_eq!(db.notes()[0].position, NotePosition::RightOf);
    assert_eq!(db.notes()[0].target.as_deref(), Some("State1"));
    assert!(db.notes()[0].text.contains("Important information"));
    assert_eq!(db.notes()[1].position, NotePosition::LeftOf);
    assert_eq!(db.transition_count(), 1);
    assert_eq!(db.state_count(), 2);
}

#[test]
fn note_body_with_arrow_does_not_create_transitions() {
    let input = "stateDiagram-v2
    note right of A
        watch --> out
    end note
    A --> B
";
    let db = parse(input);
    assert!(db.get_node("watch").is_none());
    assert!(db.get_node("out").is_none());
    assert_eq!(db.transition_count(), 1);
}

#[test]
fn floating_note_parsed() {
    let db = parse("stateDiagram-v2\n    A --> B\n    note \"floating note\" as N1\n");
    assert_eq!(db.notes().len(), 1);
    assert_eq!(db.notes()[0].position, NotePosition::Floating);
    assert_eq!(db.notes()[0].text, "floating note");
}

// ---------------------------------------------------------------------------
// Comments
// ---------------------------------------------------------------------------

#[test]
fn trailing_comments_stripped_from_statements() {
    // From the docs comments example
    let input = "stateDiagram-v2
    [*] --> Still
    Still --> [*]
%% this is a comment
    Still --> Moving
    Moving --> Still %% another comment
    Moving --> Crash
    Crash --> [*]
";
    let db = parse(input);
    assert_eq!(db.transition_count(), 6);
    assert!(db.transitions().iter().all(|t| t
        .label
        .as_deref()
        .map(|l| !l.contains("comment"))
        .unwrap_or(true)));
}

#[test]
fn trailing_comment_after_label_not_swallowed_into_label() {
    let db = parse("stateDiagram-v2\n    A --> B : go %% hidden\n");
    assert_eq!(db.transitions()[0].label.as_deref(), Some("go"));
}

#[test]
fn hash_comments_skipped() {
    let db = parse("stateDiagram-v2\n# skipped by mermaid lexer\n    A --> B\n");
    assert_eq!(db.transition_count(), 1);
}

// ---------------------------------------------------------------------------
// direction statement
// ---------------------------------------------------------------------------

#[test]
fn direction_statement_parsed_and_stored() {
    let db = parse("stateDiagram\n    direction LR\n    [*] --> A\n    A --> B\n");
    assert_eq!(db.direction(), Some("LR"));
    assert_eq!(db.transition_count(), 2);
}

#[test]
fn direction_inside_composite_parsed() {
    let db = parse("stateDiagram\n    state B {\n      direction LR\n      a --> b\n    }\n");
    let child = db.composite("B").unwrap();
    assert_eq!(child.direction(), Some("LR"));
}

// ---------------------------------------------------------------------------
// Frontmatter / preprocessing tolerance
// ---------------------------------------------------------------------------

#[test]
fn frontmatter_title_rendered_as_heading() {
    let input =
        "---\ntitle: Simple sample\n---\nstateDiagram-v2\n    [*] --> Still\n    Still --> [*]\n";
    let db = parse(input);
    assert_eq!(db.title(), Some("Simple sample"));
    let output = render(input);
    assert!(output.lines().next().unwrap().contains("Simple sample"));
}

#[test]
fn crlf_blank_lines_and_indentation_tolerated() {
    let input = "stateDiagram-v2\r\n\r\n\t[*] --> Idle\r\n        Idle --> [*]\r\n";
    let db = parse(input);
    assert_eq!(db.transition_count(), 2);
}

#[test]
fn init_directive_line_ignored() {
    let db = parse("%%{init: {'theme': 'dark'}}%%\nstateDiagram-v2\n    A --> B\n");
    assert_eq!(db.transition_count(), 1);
}

// ---------------------------------------------------------------------------
// Broader identifier charset
// ---------------------------------------------------------------------------

#[test]
fn dotted_identifiers_accepted() {
    let db = parse("stateDiagram-v2\n    state.one --> state.two\n");
    assert!(db.get_node("state.one").is_some());
    assert!(db.get_node("state.two").is_some());
}

// ---------------------------------------------------------------------------
// Graceful ignore statements
// ---------------------------------------------------------------------------

#[test]
fn interactivity_and_accessibility_statements_ignored() {
    let input = "stateDiagram-v2
    accTitle: Accessible title
    accDescr: Accessible description
    accDescr {
        multi
        line
    }
    A --> B
    click A \"https://example.com\" \"tooltip\"
    scale 350 width
    hide empty description
";
    let db = parse(input);
    assert_eq!(db.transition_count(), 1);
    assert_eq!(db.state_count(), 2);
    // accDescr block body must not leak into states
    assert!(db.get_node("multi").is_none());
}

#[test]
fn concurrency_divider_tolerated_without_corruption() {
    // Concurrency layout is deferred; sections merge but must not error
    let input = "stateDiagram-v2
    [*] --> Active
    state Active {
        [*] --> NumLockOff
        --
        [*] --> CapsLockOff
    }
";
    let db = parse(input);
    let child = db.composite("Active").unwrap();
    assert!(child.get_node("NumLockOff").is_some());
    assert!(child.get_node("CapsLockOff").is_some());
}

// ---------------------------------------------------------------------------
// Character-set (ascii vs unicode) coverage
// ---------------------------------------------------------------------------

#[test]
fn ascii_mode_output_is_pure_ascii() {
    let input = "stateDiagram-v2
    state c <<choice>>
    state f <<fork>>
    [*] --> c
    c --> f
    f --> f
    state Comp {
        [*] --> inner
    }
    f --> Comp
    Comp --> [*]
";
    let output = render_ascii(input);
    assert!(output.is_ascii(), "non-ascii char in:\n{output}");
    assert!(output.contains("(*)"));
}

#[test]
fn a_duplicate_transition_draws_one_straight_line() {
    for (wrap, close) in [("", ""), ("state C {\n", "}\n")] {
        let once = render(&format!("stateDiagram-v2\n{wrap}A --> B\n{close}"));
        let twice = render(&format!("stateDiagram-v2\n{wrap}A --> B\nA --> B\n{close}"));
        assert_eq!(twice, once);
    }
    // Two splits that end at one state: no transition gets lost (2 from
    // the start, and 4 more)
    let output =
        render("stateDiagram-v2\n[*] --> A\n[*] --> B\nA --> C\nA --> D\nB --> C\nB --> D\n");
    assert_eq!(output.matches('▼').count(), 6, "{output}");
}
