//! `figurehead validate` fails when a parser skips a statement.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(command: &str, input: &str, args: &[&str]) -> Output {
    run_with_env(command, input, args, &[])
}

fn run_with_env(command: &str, input: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .env_remove("RUST_LOG")
        .env_remove("FIGUREHEAD_LOG_LEVEL")
        .envs(env.iter().copied())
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

#[test]
fn validate_fails_for_dropped_input_in_more_types() {
    // Mermaid rejects an edge to an undeclared service.
    let architecture = "architecture-beta\n  service a(server)[A]\n  a:R --> L:zz\n";
    let output = run("validate", architecture, &[]);
    assert!(!output.status.success());
}

#[test]
fn validate_accepts_input_that_only_a_renderer_drops() {
    // Mermaid ignores metadata on a column.
    let kanban = "kanban\n  todo[Todo]@{ ticket: 1 }\n    a[Card]\n";
    // A note on a state in a composite state is valid Mermaid.
    let state = "stateDiagram-v2\n  state Outer {\n    Inner --> Other\n  }\n  note right of Inner : text\n";
    for input in [kanban, state] {
        let output = run("validate", input, &[]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{input}\n{stdout}");
    }
}

#[test]
fn validate_result_does_not_depend_on_the_log_settings() {
    type Setting<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)]);
    let settings: [Setting; 7] = [
        (&[], &[("RUST_LOG", "off")]),
        (&[], &[("RUST_LOG", "trace")]),
        (&[], &[("FIGUREHEAD_LOG_LEVEL", "off")]),
        (&["--log-level", "error"], &[]),
        (&["--log-level", "warn"], &[]),
        (&["--log-level", "trace"], &[]),
        (&["--log-level", "trace"], &[("RUST_LOG", "off")]),
    ];
    for (args, env) in settings {
        let bad = run_with_env("validate", BAD, args, env);
        let good = run_with_env("validate", "graph TD\nA-->B\n", args, env);
        assert!(!bad.status.success(), "{args:?} {env:?}");
        assert!(good.status.success(), "{args:?} {env:?}");
    }
}

/// The log lines without the time stamp and the colors.
fn log_lines(output: &Output) -> Vec<String> {
    let text = String::from_utf8_lossy(&output.stderr);
    let mut plain = String::new();
    let mut in_escape = false;
    for c in text.chars() {
        match c {
            '\u{1b}' => in_escape = true,
            'm' if in_escape => in_escape = false,
            _ if in_escape => {}
            _ => plain.push(c),
        }
    }
    plain
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_digit()))
        .map(|l| l.split_once(' ').map_or("", |(_, rest)| rest).to_string())
        .collect()
}

#[test]
fn validate_keeps_the_log_lines_of_the_user() {
    let env = [("RUST_LOG", "debug")];
    let validate = log_lines(&run_with_env("validate", BAD, &[], &env));
    let convert = log_lines(&run_with_env("convert", BAD, &["--color", "never"], &env));
    assert!(convert.len() > 10, "{convert:#?}");
    // validate also logs its detection step before the pipeline.
    assert!(
        validate
            .windows(convert.len())
            .any(|w| w == convert.as_slice()),
        "validate:\n{validate:#?}\nconvert:\n{convert:#?}"
    );
}

#[test]
fn validate_prints_the_error_one_time() {
    // At the level warn, the log also shows the statement.
    let output = run("validate", BAD, &["--log-level", "error"]);
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text.matches("@@@ nonsense").count(), 1, "{text}");
}

#[test]
fn validate_prints_each_failure_one_time_on_stdout() {
    let cases = [
        (
            "pie\n \"a\": 1\n bogus\n",
            "✗ Invalid pie diagram: Line 3: invalid pie statement: 'bogus'\n",
        ),
        ("hello\n", "✗ Could not detect diagram type\n"),
    ];
    for (input, stdout) in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        assert_eq!(output.status.code(), Some(1), "{input}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), stdout);
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{input}");
    }
}

