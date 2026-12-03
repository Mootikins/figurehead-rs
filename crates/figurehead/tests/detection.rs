//! The diagram type that each header and each text without a header selects

use figurehead::core::{
    Detector, Diagnostic, DiagnosticKind, Diagnostics, DiagramPipeline, RenderConfig,
};
use figurehead::plugins::flowchart::FlowchartDetector;
use figurehead::plugins::Orchestrator;

const HEADERS: &[(&str, &[&str])] = &[
    ("architecture", &["architecture", "architecture-beta"]),
    ("block", &["block", "block-beta"]),
    (
        "c4",
        &[
            "C4Context",
            "C4Container",
            "C4Component",
            "C4Dynamic",
            "C4Deployment",
        ],
    ),
    ("class", &["classDiagram", "classDiagram-v2"]),
    ("er", &["erDiagram"]),
    ("flowchart", &["graph", "flowchart", "flowchart-elk"]),
    ("gantt", &["gantt"]),
    ("gitgraph", &["gitGraph"]),
    ("info", &["info"]),
    ("journey", &["journey"]),
    ("kanban", &["kanban"]),
    ("mindmap", &["mindmap"]),
    ("packet", &["packet", "packet-beta"]),
    ("pie", &["pie"]),
    ("quadrant", &["quadrantChart"]),
    ("radar", &["radar", "radar-beta"]),
    ("requirement", &["requirementDiagram", "requirement"]),
    ("sankey", &["sankey", "sankey-beta"]),
    ("sequence", &["sequenceDiagram"]),
    ("state", &["stateDiagram", "stateDiagram-v2"]),
    ("timeline", &["timeline"]),
    ("treemap", &["treemap", "treemap-beta"]),
    ("xychart", &["xychart", "xychart-beta"]),
];

/// Text that the flowchart, sequence, class and state detectors accept
const OTHER_TYPES: &str =
    "graph LR flowchart --> --> -->\nparticipant A ->> B\nclass C { }\n[*] --> D\nclassDiagram";

fn detect(input: &str) -> Option<String> {
    let mut orchestrator = Orchestrator::with_all_plugins();
    let detected = orchestrator.detect_diagram_type(input).ok();
    // This call must not change the result.
    orchestrator.register_default_detectors();
    assert_eq!(orchestrator.detect_diagram_type(input).ok(), detected);
    detected
}

#[track_caller]
fn assert_detects(input: &str, expected: Option<&str>) {
    assert_eq!(detect(input).as_deref(), expected, "{input}");
}

#[test]
fn header_selects_the_type() {
    assert_eq!(HEADERS.len(), 23);
    for (name, headers) in HEADERS {
        for header in *headers {
            for input in [
                header.to_string(),
                format!("{header} text"),
                format!("{header};"),
                format!("{header}:"),
                format!("{header};:; text"),
                format!("\n\n  \t{header}"),
                format!("%% comment\n\n  %% comment\n{header}"),
                format!("---\ntitle: graph\n---\n{header}"),
                format!("%%{{init:\n {{}}}}%%\r\n{header}\r\n"),
            ] {
                assert_detects(&format!("{input}\n{OTHER_TYPES}"), Some(name));
                assert_detects(&input, Some(name));
            }
        }
    }
}

