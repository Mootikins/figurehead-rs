//! End-to-end regression tests: state diagram classDef/class/style
//! definitions stored in the StateDatabase must reach the CLI colorizer
//! (they were previously dead plumbing).

use std::io::Write;
use std::process::{Command, Stdio};

/// Run `figurehead convert -i - --color <color>` with the given stdin input
fn run_convert(input: &str, color: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .args(["convert", "-i", "-", "--color", color])
        .env("FIGUREHEAD_LOG_LEVEL", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn figurehead");
    child
        .stdin
        .as_mut()
        .expect("stdin piped")
        .write_all(input.as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait for figurehead");
    assert!(
        output.status.success(),
        "figurehead failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf8 output")
}

const STYLED_STATE_DIAGRAM: &str = "stateDiagram-v2
    [*] --> Still
    Still --> Moving
    classDef movement fill:#f00
    class Moving movement
";

#[test]
fn state_classdef_styles_colorize_output() {
    let output = run_convert(STYLED_STATE_DIAGRAM, "always");
    // The styled state's label is wrapped in an RGB foreground escape
    assert!(
        output.contains("\u{1b}[38;2;255;0;0mMoving"),
        "expected red ANSI escape around 'Moving', got:\n{output:?}"
    );
    // Unstyled states stay uncolored
    assert!(
        !output.contains("\u{1b}[38;2;255;0;0mStill"),
        "'Still' must not be colorized:\n{output:?}"
    );
}

#[test]
fn state_inline_style_statement_colorizes_output() {
    let input = "stateDiagram-v2
    [*] --> Still
    Still --> Moving
    style Still fill:#00ff00
";
    let output = run_convert(input, "always");
    assert!(
        output.contains("\u{1b}[38;2;0;255;0mStill"),
        "expected green ANSI escape around 'Still', got:\n{output:?}"
    );
}

#[test]
fn state_transition_class_suffix_colorizes_output() {
    let input = "stateDiagram-v2
    [*] --> Still
    Still --> Crash:::bad
    classDef bad fill:#ff0000
";
    let output = run_convert(input, "always");
    assert!(
        output.contains("\u{1b}[38;2;255;0;0mCrash"),
        "expected red ANSI escape around 'Crash', got:\n{output:?}"
    );
}

#[test]
fn state_class_on_nested_state_colorizes_output() {
    let input = "stateDiagram-v2
    state Parent {
        Child
    }
    [*] --> Parent
    classDef red fill:#f00
    class Child red
";
    let output = run_convert(input, "always");
    assert!(
        output.contains("\u{1b}[38;2;255;0;0mChild"),
        "expected red ANSI escape around nested 'Child', got:\n{output:?}"
    );
}

#[test]
fn unstyled_state_diagram_output_has_no_ansi_codes() {
    let input = "stateDiagram-v2
    [*] --> Still
    Still --> Moving
";
    let output = run_convert(input, "always");
    assert!(
        !output.contains('\u{1b}'),
        "unstyled diagram must not be colorized:\n{output:?}"
    );
}

#[test]
fn color_never_disables_state_colorization() {
    let output = run_convert(STYLED_STATE_DIAGRAM, "never");
    assert!(
        !output.contains('\u{1b}'),
        "--color never must strip colors:\n{output:?}"
    );
}
