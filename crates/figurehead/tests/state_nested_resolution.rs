//! Regression tests: transitions (and other statements) referencing a
//! composite's inner state from outside must resolve against the full
//! nested tree instead of silently creating a duplicate top-level state.
//!
//! Mermaid semantics: state ids are global; the first declaration wins
//! placement.

use figurehead::core::Parser;
use figurehead::plugins::state::{StateDatabase, StateParser, StateRenderer};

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

const OUTSIDE_REFERENCE: &str = "stateDiagram-v2
    state Parent {
        Child
    }
    [*] --> Parent
    Other --> Child
";

#[test]
fn transition_to_nested_state_does_not_duplicate_it_at_top_level() {
    let db = parse(OUTSIDE_REFERENCE);

    // Child stays where it was first declared: inside Parent
    assert!(
        !db.states().iter().any(|s| s.id == "Child"),
        "Child leaked to top level: {:?}",
        db.states().iter().map(|s| &s.id).collect::<Vec<_>>()
    );
    let child_db = db.composite("Parent").expect("Parent is composite");
    assert!(child_db.states().iter().any(|s| s.id == "Child"));

    // The outside transition keeps the inner state: the line reaches it
    // (plan 2.1, decision D7)
    assert!(
        db.transitions()
            .iter()
            .any(|t| t.from == "Other" && t.to == "Child"),
        "transitions: {:?}",
        db.transitions()
    );
}

#[test]
fn nested_state_rendered_exactly_once() {
    let output = render(OUTSIDE_REFERENCE);
    let child_count = output.matches("Child").count();
    assert_eq!(child_count, 1, "output:\n{output}");
}

#[test]
fn transition_from_nested_state_keeps_the_inner_state() {
    let input = "stateDiagram-v2
    state Parent {
        Child
    }
    Child --> Other
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "Child"));
    assert!(db
        .transitions()
        .iter()
        .any(|t| t.from == "Child" && t.to == "Other"));
}

#[test]
fn transition_between_states_of_same_composite_delegates_inside() {
    let input = "stateDiagram-v2
    state Parent {
        A
        B
    }
    A --> B : go
";
    let db = parse(input);
    // No top-level duplicates, no top-level self-loop on Parent
    assert!(!db.states().iter().any(|s| s.id == "A" || s.id == "B"));
    assert!(db.transitions().is_empty(), "{:?}", db.transitions());
    let child = db.composite("Parent").unwrap();
    assert!(child
        .transitions()
        .iter()
        .any(|t| t.from == "A" && t.to == "B" && t.label.as_deref() == Some("go")));
}

#[test]
fn transition_resolves_into_deeply_nested_composite() {
    let input = "stateDiagram-v2
    state Outer {
        state Inner {
            Deep
        }
    }
    Other --> Deep
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "Deep"));
    assert!(db
        .transitions()
        .iter()
        .any(|t| t.from == "Other" && t.to == "Deep"));
}

#[test]
fn transition_resolves_state_inside_concurrent_region() {
    let input = "stateDiagram-v2
    state Active {
        [*] --> NumLockOff
        --
        [*] --> CapsLockOff
    }
    Other --> NumLockOff
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "NumLockOff"));
    assert!(db
        .transitions()
        .iter()
        .any(|t| t.from == "Other" && t.to == "NumLockOff"));
}

#[test]
fn scoped_terminals_are_not_resolved_into_composites() {
    // A composite's scoped [*] terminals share internal ids with top-level
    // terminals; endpoint resolution must never re-target [*] into a
    // composite.
    let input = "stateDiagram-v2
    state Parent {
        [*] --> inner
        inner --> [*]
    }
    [*] --> Parent
    Parent --> [*]
";
    let db = parse(input);
    assert!(db.has_start_terminal());
    assert!(db.has_end_terminal());
    assert!(db
        .transitions()
        .iter()
        .any(|t| t.from == "[*]_start" && t.to == "Parent"));
    assert!(db
        .transitions()
        .iter()
        .any(|t| t.from == "Parent" && t.to == "[*]_end"));
}

#[test]
fn class_applied_outside_lands_on_nested_state() {
    let input = "stateDiagram-v2
    state Parent {
        Child
    }
    classDef red fill:#f00
    class Child red
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "Child"));
    let child_db = db.composite("Parent").unwrap();
    let child = child_db
        .states()
        .iter()
        .find(|s| s.id == "Child")
        .expect("Child inside Parent");
    assert_eq!(child.classes, vec!["red".to_string()]);
}