#[test]
fn some_headers_ignore_case() {
    for (name, headers) in HEADERS {
        for header in *headers {
            for other_case in [header.to_uppercase(), header.to_lowercase()] {
                if other_case == *header {
                    continue;
                }
                // Only these two header routes ignore case.
                if matches!(*name, "flowchart" | "gitgraph") {
                    for end in ["", ";", ":"] {
                        let input = format!("{other_case}{end}\n{OTHER_TYPES}");
                        assert_detects(&input, Some(name));
                    }
                } else if !matches!(*name, "class" | "sequence" | "state") {
                    assert_detects(&format!("{other_case}\n{OTHER_TYPES}"), Some("class"));
                }
                let expected = matches!(
                    *name,
                    "flowchart"
                        | "gitgraph"
                        | "class"
                        | "sequence"
                        | "state"
                        | "gantt"
                        | "xychart"
                        | "kanban"
                        | "timeline"
                );
                assert_detects(&other_case, expected.then_some(name));
                // The other types remove `;` and `:` only from a header in its usual case.
                if matches!(*name, "gantt" | "xychart" | "kanban" | "timeline") {
                    assert_detects(&format!("{other_case};"), None);
                    assert_detects(&format!("{other_case}:"), None);
                }
            }
        }
    }
}

#[test]
fn text_without_a_header_selects_the_type() {
    for (input, expected) in [
        ("A --> B --> C --> D[x]\nE --> F(y)", Some("flowchart")),
        ("my graph of things", Some("flowchart")),
        ("subgraph one\nA --> B\nend", Some("flowchart")),
        ("A->>B: hi", Some("sequence")),
        ("participant A\nA->>B: hi", Some("sequence")),
        ("Animal <|-- Duck", Some("class")),
        ("class Animal {\n}", Some("class")),
        ("text\nclassDiagram-v2", Some("class")),
        ("[*] --> A", Some("state")),
        ("state A\nA --> B", Some("state")),
        ("sequencediagrams", Some("sequence")),
        ("statediagrams", Some("state")),
        ("# comment\ntimeline", Some("timeline")),
        ("pie%%comment", Some("pie")),
        ("gantt%%comment", None),
        ("[*]", None),
        ("A --> B", None),
        ("plain text", None),
        ("text\npie", None),
        ("commit\nbranch develop", None),
        ("", None),
        ("%% comment", None),
    ] {
        assert_detects(input, expected);
    }
}

#[test]
fn node_name_that_is_like_a_header_does_not_select_the_type() {
    for node in ["Block", "Info", "Pie", "Packet", "Journey", "Treemap"] {
        let input = format!("{node} --> B[x]\nB --> C(y)\nC --> D{{z}}");
        assert_detects(&input, Some("flowchart"));
        assert_detects(&format!("{node} --> B"), None);
    }
}

#[test]
fn second_frontmatter_block_before_the_header() {
    let accepted = [
        "block", "class", "gitgraph", "info", "kanban", "packet", "pie", "radar", "sankey",
        "timeline",
    ];
    for (name, headers) in HEADERS {
        let input = format!("---\na: 1\n---\n---\nb: 2\n---\n{}", headers[0]);
        let expected = match *name {
            "flowchart" => Some("flowchart"),
            _ => accepted.contains(name).then_some(*name),
        };
        assert_detects(&input, expected);
    }
}

struct Fixed(f64);

impl Detector for Fixed {
    fn detect(&self, _input: &str) -> bool {
        self.0 > 0.5
    }

    fn confidence(&self, _input: &str) -> f64 {
        self.0
    }
}

struct CustomPipeline;

impl DiagramPipeline for CustomPipeline {
    fn name(&self) -> &'static str {
        "custom"
    }

    fn confidence(&self, input: &str) -> f64 {
        if input.contains("custom") {
            1.0
        } else {
            0.0
        }
    }

    fn render(
        &self,
        input: &str,
        _config: &RenderConfig,
        _diagnostics: &mut Diagnostics,
    ) -> anyhow::Result<String> {
        Ok(input.to_uppercase())
    }
}

#[test]
fn default_detectors_work_without_pipelines() {
    let mut orchestrator = Orchestrator::new();
    orchestrator.register_default_detectors();
    let mut names = orchestrator.get_detectors();
    names.sort();
    assert_eq!(
        names,
        ["class", "flowchart", "gitgraph", "sequence", "state"]
    );
    for (name, headers) in HEADERS {
        if !names.iter().any(|n| n == name) {
            continue;
        }
        for header in *headers {
            let input = format!("{header};\n{OTHER_TYPES}");
            assert_eq!(orchestrator.detect_diagram_type(&input).unwrap(), *name);
        }
    }
    assert!(orchestrator.detect_diagram_type("pie").is_err());
}

