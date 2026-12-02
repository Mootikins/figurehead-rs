//! Integration tests for the central preprocessing stage (mermaid
//! `preprocessDiagram` parity): YAML frontmatter, `%%{init}%%` directives,
//! `%%` comment stripping, CRLF normalization, and title rendering.
//!
//! Examples are taken from the mermaid docs
//! (packages/mermaid/src/docs/syntax/ and docs/config/directives.md).

use figurehead::core::{prepend_title, preprocess};
use figurehead::plugins::Orchestrator;

fn orchestrator() -> Orchestrator {
    let mut orchestrator = Orchestrator::with_all_plugins();
    orchestrator.register_default_detectors();
    orchestrator
}

// --- YAML frontmatter ---

#[test]
fn frontmatter_title_rendered_above_flowchart() {
    // From docs/syntax/flowchart.md ("A node with text")
    let input =
        "---\ntitle: Node with text\n---\nflowchart LR\n    id1[This is the text in the box]\n";
    let output = orchestrator().process(input).unwrap();

    let mut lines = output.lines();
    let title_line = lines.next().unwrap();
    assert_eq!(title_line.trim(), "Node with text");
    // Blank separator between title and diagram
    assert_eq!(lines.next().unwrap(), "");
    assert!(output.contains("This is the text in the box"));
}

#[test]
fn frontmatter_title_is_centered() {
    let input = "---\ntitle: Hi\n---\nflowchart LR\n    id1[This is the text in the box]\n";
    let output = orchestrator().process(input).unwrap();

    let title_line = output.lines().next().unwrap();
    assert_eq!(title_line.trim(), "Hi");
    // Centered: the title must be indented, not flush left
    assert!(title_line.starts_with(' '));
}

#[test]
fn frontmatter_with_config_block_on_class_diagram() {
    // Class diagram previously hard-failed on any frontmatter
    let input =
        "---\ntitle: Animal example\nconfig:\n  theme: dark\n---\nclassDiagram\n    class Animal\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains("Animal"));
    assert_eq!(output.lines().next().unwrap().trim(), "Animal example");
}

#[test]
fn frontmatter_title_on_gitgraph() {
    // From docs/syntax/gitgraph.md
    let input = "---\ntitle: Example Git diagram\n---\ngitGraph\n   commit\n   commit\n   commit\n";
    let output = orchestrator().process(input).unwrap();
    assert_eq!(output.lines().next().unwrap().trim(), "Example Git diagram");
}

#[test]
fn frontmatter_title_on_sequence() {
    let input = "---\ntitle: Greeting\n---\nsequenceDiagram\n    Alice->>John: Hello John, how are you?\n    John-->>Alice: Great!\n";
    let output = orchestrator().process(input).unwrap();
    assert_eq!(output.lines().next().unwrap().trim(), "Greeting");
    assert!(output.contains("Alice"));
    assert!(output.contains("John"));
}

#[test]
fn frontmatter_title_on_state_diagram() {
    let input =
        "---\ntitle: Simple sample\n---\nstateDiagram-v2\n    [*] --> Still\n    Still --> [*]\n";
    let output = orchestrator().process(input).unwrap();
    assert_eq!(output.lines().next().unwrap().trim(), "Simple sample");
    assert!(output.contains("Still"));
}

#[test]
fn frontmatter_without_title_adds_no_header() {
    let input = "---\nconfig:\n  theme: dark\n---\ngraph TD\nA-->B\n";
    let with_frontmatter = orchestrator().process(input).unwrap();
    let plain = orchestrator().process("graph TD\nA-->B\n").unwrap();
    assert_eq!(with_frontmatter, plain);
}

#[test]
fn frontmatter_does_not_confuse_detection() {
    // '---' lines previously matched flowchart connector patterns
    let input = "---\ntitle: Greeting\n---\nsequenceDiagram\n    Alice->>John: Hello\n";
    let detected = orchestrator().detect_diagram_type(input).unwrap();
    assert_eq!(detected, "sequence");
}

// --- %%{init}%% directives ---

#[test]
fn init_directive_stripped_before_flowchart() {
    // From docs/config/directives.md
    let input = "%%{init: { \"theme\": \"forest\" } }%%\ngraph TD\nA(Forest) --> B[/Another/]\nA --> C[End]\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains("Forest"));
    assert!(output.contains("End"));
}

