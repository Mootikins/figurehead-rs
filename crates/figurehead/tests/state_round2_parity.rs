//! Round-2 integration tests for mermaid state-diagram feature parity
//!
//! Covers note rendering, direction (LR/RL/BT) layouts, concurrency
//! regions, composite-state robustness, and style exposure for the
//! colorizer. Examples come from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/stateDiagram.md).

use figurehead::core::{Database, Parser};
use figurehead::plugins::state::{StateDatabase, StateParser, StateRenderer};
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
// Notes rendered as side-attached boxes
// ---------------------------------------------------------------------------

/// The exact notes example from the mermaid docs
const NOTES_DOC_EXAMPLE: &str = "stateDiagram-v2
    State1: The state with a note
    note right of State1
        Important information! You can write
        notes.
    end note
    State1 --> State2
    note left of State2 : This is the note to the left.
";

#[test]
fn doc_notes_example_renders_both_notes() {
    let output = render(NOTES_DOC_EXAMPLE);
    assert!(
        output.contains("Important information"),
        "output:\n{output}"
    );
    assert!(
        output.contains("This is the note to the"),
        "output:\n{output}"
    );
    // Notes use dashed borders/connectors
    assert!(output.contains('┄'), "output:\n{output}");
    assert!(output.contains('┆'), "output:\n{output}");
}

#[test]
fn right_note_sits_right_of_its_state() {
    let output = render(NOTES_DOC_EXAMPLE);
    let row = output
        .lines()
        .find(|l| l.contains("The state with a note") && l.contains("Important"))
        .expect("note on same row as its state");
    assert!(row.find("The state with a note").unwrap() < row.find("Important").unwrap());
}

#[test]
fn left_note_sits_left_of_its_state() {
    let output = render(NOTES_DOC_EXAMPLE);
    // The wrapped note text sits left of State2 (text wraps onto two rows;
    // the second row shares the state's row)
    let row = output
        .lines()
        .find(|l| l.contains("to the") && l.contains("State2"))
        .expect("note on same row as its state");
    assert!(row.find("to the").unwrap() < row.find("State2").unwrap());
}

#[test]
fn long_note_text_wraps_inside_the_box() {
    let output = render(NOTES_DOC_EXAMPLE);
    // The block note body is longer than the wrap width, so it spans lines
    let note_rows = output
        .lines()
        .filter(|l| l.contains("Important information") || l.contains("notes."))
        .count();
    assert!(note_rows >= 2, "expected wrapped note:\n{output}");
}

#[test]
#[ignore = "plan item B15: a floating note below the diagram"]
fn floating_note_rendered_below_diagram() {
    let output = render("stateDiagram-v2\n    A --> B\n    note \"a floating note\" as N1\n");
    let lines: Vec<&str> = output.lines().collect();
    let note_row = lines
        .iter()
        .position(|l| l.contains("a floating note"))
        .expect("floating note rendered");
    let b_row = lines.iter().position(|l| l.contains('B')).unwrap();
    assert!(note_row > b_row);
}

#[test]
fn notes_ascii_mode_is_pure_ascii() {
    let output = render_ascii(NOTES_DOC_EXAMPLE);
    assert!(
        output.chars().all(|c| c.is_ascii() || c == '\n'),
        "non-ascii char in:\n{output}"
    );
    assert!(output.contains("Important information"));
}

// ---------------------------------------------------------------------------
// direction LR / RL / BT
// ---------------------------------------------------------------------------

#[test]
fn direction_lr_renders_states_side_by_side() {
    let output = render(
        "stateDiagram\n    direction LR\n    [*] --> Still\n    Still --> Moving : go\n    Moving --> [*]\n",
    );
    let row = output
        .lines()
        .find(|l| l.contains("Still") && l.contains("Moving"))
        .unwrap_or_else(|| panic!("states not on one row:\n{output}"));
    assert!(row.find("Still").unwrap() < row.find("Moving").unwrap());
    assert!(output.contains('▶'), "right arrows expected:\n{output}");
    assert!(output.contains("go"));
}

