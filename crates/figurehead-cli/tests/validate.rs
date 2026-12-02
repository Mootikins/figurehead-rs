//! `figurehead validate` fails when a parser skips a statement.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(command: &str, input: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .args([command, "-i", "-"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

const BAD: &str = "graph TD\nA-->B\n@@@ nonsense (((\n";

#[test]
fn validate_fails_for_a_skipped_statement() {
    // The log level must not change the result.
    for level in ["warn", "error"] {
        let output = run("validate", BAD, &["--log-level", level]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!output.status.success(), "{level}: {stdout}");
        assert!(stdout.contains("@@@ nonsense"), "{level}: {stdout}");
    }
}

#[test]
fn validate_accepts_a_valid_diagram() {
    let output = run("validate", "graph TD\nA-->B\n", &[]);
    assert!(output.status.success());
}

#[test]
fn convert_still_skips_a_bad_statement() {
    let output = run("convert", BAD, &["--color", "never"]);
    assert!(output.status.success());
}

#[test]
fn validate_accepts_a_warning_about_input_that_mermaid_accepts() {
    // gitgraph.md example 14 in the Mermaid docs has the commit ID "Boston" two times.
    let boston = "gitGraph\n  commit id:\"Boston\"\n  branch b\n  commit id:\"X\"\n  checkout main\n  merge b\n  commit id:\"Boston\"\n";
    let duplicate_pie_label = "pie\n  \"A\" : 1\n  \"A\" : 2\n  \"B\" : 3\n";
    let gitgraph_td = "gitGraph TD:\n  commit\n  commit\n";
    for input in [boston, duplicate_pie_label, gitgraph_td] {
        let output = run("validate", input, &[]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{input}\n{stdout}");
    }
}