#[test]
fn init_directive_does_not_degrade_sequence_detection() {
    let input =
        "%%{init: { 'logLevel': 'debug', 'theme': 'forest' } }%%\nsequenceDiagram\nAlice->>Bob: Hi\n";
    let detected = orchestrator().detect_diagram_type(input).unwrap();
    assert_eq!(detected, "sequence");
}

#[test]
fn init_directive_on_class_diagram_no_longer_fails() {
    let input = "%%{init: {\"theme\": \"dark\"}}%%\nclassDiagram\n    class Animal\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains("Animal"));
}

#[test]
fn init_directive_output_matches_plain_input() {
    let with_directive = orchestrator()
        .process("%%{init: { \"theme\": \"forest\" } }%%\ngraph TD\nA-->B\n")
        .unwrap();
    let plain = orchestrator().process("graph TD\nA-->B\n").unwrap();
    assert_eq!(with_directive, plain);
}

#[test]
fn multiline_init_directive_is_stripped() {
    let input = "%%{\n  init: {\n    \"theme\": \"forest\"\n  }\n}%%\ngraph TD\nA-->B\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains('A'));
    assert!(output.contains('B'));
}

// --- %% comment stripping ---

#[test]
fn sequence_comment_not_parsed_as_message() {
    // Roadmap gap: '%% Alice->>Bob: old msg' created a bogus participant
    let input = "sequenceDiagram\n  %% Alice->>Bob: old msg\n  Alice->>Bob: Hi\n";
    let output = orchestrator().process(input).unwrap();
    assert!(!output.contains("old msg"));
    assert!(output.contains("Hi"));
}

#[test]
fn class_diagram_comment_no_longer_fails() {
    // From docs/syntax/classDiagram.md comment section
    let input = "classDiagram\n%% This whole line is a comment\nclass Shark\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains("Shark"));
}

#[test]
fn sequence_docs_comment_example() {
    // From docs/syntax/sequenceDiagram.md
    let input = "sequenceDiagram\n    Alice->>John: Hello John, how are you?\n    %% this is a comment\n    John-->>Alice: Great!\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains("Great!"));
    assert!(!output.contains("this is a comment"));
}

// --- line endings / whitespace tolerance ---

#[test]
fn crlf_input_is_processed() {
    let input = "flowchart TD\r\n  A --> B\r\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains('A'));
    assert!(output.contains('B'));
}

#[test]
fn crlf_frontmatter_and_comments() {
    let input = "---\r\ntitle: CRLF\r\n---\r\ngraph TD\r\n%% comment\r\nA-->B\r\n";
    let output = orchestrator().process(input).unwrap();
    assert_eq!(output.lines().next().unwrap().trim(), "CRLF");
}

#[test]
fn leading_blank_lines_and_indentation_tolerated() {
    let input = "\n\n  graph TD\n  A --> B\n";
    let output = orchestrator().process(input).unwrap();
    assert!(output.contains('A'));
}

// --- combined ---

#[test]
fn frontmatter_directive_and_comment_combined() {
    // Roadmap example for the central preprocessing stage
    let input = "---\ntitle: My Chart\n---\n%%{init: {\"theme\":\"dark\"}}%%\nflowchart TD\n  %% comment\n  A --> B\n";
    let output = orchestrator().process(input).unwrap();
    assert_eq!(output.lines().next().unwrap().trim(), "My Chart");
    assert!(output.contains('A'));
    assert!(output.contains('B'));
}

// --- passthrough guarantee ---

#[test]
fn plain_input_output_is_unchanged() {
    // Inputs without frontmatter/directives/comments must render identically
    let inputs = [
        "graph TD; A-->B;",
        "flowchart TD\n  A[Start] --> B{Decision}\n  B -->|Yes| C[Process]\n  B -->|No| D[End]\n",
        "sequenceDiagram\n  Alice->>Bob: Hi\n",
        "classDiagram\n    class Animal\n",
        "gitGraph\n   commit\n   commit\n",
    ];
    for input in inputs {
        let orch = orchestrator();
        let processed = orch.process(input).unwrap();
        let direct = match orch.detect_diagram_type(input).unwrap().as_str() {
            "flowchart" => orch.process_flowchart(input).unwrap(),
            "sequence" => orch.process_sequence(input).unwrap(),
            "class" => orch.process_class(input).unwrap(),
            "gitgraph" => orch.process_gitgraph(input).unwrap(),
            other => panic!("unexpected type {other}"),
        };
        assert_eq!(processed, direct, "output changed for input: {input:?}");
    }
}