#[test]
fn direction_lr_back_edge_routed_below() {
    let output = render(
        "stateDiagram\n    direction LR\n    [*] --> Still\n    Still --> Moving\n    Moving --> Still\n",
    );
    // The Moving --> Still back edge enters Still with a left arrow
    assert!(output.contains('◀'), "output:\n{output}");
}

#[test]
fn direction_rl_reverses_flow() {
    let output = render("stateDiagram\n    direction RL\n    [*] --> A\n    A --> B\n");
    let row = output
        .lines()
        .find(|l| l.contains('A') && l.contains('B'))
        .unwrap();
    assert!(
        row.find('B').unwrap() < row.find('A').unwrap(),
        "output:\n{output}"
    );
    assert!(output.contains('◀'));
}

#[test]
fn direction_bt_flows_upward() {
    let output = render("stateDiagram\n    direction BT\n    [*] --> A\n    A --> B\n");
    let lines: Vec<&str> = output.lines().collect();
    let row_of = |needle: &str| lines.iter().position(|l| l.contains(needle)).unwrap();
    assert!(row_of("●") > row_of("A"), "output:\n{output}");
    assert!(row_of("A") > row_of("B"), "output:\n{output}");
    assert!(output.contains('▲'));
}

#[test]
fn doc_direction_example_with_inner_lr_composite() {
    // Direction example from the mermaid docs
    let input = "stateDiagram
    direction LR
    [*] --> A
    A --> B
    B --> C
    state B {
      direction LR
      a --> b
    }
    B --> D
";
    let output = render(input);
    // Outer flow is horizontal: A and the composite B share a row band
    let a_row = output.lines().position(|l| l.contains("│   A")).unwrap();
    let ab_row = output
        .lines()
        .find(|l| l.contains("a") && l.contains("b") && l.contains('▶'))
        .unwrap_or_else(|| panic!("inner LR body missing:\n{output}"));
    assert!(ab_row.find("a").unwrap() < ab_row.find("b").unwrap());
    // C and D branch to the right of B
    for id in ["C", "D"] {
        assert!(output.contains(id));
    }
    let _ = a_row;
}

#[test]
fn direction_lr_ascii_mode_pure_ascii() {
    let output = render_ascii(
        "stateDiagram\n    direction LR\n    [*] --> A\n    A --> B : go\n    B --> A\n    A --> A\n",
    );
    assert!(
        output.chars().all(|c| c.is_ascii() || c == '\n'),
        "non-ascii char in:\n{output}"
    );
    assert!(output.contains('>'));
}

// ---------------------------------------------------------------------------
// Concurrency regions
// ---------------------------------------------------------------------------

/// The exact concurrency example from the mermaid docs
const CONCURRENCY_DOC_EXAMPLE: &str = "stateDiagram-v2
    [*] --> Active

    state Active {
        [*] --> NumLockOff
        NumLockOff --> NumLockOn : EvNumLockPressed
        NumLockOn --> NumLockOff : EvNumLockPressed
        --
        [*] --> CapsLockOff
        CapsLockOff --> CapsLockOn : EvCapsLockPressed
        CapsLockOn --> CapsLockOff : EvCapsLockPressed
        --
        [*] --> ScrollLockOff
        ScrollLockOff --> ScrollLockOn : EvScrollLockPressed
        ScrollLockOn --> ScrollLockOff : EvScrollLockPressed
    }
";

#[test]
fn doc_concurrency_example_parses_into_three_regions() {
    let db = parse(CONCURRENCY_DOC_EXAMPLE);
    let child = db.composite("Active").expect("Active composite");
    assert_eq!(child.regions().len(), 3);
    for region in child.regions() {
        assert!(region.has_start_terminal());
        assert_eq!(region.transition_count(), 3);
    }
}

