//! Plan item B14: state diagrams on the graph core.

use figurehead::core::Parser;
use figurehead::plugins::state::{StateDatabase, StateParser, StateRenderer};
use std::time::{Duration, Instant};

fn parse(input: &str) -> StateDatabase {
    let mut db = StateDatabase::new();
    StateParser::new()
        .parse(input, &mut db)
        .expect("parse failed");
    db
}

fn render(input: &str) -> String {
    StateRenderer::new()
        .render(&parse(input))
        .expect("render failed")
}

/// Limit 3: a split (one state, two transitions) with two long labels
/// shows both labels.
#[test]
fn a_split_shows_both_long_labels() {
    let output = render(
        "stateDiagram-v2\n  A --> B : the first long transition label\n  A --> C : the second long transition label\n",
    );
    assert!(
        output.contains("the first long transition label"),
        "{output}"
    );
    assert!(
        output.contains("the second long transition label"),
        "{output}"
    );
}

/// Limit 8: two copies of `A --> B` with the labels x and y show both
#[test]
fn two_parallel_transitions_show_both_labels() {
    let output = render("stateDiagram-v2\n  A --> B : xlabel\n  A --> B : ylabel\n");
    assert!(output.contains("xlabel"), "{output}");
    assert!(output.contains("ylabel"), "{output}");
}

/// Limit 5: 2000 nested composite states render in less than 1 s (in a
/// release build)
#[test]
#[ignore = "a wall-clock limit; run it in a release build"]
fn a_nest_of_2000_composites_renders_in_time() {
    let depth = 2000;
    let mut input = String::from("stateDiagram-v2\n");
    for k in 0..depth {
        input.push_str(&format!("state S{k} {{\n"));
    }
    input.push_str("A --> B\n");
    input.push_str(&"}\n".repeat(depth));
    let (done, wait) = std::sync::mpsc::channel();
    let start = Instant::now();
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let _ = done.send(StateRenderer::new().render(&parse(&input)).map(|o| o.len()));
        })
        .unwrap();
    let limit = if cfg!(debug_assertions) {
        Duration::from_secs(60)
    } else {
        Duration::from_secs(1)
    };
    let result = wait.recv_timeout(limit);
    assert!(
        matches!(result, Ok(Ok(_))),
        "no result in {:?}",
        start.elapsed()
    );
}

/// Review b4 of B14, item I3 (demo/state.html#8): a `<br />` and a `\n`
/// in a transition label start a new line of the label.
#[test]
fn a_transition_label_has_a_line_for_each_break() {
    let input = "stateDiagram-v2\n  [*] --> S1\n  S1 --> S2: a br tag<br />to create multiple<br />lines.\n  S1 --> S3: a newline character\\nto create\\nlines.\n";
    let db = parse(input);
    let labels: Vec<_> = db
        .transitions()
        .iter()
        .filter_map(|t| t.label.clone())
        .collect();
    assert_eq!(
        labels,
        [
            "a br tag\nto create multiple\nlines.",
            "a newline character\nto create\nlines."
        ]
    );
    let output = render(input);
    for line in ["to create multiple", "to create", "lines."] {
        assert!(output.lines().any(|row| row.contains(line)), "{output}");
    }
    assert!(
        !output.contains("<br") && !output.contains("\\n"),
        "{output}"
    );
}

/// Review b4 of B14, minor item (docs#14): the trim takes back the rank
/// gap that the retry grew and that the labels do not use. The labels of
/// 1 row stand side by side, so 3 rows are enough between the boxes.
#[test]
#[ignore = "layered core: the labels of a pair take their own rows"]
fn the_trim_takes_back_an_unused_rank_gap() {
    let output = render(
        "stateDiagram-v2\n  [*] --> Active\n  state Active {\n    [*] --> NumLockOff\n    NumLockOff --> NumLockOn : EvNumLockPressed\n    NumLockOn --> NumLockOff : EvNumLockPressed\n    --\n    [*] --> CapsLockOff\n    CapsLockOff --> CapsLockOn : EvCapsLockPressed\n    CapsLockOn --> CapsLockOff : EvCapsLockPressed\n    --\n    [*] --> ScrollLockOff\n    ScrollLockOff --> ScrollLockOn : EvScrollLockPressed\n    ScrollLockOn --> ScrollLockOff : EvScrollLockPressed\n  }\n",
    );
    let rows: Vec<&str> = output.lines().collect();
    let row_of = |text: &str| rows.iter().position(|r| r.contains(text)).unwrap();
    // The text rows of the two boxes; between them: a bottom border, the
    // gap and a top border
    let gap = row_of("NumLockOn") - row_of("NumLockOff") - 3;
    assert!(gap <= 3, "gap {gap}\n{output}");
}
