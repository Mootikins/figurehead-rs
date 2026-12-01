//! The output must not change between runs. Each process has its own
//! `HashMap` seed, so these tests start a new process for each run.

use std::io::Write;
use std::process::{Command, Stdio};

fn convert(input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .args(["convert", "--color", "always"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

fn assert_stable(input: &str) {
    let first = convert(input);
    assert!(!first.is_empty());
    for _ in 0..24 {
        assert_eq!(convert(input), first, "the output changed for:\n{input}");
    }
}

#[test]
fn flowchart_edge_groups() {
    assert_stable("flowchart TB\n A & B --> C & D\n");
}

#[test]
fn state_split_groups() {
    assert_stable(
        "stateDiagram-v2\n [*] --> A\n [*] --> B\n [*] --> E\n \
         A --> C : one\n A --> D : two\n B --> C : three\n B --> D : four\n \
         E --> C : five\n E --> D : six\n",
    );
}

#[test]
fn state_merge_groups() {
    assert_stable(
        "stateDiagram-v2\n [*] --> A\n [*] --> B\n [*] --> C\n [*] --> D\n \
         A --> X\n C --> X\n B --> Y\n D --> Y\n",
    );
}

#[test]
fn transition_from_a_state_in_two_composites() {
    assert_stable(
        "stateDiagram-v2\n state P {\n X --> Y\n }\n state Q {\n X --> Z\n }\n X --> W\n",
    );
}

#[test]
fn label_of_a_state_in_two_composites() {
    assert_stable(
        "stateDiagram-v2\n state P {\n X --> Y\n }\n state Q {\n X --> Z\n }\n X : Hello\n",
    );
}

#[test]
fn class_that_two_composites_define() {
    assert_stable(
        "stateDiagram-v2\n state P {\n X --> Y\n classDef c fill:#f00\n }\n \
         state Q {\n V --> Z\n classDef c fill:#0f0\n }\n class X c\n",
    );
}

#[test]
fn colors_of_equal_labels_in_two_composites() {
    assert_stable(
        "stateDiagram-v2\n state P {\n state \"Same\" as X\n }\n \
         state Q {\n state \"Same\" as Y\n }\n style X fill:#f00\n style Y fill:#0f0\n",
    );
}

#[test]
fn colors_of_overlapping_labels_with_equal_length() {
    assert_stable(
        "flowchart LR\n C[abc] --> A[ab] --> B[bc]\n style A fill:#f00\n style B fill:#0f0\n",
    );
}
