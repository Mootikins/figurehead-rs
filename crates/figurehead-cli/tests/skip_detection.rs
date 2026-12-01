//! `figurehead convert --skip-detection`

use std::process::Command;

fn convert(input: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .args(["convert", "--color", "never", "-i"])
        .arg(input)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn skip_detection_shows_the_frontmatter_title() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input.mmd");
    let body = "graph LR\nA[First node] --> B[Second node]\n";
    for (text, title) in [
        (format!("---\ntitle: My title\n---\n{body}"), "My title"),
        (body.to_string(), ""),
    ] {
        std::fs::write(&input, text).unwrap();
        let output = convert(&input, &["--skip-detection"]);
        assert_eq!(output.contains("My title"), !title.is_empty(), "{output}");
        assert_eq!(output, convert(&input, &[]));
    }
}