#[test]
fn registered_detector_replaces_the_default_detector() {
    let text = "A --> B[x]\nB --> C(y)\nC --> D{z}";
    let mut orchestrator = Orchestrator::with_all_plugins();
    orchestrator.register_default_detectors();
    assert_eq!(orchestrator.detect_diagram_type(text).unwrap(), "flowchart");

    orchestrator.register_detector("flowchart".to_string(), Box::new(Fixed(0.0)));
    assert!(orchestrator.detect_diagram_type(text).is_err());
    let detected = orchestrator.detect_diagram_type("graph TD\nA --> B");
    assert_eq!(detected.unwrap(), "flowchart");

    orchestrator.register_detector("flowchart".to_string(), Box::new(FlowchartDetector::new()));
    assert_eq!(orchestrator.detect_diagram_type(text).unwrap(), "flowchart");
}

#[test]
fn custom_detector_and_pipeline_with_one_name_both_count() {
    let mut orchestrator = Orchestrator::with_all_plugins();
    orchestrator.register_detector("custom".to_string(), Box::new(Fixed(0.6)));
    let error = orchestrator.process("text").unwrap_err();
    assert_eq!(error.to_string(), "Unsupported diagram type: custom");

    orchestrator.register_pipeline(Box::new(CustomPipeline));
    assert_eq!(orchestrator.process("text").unwrap(), "TEXT");

    orchestrator.register_detector("custom".to_string(), Box::new(Fixed(0.0)));
    assert_eq!(orchestrator.process("a custom").unwrap(), "A CUSTOM");
    assert!(orchestrator.process("text").is_err());
}

#[test]
fn direct_calls_do_not_add_a_title() {
    let orchestrator = Orchestrator::with_all_plugins();
    for (name, body) in [
        ("flowchart", "graph LR\nA --> B\n"),
        ("sequence", "sequenceDiagram\nA->>B: hi\n"),
        ("class", "classDiagram\nclass A\n"),
    ] {
        let raw = format!("---\ntitle: My title\n---\n{body}");
        let process = |input: &str| match name {
            "flowchart" => {
                let (output, _) = orchestrator.process_flowchart_with_database(input)?;
                assert_eq!(output, orchestrator.process_flowchart(input)?);
                Ok(output)
            }
            "sequence" => orchestrator.process_sequence(input),
            _ => orchestrator.process_class(input),
        };
        let output: anyhow::Result<String> = process(&raw);
        assert_eq!(output.unwrap(), process(body).unwrap(), "{name}");
    }
}

/// A pipeline outside the crate can record a skip.
struct SkippingPipeline;

impl DiagramPipeline for SkippingPipeline {
    fn name(&self) -> &'static str {
        "skipping"
    }

    fn headers(&self) -> &'static [&'static str] {
        &["skipping"]
    }

    fn render(
        &self,
        _input: &str,
        _config: &RenderConfig,
        diagnostics: &mut Diagnostics,
    ) -> anyhow::Result<String> {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Skipped,
            line: Some(2),
            text: "bad".to_string(),
            reason: "not valid".to_string(),
        });
        Ok("done".to_string())
    }
}

#[test]
fn an_outside_pipeline_records_a_skip() {
    let mut orchestrator = Orchestrator::new();
    orchestrator.register_pipeline(Box::new(SkippingPipeline));
    let mut diagnostics = Diagnostics::default();
    let output = orchestrator.process_with("skipping\nbad\n", &mut diagnostics);
    assert_eq!(output.unwrap(), "done");
    let text: Vec<String> = diagnostics
        .items()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(text, ["Line 2: 'bad': not valid"]);
}