#[test]
fn inline_style_outside_lands_on_nested_state() {
    let input = "stateDiagram-v2
    state Parent {
        Child
    }
    style Child fill:#0f0
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "Child"));
    let child_db = db.composite("Parent").unwrap();
    let child = child_db.states().iter().find(|s| s.id == "Child").unwrap();
    assert!(child
        .inline_style
        .as_ref()
        .and_then(|s| s.fill.as_ref())
        .is_some());
}

#[test]
fn description_outside_updates_nested_state_label() {
    let input = "stateDiagram-v2
    state Parent {
        Child
    }
    Child : a description
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "Child"));
    let child_db = db.composite("Parent").unwrap();
    let child = child_db.states().iter().find(|s| s.id == "Child").unwrap();
    assert_eq!(child.label, "a description");
}

#[test]
fn bare_reference_to_nested_state_does_not_duplicate() {
    let input = "stateDiagram-v2
    state Parent {
        Child
    }
    Child
";
    let db = parse(input);
    assert!(!db.states().iter().any(|s| s.id == "Child"));
}

#[test]
fn unknown_states_still_created_implicitly() {
    let input = "stateDiagram-v2
    A --> B
";
    let db = parse(input);
    assert!(db.states().iter().any(|s| s.id == "A"));
    assert!(db.states().iter().any(|s| s.id == "B"));
    assert_eq!(db.transition_count(), 1);
}

#[test]
fn first_declared_composite_owns_a_repeated_state() {
    // The transition names Q before P, but the source declares P first
    let db = parse(
        "stateDiagram-v2
    [*] --> Q
    state P {
        X --> Y
    }
    state Q {
        X --> Z
    }
    X --> W
    X : Hello
",
    );

    assert!(db
        .transitions()
        .iter()
        .any(|t| t.from == "X" && t.to == "W"));
    let label = |id: &str| {
        let states = db.composite(id).unwrap().states();
        states.iter().find(|s| s.id == "X").unwrap().label.clone()
    };
    assert_eq!([label("P"), label("Q")], ["Hello", "X"]);
}

#[test]
fn note_outside_the_composite_block_is_shown_on_the_inner_state() {
    let input = "stateDiagram-v2
    state Outer {
        Inner --> Other
    }
    note right of Inner : hello note
";
    let db = parse(input);
    assert!(db.notes().is_empty(), "the note stays at the top level");
    let output = render(input);
    assert!(output.contains("hello note"), "{output}");
}

#[test]
fn note_in_a_nested_composite_and_a_region_is_shown() {
    let input = "stateDiagram-v2
    state A {
        state B {
            C --> D
        }
    }
    state R {
        X --> Y
        --
        Z --> W
    }
    note left of C : deep note
    note right of Z : region note
";
    let output = render(input);
    assert!(output.contains("deep note"), "{output}");
    assert!(output.contains("region note"), "{output}");
}

fn assert_state_nest_parses_and_drops_on_small_stack(depth: usize) {
    let mut input = String::from("stateDiagram-v2\n");
    for k in 0..depth {
        input.push_str(&format!("state S{k} {{\n"));
    }
    input.push_str("A --> B\n");
    input.push_str(&"}\n".repeat(depth));
    // Two statements at the top level that look up states in the whole
    // nest (review b4, B13 item I2)
    input.push_str("A --> B : top\nnote right of A : n\n");
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let db = parse(&input);
            // The innermost composite holds A.
            let mut at = db.root();
            for k in 0..depth {
                at = at.composite(&format!("S{k}")).expect("a nested composite");
            }
            assert!(at.find_state("A").is_some());
            // The top-level transition and note go into the innermost
            // composite, where A and B are.
            assert_eq!(at.transition_count(), 2);
            assert_eq!(at.notes().len(), 1);
            drop(db);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_state_nest_of_64_levels_parses_and_drops_on_a_small_stack() {
    assert_state_nest_parses_and_drops_on_small_stack(64);
}

/// Plan item B13: 1000 nested composite states parse and drop on a
/// thread with a stack of 256 KiB.
#[test]
#[ignore = "stress test: 1000 nested composite states"]
fn a_state_nest_of_1000_levels_parses_and_drops_on_a_small_stack() {
    assert_state_nest_parses_and_drops_on_small_stack(1000);
}
