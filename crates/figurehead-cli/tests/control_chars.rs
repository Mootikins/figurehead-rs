//! Error messages do not send raw control characters from the input to the terminal

use std::io::Write;
use std::process::{Command, Stdio};

const HEADERS: [&str; 23] = [
    "architecture-beta",
    "block-beta",
    "C4Context",
    "classDiagram",
    "erDiagram",
    "flowchart LR",
    "gantt",
    "gitGraph",
    "info",
    "journey",
    "kanban",
    "mindmap",
    "packet-beta",
    "pie",
    "quadrantChart",
    "radar-beta",
    "requirementDiagram",
    "sankey-beta",
    "sequenceDiagram",
    "stateDiagram-v2",
    "timeline",
    "treemap-beta",
    "xychart-beta",
];

fn run(command: &str, input: &str) -> (bool, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .arg(command)
        .args(if command == "convert" {
            &["--color", "never"][..]
        } else {
            &[]
        })
        .env("FIGUREHEAD_LOG_LEVEL", "off")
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
    let output = child.wait_with_output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
}

/// Direction controls and a line separator
const FORMAT: &str = "\u{202e}\u{2066}\u{2028}";

fn unsafe_char(c: char) -> bool {
    c.is_control() && c != '\n' || FORMAT.contains(c)
}

#[test]
fn errors_show_control_characters_as_escapes() {
    let mut errors = 0;
    for header in HEADERS {
        let input = format!("{header}\n\u{1b}[31mbad\u{7}{FORMAT}\r(\n");
        for command in ["convert", "validate"] {
            let (success, stdout, stderr) = run(command, &input);
            for text in [&stdout, &stderr] {
                assert!(
                    !text.chars().any(unsafe_char),
                    "{command} {header}: {text:?}"
                );
            }
            if !success {
                errors += 1;
                if stderr.contains("bad") {
                    assert!(
                        stderr.contains("\\u{1b}[31mbad\\u{7}\\u{202e}\\u{2066}"),
                        "{command} {header}: {stderr:?}"
                    );
                }
            }
        }
    }
    assert!(errors >= 16, "{errors}");
    let (_, _, stderr) = run("convert", "pie\n\u{1b}[31mbad\n");
    assert_eq!(
        stderr,
        "Error: Line 2: invalid pie statement: '\\u{1b}[31mbad'\n"
    );
}

#[test]
fn logs_show_control_characters_as_escapes() {
    let input = format!("flowchart LR\nA\u{1b}[31m{FORMAT} --\nB --> C\n");
    for format in ["compact", "pretty", "json"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
            .args(["convert", "--color", "never", "--log-format", format])
            .env_remove("FIGUREHEAD_LOG_LEVEL")
            .env_remove("RUST_LOG")
            .env_remove("NO_COLOR")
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
        let stderr = String::from_utf8(child.wait_with_output().unwrap().stderr).unwrap();
        assert!(stderr.contains("WARN"), "{format}: {stderr}");
        // JSON escapes control characters, and it keeps the other characters.
        let bad = |c| unsafe_char(c) && (format != "json" || c.is_control());
        assert!(!stderr.chars().any(bad), "{format}: {stderr:?}");
    }
}