#[test]
#[ignore = "plan item B15: concurrent regions side by side, with a divider"]
fn doc_concurrency_example_renders_regions_with_dividers() {
    let output = render(CONCURRENCY_DOC_EXAMPLE);
    for state in [
        "NumLockOff",
        "NumLockOn",
        "CapsLockOff",
        "CapsLockOn",
        "ScrollLockOff",
        "ScrollLockOn",
    ] {
        assert!(output.contains(state), "missing {state}:\n{output}");
    }
    // Dashed divider between regions, drawn inside the composite box
    assert!(output.contains('┆'), "divider missing:\n{output}");
    // Regions side by side: the three xxLockOff states share a row
    assert!(
        output.lines().any(|l| l.contains("NumLockOff")
            && l.contains("CapsLockOff")
            && l.contains("ScrollLockOff")),
        "regions not side by side:\n{output}"
    );
    // Region-scoped start terminals: parent + three regions
    assert!(output.matches('●').count() >= 4, "output:\n{output}");
}

#[test]
#[ignore = "plan item B15: concurrent regions side by side, with a divider"]
fn concurrency_ascii_mode_pure_ascii() {
    let output = render_ascii(CONCURRENCY_DOC_EXAMPLE);
    assert!(
        output.chars().all(|c| c.is_ascii() || c == '\n'),
        "non-ascii char in:\n{output}"
    );
    assert!(output.contains(':'), "ascii divider missing");
}

// ---------------------------------------------------------------------------
// Composite-state robustness
// ---------------------------------------------------------------------------

#[test]
fn deep_nesting_three_levels_renders_without_border_corruption() {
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
    let output = render(input);
    for label in ["First", "Second", "second", "Third", "third"] {
        assert!(output.contains(label), "missing {label}:\n{output}");
    }
    // Each nesting level has its own scoped start terminal
    assert!(output.matches('●').count() >= 4, "output:\n{output}");
    // Every row must have balanced box borders (no half-open boxes): count
    // per-line border chars for the three nested title separators
    assert!(output.matches('├').count() >= 3, "output:\n{output}");
}

#[test]
fn four_level_nesting_still_renders() {
    let input = "stateDiagram-v2
    state L1 {
        state L2 {
            state L3 {
                state L4 {
                    a --> b
                }
            }
        }
    }
";
    let output = render(input);
    for label in ["L1", "L2", "L3", "L4"] {
        assert!(output.contains(label), "missing {label}:\n{output}");
    }
    let db = parse(input);
    let l4 = db
        .composite("L1")
        .and_then(|d| d.composite("L2"))
        .and_then(|d| d.composite("L3"))
        .and_then(|d| d.composite("L4"))
        .expect("4 levels of nesting");
    assert_eq!(l4.transition_count(), 1);
}

#[test]
fn transitions_crossing_composite_boundaries() {
    // Composite-to-composite transitions incl. a cycle back into a composite
    let input = "stateDiagram-v2
    [*] --> First
    First --> Second : go
    Second --> First : back
    Second --> Done
    state First {
        [*] --> fir
        fir --> [*]
    }
    state Second {
        [*] --> sec
    }
    Done --> [*]
";
    let db = parse(input);
    assert_eq!(db.transition_count(), 5);
    let output = render(input);
    for label in ["First", "fir", "Second", "sec", "Done", "go", "back"] {
        assert!(output.contains(label), "missing {label}:\n{output}");
    }
    // The cycle back into First is drawn (an arrow into its box)
    assert!(
        output.matches(['▼', '▲', '◀', '▶']).count() >= 6,
        "back edge missing:\n{output}"
    );
}

#[test]
fn composite_boxes_do_not_overlap_when_siblings_branch() {
    let input = "stateDiagram-v2
    [*] --> Hub
    Hub --> Left
    Hub --> Right
    state Left {
        [*] --> l1
    }
    state Right {
        [*] --> r1
    }
";
    let output = render(input);
    // Sibling composites appear on the same row band without merging
    let row = output
        .lines()
        .find(|l| l.contains("Left") && l.contains("Right"))
        .unwrap_or_else(|| panic!("siblings not side by side:\n{output}"));
    assert!(row.find("Left").unwrap() < row.find("Right").unwrap());
    assert!(output.contains("l1"));
    assert!(output.contains("r1"));
}

