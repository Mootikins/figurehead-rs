//! Logs must not mix with the diagram on stdout.

use std::process::Command;

#[test]
fn logs_go_to_stderr_in_each_format() {
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/04_state.mmd");
    for format in ["compact", "pretty", "json"] {
        let output = Command::new(env!("CARGO_BIN_EXE_figurehead"))
            .args(["convert", "-i", sample])
            .args(["--log-level", "info", "--log-format", format])
            .env_remove("FIGUREHEAD_LOG_LEVEL")
            .env_remove("FIGUREHEAD_LOG_FORMAT")
            .env_remove("RUST_LOG")
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();

        assert!(output.status.success(), "{format}: {stderr}");
        assert!(stdout.contains("Idle"), "{format}: {stdout}");
        assert!(!stdout.contains("INFO"), "{format}: {stdout}");
        assert!(stderr.contains("INFO"), "{format}: {stderr}");
    }
}

/// A pipe gets no color codes, and the pretty format gets none in a terminal
/// too. Before, the pretty format showed its own codes as `\u{1b}` text.
#[test]
fn logs_in_a_pipe_have_no_color_codes() {
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/04_state.mmd");
    for format in ["compact", "pretty", "json"] {
        let output = Command::new(env!("CARGO_BIN_EXE_figurehead"))
            .args(["convert", "--color", "never", "-i", sample])
            .args(["--log-level", "debug", "--log-format", format])
            .env_remove("FIGUREHEAD_LOG_LEVEL")
            .env_remove("FIGUREHEAD_LOG_FORMAT")
            .env_remove("RUST_LOG")
            .env_remove("NO_COLOR")
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("DEBUG"), "{format}: {stderr}");
        assert!(!stderr.contains('\u{1b}'), "{format}: {stderr:?}");
        assert!(!stderr.contains("\\u{1b}"), "{format}: {stderr}");
    }
}

/// A JSON log escapes each skipped statement one time, in one event. Before,
/// a second event held the list of statements as Debug text, escaped two times.
#[test]
fn json_logs_show_each_skipped_statement_one_time() {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .args(["convert", "--color", "never", "--log-format", "json"])
        .args(["--log-level", "warn"])
        .env_remove("FIGUREHEAD_LOG_LEVEL")
        .env_remove("FIGUREHEAD_LOG_FORMAT")
        .env_remove("RUST_LOG")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"graph TD\nA-->B\n@@@ \"q\" \\ x\n")
        .unwrap();
    let stderr = String::from_utf8(child.wait_with_output().unwrap().stderr).unwrap();
    assert_eq!(stderr.matches(r#"@@@ \"q\" \\ x"#).count(), 1, "{stderr}");
    assert!(!stderr.contains(r#"\\\""#), "{stderr}");
    assert!(stderr.contains(r#""skipped":true"#), "{stderr}");
}