#[test]
fn validate_names_the_line_the_statement_and_a_short_reason() {
    let cases = [
        (
            "graph TD\nA-->B\n@@@ x\n",
            "Line 3: '@@@ x': not a valid flowchart statement",
        ),
        (
            "classDiagram\nclass A\n@@@ x\n",
            "Line 3: '@@@ x': not a valid class diagram statement",
        ),
        (
            "erDiagram\nA ||--o{ B : has\n@@@ x\n",
            "Line 3: '@@@ x': not a valid er statement",
        ),
        (
            "---\ntitle: T\n---\nstateDiagram-v2\nA --> B\n@@@ x\n",
            "Line 6: '@@@ x': not a valid state statement",
        ),
        (
            "C4Context\nPerson(a, \"A\")\n@@@ x {\n",
            "Line 3: '@@@ x {': not a valid c4 statement",
        ),
        (
            "architecture-beta\n  service a(server)[A]\n  @@@ x\n",
            "Line 3: '@@@ x': not a valid architecture statement",
        ),
    ];
    for (input, line) in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{input}");
        assert!(stdout.contains("skipped input"), "{input}\n{stdout}");
        assert!(
            stdout.contains(&format!("\n  {line}\n")),
            "{input}\n{stdout}"
        );
        assert_eq!(stdout.matches("@@@ x").count(), 1, "{input}\n{stdout}");
        assert!(!stdout.contains("EmptyErr"), "{input}\n{stdout}");
    }
}

#[test]
fn validate_shows_the_skipped_input_together_with_an_error() {
    // The parser skips the attribute, then it fails at the checkout.
    let input = "gitGraph\n  commit foo: \"x\"\n  checkout nope\n";
    let output = run("validate", input, &["--log-level", "error"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout.contains("checkout branch"), "{stdout}");
    assert!(stdout.contains("commit foo"), "{stdout}");
}

#[test]
fn validate_gives_the_line_of_each_skip_where_the_parser_knows_it() {
    let cases = [
        (
            "erDiagram\n A ||--o{ B : x\n\n @@@ junk\n",
            "Line 4: '@@@ junk'",
        ),
        (
            "architecture-beta\n\n  service a(server)[A]\n  @@@ x\n",
            "Line 4: '@@@ x'",
        ),
        ("graph TD\nA-->B\n\n@@@ x\n", "Line 4: '@@@ x'"),
        ("graph TD\nA-->B; @@@ x\n", "Line 2: '@@@ x'"),
        (
            "graph TD\nsubgraph S\nA-->B\nend\n@@@ x\n",
            "Line 5: '@@@ x'",
        ),
        ("%% c\ngitGraph XX:\n commit\n", "Line 2: 'gitGraph XX:'"),
        (
            "classDiagram\nclass A\ndirection XX\n",
            "Line 3: 'direction XX'",
        ),
        ("block-beta\n  a\n  b<[\"x\"]>(foo)\n", "Line 3: 'foo'"),
    ];
    for (input, line) in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{input}");
        assert!(stdout.contains(&format!("\n  {line}")), "{input}\n{stdout}");
    }
}

#[test]
fn validate_fails_for_a_dropped_line_in_each_line_based_type() {
    let cases = [
        (
            "sequenceDiagram\n  Alice->>Bob: hi\n  @@@ x\n",
            "Line 3: '@@@ x'",
        ),
        ("gitGraph\n  commit\n  @@@ x\n", "Line 3: '@@@ x'"),
        // This skip was there before A2.
        ("timeline\n  : a\n  2020 : b\n", "Line 2: ': a'"),
        ("journey\n  section S\n  : 5: Me\n", "Line 3: ': 5: Me'"),
        ("kanban\n  Todo\n    []\n", "Line 3: '[]'"),
        ("info\n  @@@ x\n", "Line 2: '@@@ x'"),
    ];
    for (input, line) in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{input}\n{stdout}");
        assert!(stdout.contains(&format!("\n  {line}")), "{input}\n{stdout}");
    }
}

