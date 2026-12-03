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