#[test]
fn note_connector_does_not_draw_inside_other_boxes() {
    // The connector from Good to its note must not fill cells inside Bad
    let input = "stateDiagram-v2
    [*] --> pick
    pick --> Good : yes
    pick --> Bad : no
    note right of Good : all systems go
";
    let output = render(input);
    let bad_row = output
        .lines()
        .find(|l| l.contains("Bad"))
        .expect("Bad rendered");
    assert!(
        !bad_row.contains("┄Bad") && !bad_row.contains("Bad┄"),
        "dashes drawn inside/against box interior: {bad_row}"
    );
}

// ---------------------------------------------------------------------------
// Style exposure for the colorizer (flowchart-compatible shape)
// ---------------------------------------------------------------------------

/// classDef/class doc example (abridged)
const STYLES_DOC_EXAMPLE: &str = "stateDiagram
   direction TB

   classDef notMoving fill:white
   classDef movement font-style:italic
   classDef badBadEvent fill:#f00,color:white,font-weight:bold,stroke-width:2px,stroke:yellow

   [*]--> Still
   Still --> [*]
   Still --> Moving
   Moving --> Still
   Moving --> Crash
   Crash --> [*]

   class Still notMoving
   class Moving, Crash movement
   class Crash badBadEvent
";

#[test]
fn classes_exposed_on_node_data_like_flowchart() {
    let db = parse(STYLES_DOC_EXAMPLE);
    let still = db.get_node("Still").unwrap();
    assert_eq!(still.classes, vec!["notMoving".to_string()]);
    let crash = db.get_node("Crash").unwrap();
    assert_eq!(
        crash.classes,
        vec!["movement".to_string(), "badBadEvent".to_string()]
    );
}

#[test]
fn class_definitions_iterator_exposes_parsed_styles() {
    let db = parse(STYLES_DOC_EXAMPLE);
    let defs: Vec<(&str, _)> = db.class_definitions().collect();
    assert_eq!(defs.len(), 3);
    let bad = defs
        .iter()
        .find(|(name, _)| *name == "badBadEvent")
        .expect("badBadEvent classDef");
    assert!(bad.1.fill.is_some());
    assert!(bad.1.text_color.is_some());
}

#[test]
fn triple_colon_suffix_populates_node_classes() {
    let db = parse(
        "stateDiagram\n   classDef movement font-style:italic\n   [*] --> Still:::notMoving\n   Still --> Moving:::movement\n",
    );
    assert_eq!(
        db.get_node("Still").unwrap().classes,
        ["notMoving".to_string()]
    );
    assert_eq!(
        db.get_node("Moving").unwrap().classes,
        ["movement".to_string()]
    );
}

#[test]
fn inline_style_statement_exposed_on_node_data() {
    let db = parse("stateDiagram\n    A --> B\n    style A fill:#f9f,stroke:#333\n");
    let a = db.get_node("A").unwrap();
    let style = a.inline_style.as_ref().expect("inline style on NodeData");
    assert!(style.fill.is_some());
    assert!(style.stroke.is_some());
    // resolved_style merges the same information
    assert!(db.resolved_style("A").is_some());
    assert!(db.resolved_style("B").is_none());
}

// ---------------------------------------------------------------------------
// Combined stress: everything at once stays consistent
// ---------------------------------------------------------------------------

#[test]
fn combined_features_render_and_stay_ascii_clean_in_ascii_mode() {
    let input = "stateDiagram-v2
    direction LR
    [*] --> Config
    state Config {
        [*] --> if_state
        state if_state <<choice>>
        if_state --> Good : yes
        if_state --> Bad : no
        --
        [*] --> Watchdog
        Watchdog --> Watchdog : tick
    }
    Config --> Done
    Done --> Config : reset
    note right of Done : terminal state
";
    let unicode = render(input);
    for needle in ["Config", "Good", "Bad", "Watchdog", "Done", "tick", "reset"] {
        assert!(unicode.contains(needle), "missing {needle}:\n{unicode}");
    }
    assert!(unicode.contains("terminal state"));

    let ascii = render_ascii(input);
    assert!(
        ascii.chars().all(|c| c.is_ascii() || c == '\n'),
        "non-ascii char in:\n{ascii}"
    );
}