#[test]
fn validate_accepts_lines_that_mermaid_accepts_in_line_based_types() {
    let cases = [
        "sequenceDiagram Alice->>Bob: hi\n",
        "gitGraph\n  title History\n  accTitle: T\n  commit\n",
        "timeline\n  accTitle: T\n  2020 : a\n       : b\n",
        "journey\n  title T\n  section S\n  Task: 5: Me\n",
        "kanban\n  Todo\n    Card\n    ::icon(x)\n",
        "info\n  showInfo\n  title T\n",
    ];
    for input in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{input}\n{stdout}");
    }
}

#[test]
fn validate_fails_for_lines_that_mermaid_rejects_in_line_based_types() {
    let cases = [
        ("gitGraph\n  commit\n  gitGraph\n", "Line 3: 'gitGraph'"),
        ("gitGraph\n  commit\n  gitgraphx\n", "Line 3: 'gitgraphx'"),
        (
            "sequenceDiagram\n  accTitle foo\n  A->>B: hi\n",
            "Line 2: 'accTitle foo'",
        ),
        (
            "sequenceDiagram\n  autonumber zz\n  A->>B: hi\n",
            "Line 2: 'autonumber zz'",
        ),
        ("info\n  title T\n  showInfo\n", "Line 3: 'showInfo'"),
    ];
    for (input, line) in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "{input}\n{stdout}");
        assert!(stdout.contains(&format!("\n  {line}")), "{input}\n{stdout}");
    }
}

#[test]
fn validate_accepts_more_lines_that_mermaid_accepts() {
    let cases = [
        "sequenceDiagram\n  accTitle: T\n  accDescr: D\n  autonumber 10 5\n  A->>B: hi\n",
        "sequenceDiagram\n  autonumber off\n  A->>B: hi\n",
        "journey\n  section S\n  accTitle foo: 3: Me\n",
        "info\n  showInfo\n  title T\n",
    ];
    for input in cases {
        let output = run("validate", input, &["--log-level", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{input}\n{stdout}");
    }
}

/// A C4 diagram (the current core) with a failure: one label has no
/// room. The layout skips no input.
const CROWDED: &str = "C4Context\n\
      Enterprise_Boundary(b0, \"BankBoundary0\") {\n\
        Person(customerA, \"Banking Customer A\", \"A customer of the bank, with personal bank accounts.\")\n\
        Person(customerB, \"Banking Customer B\")\n\
        Person_Ext(customerC, \"Banking Customer C\", \"desc\")\n\
        Person(customerD, \"Banking Customer D\", \"A customer of the bank, <br/> with personal bank accounts.\")\n\
        System(SystemAA, \"Internet Banking System\", \"Allows customers to view information about their bank accounts, and make payments.\")\n\
        Enterprise_Boundary(b1, \"BankBoundary\") {\n\
          SystemDb_Ext(SystemE, \"Mainframe Banking System\", \"Stores all of the core banking information about customers, accounts, transactions, etc.\")\n\
          System_Boundary(b2, \"BankBoundary2\") {\n\
          }\n\
          System_Ext(SystemC, \"E-mail system\", \"The internal Microsoft Exchange e-mail system.\")\n\
          Boundary(b3, \"BankBoundary3\", \"boundary\") {\n\
      BiRel(customerA, SystemAA, \"Uses\")\n\
      Rel(SystemAA, SystemC, \"Sends e-mails\", \"SMTP\")\n\
      Rel(SystemC, customerA, \"Sends e-mails to\")\n";

#[test]
fn validate_passes_with_layout_failures() {
    let output = run("validate", CROWDED, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    let output = run("convert", CROWDED, &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // One event for the diagram, and no event of a skip
    assert_eq!(stderr.matches("WARN").count(), 1, "{stderr}");
    assert!(!stderr.contains("skipped=true"), "{stderr}");
}
