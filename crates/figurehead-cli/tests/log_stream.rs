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