// --- public preprocessing API ---

#[test]
fn preprocess_api_exposes_metadata() {
    let input = "---\ntitle: Meta\ndisplayMode: compact\nconfig:\n  theme: forest\n---\n%%{init: {\"theme\":\"dark\"}}%%\ngraph TD\nA-->B\n";
    let result = preprocess(input);
    assert_eq!(result.title.as_deref(), Some("Meta"));
    assert_eq!(result.display_mode.as_deref(), Some("compact"));
    assert_eq!(result.raw_config.as_deref(), Some("  theme: forest"));
    assert_eq!(result.raw_directives, vec!["init: {\"theme\":\"dark\"}"]);
    assert_eq!(result.text, "\n\n\n\n\n\n\ngraph TD\nA-->B\n");
}

#[test]
fn prepend_title_api_centers_title() {
    let titled = prepend_title("----------\n", Some("Hey"));
    assert_eq!(titled, "   Hey\n\n----------\n");
}

// --- indented frontmatter ---

#[test]
fn indented_frontmatter_gives_the_title_and_the_diagram() {
    for body in [
        "flowchart LR\n    A --> B\n",
        "erDiagram\n    A ||--o{ B : has\n",
        "gantt\n    Task :2024-01-01, 3d\n",
        "pie\n    \"A\" : 1\n",
        "stateDiagram-v2\n    A --> B\n",
        "gitGraph\n    commit\n",
    ] {
        let diagram = orchestrator().process(body).unwrap();
        let input = format!("\n    ---\n    title: My title\n    ---\n{body}");
        let output = orchestrator().process(&input).unwrap();
        let (title, rest) = output.split_once("\n\n").unwrap();
        assert_eq!(title.trim(), "My title", "{body:?}");
        assert_eq!(rest, diagram, "{body:?}");
    }
}

#[test]
fn dashes_in_a_diagram_are_not_frontmatter() {
    let output = orchestrator()
        .process("flowchart LR\n    A --- B\n    ---\n    title: No\n    ---\n    C --- D\n")
        .unwrap();
    for node in ["A", "B", "C", "D"] {
        assert!(output.contains(&format!("│ {node} │")), "{output}");
    }
}

// --- line numbers in errors ---

/// Each input has an error on its last line, after text that `preprocess` removes.
#[test]
fn errors_give_the_line_number_of_the_original_input() {
    for input in [
        "pie\n\"a\": 1\n%% c1\n%% c2\nbogus\n",
        "---\ntitle: T\n---\n%% c\npie\nbogus\n",
        "%%{init:\n{\"a\":1}\n}%%\npacket\n0-3: \"a\"\nbogus\n",
        "treemap-beta\n%% c\nbogus\n",
        "mindmap\n%% c\n  root((x\n",
        "gantt\n%% c\nfoo\n",
        "xychart-beta\n%% c\nfoo\n",
        "quadrantChart\n%% c\nfoo\n",
        "%% c\nsankey-beta\na,b\n",
    ] {
        let expected = format!("line {}:", input.lines().count());
        let error = orchestrator().process(input).unwrap_err().to_string();
        assert!(
            error.to_lowercase().contains(&expected),
            "expected {expected:?} in {error:?} for {input:?}"
        );
    }
}

#[test]
fn a_byte_order_mark_has_no_effect_on_the_output() {
    let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples");
    let mut count = 0;
    for entry in std::fs::read_dir(samples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "mmd") {
            continue;
        }
        let input = std::fs::read_to_string(&path).unwrap();
        let expected = orchestrator().process(&input).map_err(|e| e.to_string());
        let actual = orchestrator()
            .process(&format!("\u{feff}{input}"))
            .map_err(|e| e.to_string());
        assert_eq!(actual, expected, "{}", path.display());
        count += 1;
    }
    assert!(count > 20);
}
