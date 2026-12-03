//! Requirement diagram parity tests
//!
//! End-to-end tests for the `requirementDiagram` plugin using the real
//! examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/requirementDiagram.md).

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, DiamondStyle, RenderConfig};
use figurehead::plugins::requirement::RequirementPipeline;

fn render(input: &str) -> String {
    render_with(input, CharacterSet::Unicode)
}

fn render_with(input: &str, style: CharacterSet) -> String {
    RequirementPipeline
        .render(
            input,
            &RenderConfig::new(style, DiamondStyle::default()),
            &mut Diagnostics::default(),
        )
        .unwrap()
}

// ============================================================================
// Doc example: "Rendering requirements is straightforward."
// ============================================================================

const MINIMAL_EXAMPLE: &str = r#"    requirementDiagram

    requirement test_req {
    id: 1
    text: the test text.
    risk: high
    verifymethod: test
    }

    element test_entity {
    type: simulation
    }

    test_entity - satisfies -> test_req
"#;

#[test]
fn test_minimal_doc_example() {
    let output = render(MINIMAL_EXAMPLE);
    assert!(output.contains("<<requirement>>"));
    assert!(output.contains("test_req"));
    assert!(output.contains("id: 1"));
    assert!(output.contains("text: the test text."));
    assert!(output.contains("risk: high"));
    assert!(output.contains("verifyMethod: test"));
    assert!(output.contains("<<element>>"));
    assert!(output.contains("test_entity"));
    assert!(output.contains("type: simulation"));
    assert!(output.contains("satisfies"));
}

#[test]
fn test_minimal_doc_example_ascii() {
    let output = render_with(MINIMAL_EXAMPLE, CharacterSet::Ascii);
    assert!(
        output.is_ascii(),
        "non-ascii output in ascii mode:\n{output}"
    );
    assert!(output.contains("satisfies"));
    assert!(output.contains("+--"));
}

// ============================================================================
// Doc example: "Larger Example" (uses all features of the diagram)
// ============================================================================

const LARGER_EXAMPLE: &str = r#"    requirementDiagram

    requirement test_req {
    id: 1
    text: the test text.
    risk: high
    verifymethod: test
    }

    functionalRequirement test_req2 {
    id: 1.1
    text: the second test text.
    risk: low
    verifymethod: inspection
    }

    performanceRequirement test_req3 {
    id: 1.2
    text: the third test text.
    risk: medium
    verifymethod: demonstration
    }

    interfaceRequirement test_req4 {
    id: 1.2.1
    text: the fourth test text.
    risk: medium
    verifymethod: analysis
    }

    physicalRequirement test_req5 {
    id: 1.2.2
    text: the fifth test text.
    risk: medium
    verifymethod: analysis
    }

    designConstraint test_req6 {
    id: 1.2.3
    text: the sixth test text.
    risk: medium
    verifymethod: analysis
    }

    element test_entity {
    type: simulation
    }

    element test_entity2 {
    type: word doc
    docRef: reqs/test_entity
    }

    element test_entity3 {
    type: "test suite"
    docRef: github.com/all_the_tests
    }


    test_entity - satisfies -> test_req2
    test_req - traces -> test_req2
    test_req - contains -> test_req3
    test_req3 - contains -> test_req4
    test_req4 - derives -> test_req5
    test_req5 - refines -> test_req6
    test_entity3 - verifies -> test_req5
    test_req <- copies - test_entity2
"#;

#[test]
fn test_larger_doc_example() {
    let output = render(LARGER_EXAMPLE);

    // All six requirement types render with their header tag
    assert!(output.contains("<<requirement>>"));
    assert!(output.contains("<<functionalRequirement>>"));
    assert!(output.contains("<<performanceRequirement>>"));
    assert!(output.contains("<<interfaceRequirement>>"));
    assert!(output.contains("<<physicalRequirement>>"));
    assert!(output.contains("<<designConstraint>>"));
    assert!(output.contains("<<element>>"));

    // All nodes present
    for name in [
        "test_req",
        "test_req2",
        "test_req3",
        "test_req4",
        "test_req5",
        "test_req6",
        "test_entity",
        "test_entity2",
        "test_entity3",
    ] {
        assert!(output.contains(name), "missing node {name} in:\n{output}");
    }

    // Field values, including quoted values and docRef
    assert!(output.contains("id: 1.2.3"));
    assert!(output.contains("risk: medium"));
    assert!(output.contains("verifyMethod: demonstration"));
    assert!(output.contains("type: word doc"));
    assert!(output.contains("type: test suite")); // quotes stripped
    assert!(output.contains("docRef: reqs/test_entity"));
    assert!(output.contains("docRef: github.com/all_the_tests"));

    // Relationship labels, including the <- backward form (copies)
    for label in [
        "satisfies",
        "traces",
        "contains",
        "derives",
        "refines",
        "verifies",
        "copies",
    ] {
        assert!(output.contains(label), "missing edge label {label}");
    }
}

#[test]
fn test_larger_doc_example_ascii() {
    let output = render_with(LARGER_EXAMPLE, CharacterSet::Ascii);
    assert!(
        output.is_ascii(),
        "non-ascii output in ascii mode:\n{output}"
    );
}

// ============================================================================
// Doc example: Markdown formatting (quoted names and text)
// ============================================================================

#[test]
fn test_markdown_formatting_example() {
    let input = r#"requirementDiagram

requirement "__test_req__" {
    id: 1
    text: "*italicized text* **bold text**"
    risk: high
    verifymethod: test
}
"#;
    let output = render(input);
    assert!(output.contains("__test_req__"));
    // The text is kept verbatim (markdown passes through); it may be
    // wrapped across lines by the box layout.
    assert!(output.contains("*italicized text*"));
    assert!(output.contains("**bold text**"));
}

// ============================================================================
// Doc example: Direction
// ============================================================================

#[test]
fn test_direction_doc_example() {
    let input = r#"requirementDiagram

direction LR

requirement test_req {
    id: 1
    text: the test text.
    risk: high
    verifymethod: test
}

element test_entity {
    type: simulation
}

test_entity - satisfies -> test_req
"#;
    let output = render(input);
    assert!(output.contains("satisfies"));

    // LR: the boxes stand side by side, so the arrow points right. The
    // label stands on its line, or in the row below it.
    let rows: Vec<&str> = output.lines().collect();
    let label = rows.iter().position(|l| l.contains("satisfies")).unwrap();
    let arrow = rows.iter().position(|l| l.contains('▶'));
    assert!(
        arrow.is_some_and(|y| y == label || y + 1 == label),
        "expected side-by-side boxes:\n{output}"
    );
    // Review of B15: the arrow meets test_req on a side row, not on its
    // divider row (no `▶├`).
    assert!(!output.contains("▶├"), "{output}");
}

#[test]
fn test_all_directions_accepted() {
    for dir in ["TB", "BT", "LR", "RL"] {
        let input = format!(
            "requirementDiagram\ndirection {dir}\nrequirement a {{\nid: 1\n}}\nelement b {{\ntype: t\n}}\na - contains -> b\n"
        );
        let output = render(&input);
        assert!(output.contains("contains"), "direction {dir} failed");
    }
}

// ============================================================================
// Doc examples: Styling (parse-and-ignore)
// ============================================================================

#[test]
fn test_direct_styling_example_ignored() {
    let input = r#"requirementDiagram

requirement test_req {
    id: 1
    text: styling example
    risk: low
    verifymethod: test
}

element test_entity {
    type: simulation
}

style test_req fill:#ffa,stroke:#000, color: green
style test_entity fill:#f9f,stroke:#333, color: blue
"#;
    let output = render(input);
    assert!(output.contains("test_req"));
    assert!(output.contains("test_entity"));
    // Style CSS never leaks into the rendered output
    assert!(!output.contains("fill"));
    assert!(!output.contains("#ffa"));
}

#[test]
fn test_classdef_example_ignored() {
    let input = r#"requirementDiagram

requirement test_req {
    id: 1
    text: "class styling example"
    risk: low
    verifymethod: test
}

element test_entity {
    type: simulation
}

classDef important fill:#f96,stroke:#333,stroke-width:4px
classDef test fill:#ffa,stroke:#000
classDef default fill:#f9f,stroke:#333,stroke-width:4px;
"#;
    let output = render(input);
    assert!(output.contains("test_req"));
    assert!(!output.contains("stroke"));
}

#[test]
fn test_combined_styling_example_ignored() {
    let input = r#"requirementDiagram

requirement test_req:::important {
    id: 1
    text: "class styling example"
    risk: low
    verifymethod: test
}

element test_entity {
    type: simulation
}

classDef important font-weight:bold

class test_entity important
style test_entity fill:#f9f,stroke:#333
"#;
    let output = render(input);
    assert!(output.contains("test_req"));
    assert!(output.contains("test_entity"));
    assert!(!output.contains("important"));
    assert!(!output.contains(":::"));
}

#[test]
fn test_shorthand_class_after_definition_ignored() {
    let input = r#"requirementDiagram

element test_elem {
}

test_elem:::myClass
"#;
    let output = render(input);
    assert!(output.contains("test_elem"));
    assert!(!output.contains("myClass"));
}

#[test]
fn test_class_keyword_with_multiple_ids() {
    let input = r#"requirementDiagram

requirement test_req {
    id: 1
}

element test_entity {
    type: simulation
}

class test_req,test_entity important
"#;
    let output = render(input);
    assert!(output.contains("test_req"));
    assert!(output.contains("test_entity"));
}

// ============================================================================
// Relationship forms
// ============================================================================

#[test]
fn test_all_relationship_kinds() {
    for kind in [
        "contains",
        "copies",
        "derives",
        "satisfies",
        "verifies",
        "refines",
        "traces",
    ] {
        let input = format!(
            "requirementDiagram\nrequirement a {{\nid: 1\n}}\nrequirement b {{\nid: 2\n}}\na - {kind} -> b\n"
        );
        let output = render(&input);
        assert!(output.contains(kind), "missing label for {kind}");
    }
}

#[test]
fn test_backward_arrow_form() {
    let input =
        "requirementDiagram\nrequirement a {\nid: 1\n}\nelement b {\ntype: t\n}\na <- copies - b\n";
    let output = render(input);
    assert!(output.contains("copies"));
}

// ============================================================================
// Input tolerance: comments, blank lines, CRLF, indentation, frontmatter
// ============================================================================

#[test]
fn test_tolerates_comments_and_crlf() {
    let input = "%% a comment\r\n\r\n  requirementDiagram\r\n  %% another\r\n  requirement r {\r\n    id: 1\r\n  }\r\n";
    let output = render(input);
    assert!(output.contains("<<requirement>>"));
    assert!(!output.contains("comment"));
}

#[test]
fn test_tolerates_yaml_frontmatter() {
    let input = "---\ntitle: Reqs\nconfig:\n  theme: forest\n---\nrequirementDiagram\nrequirement r {\nid: 1\n}\n";
    let output = render(input);
    assert!(output.contains("<<requirement>>"));
    assert!(!output.contains("forest"));
}

#[test]
fn test_tolerates_acc_title_and_descr() {
    let input = "requirementDiagram\naccTitle: Accessible Title\naccDescr: Accessible description\nrequirement r {\nid: 1\n}\n";
    let output = render(input);
    assert!(output.contains("<<requirement>>"));
    assert!(!output.contains("Accessible"));
}

// ============================================================================
// Detection / pipeline behavior
// ============================================================================

#[test]
fn test_detection_confidence() {
    let pipeline = RequirementPipeline;
    assert!(pipeline.confidence(MINIMAL_EXAMPLE) > 0.8);
    assert!(pipeline.confidence("requirement r {\nid: 1\n}\n") > 0.5);
    assert_eq!(pipeline.confidence("sequenceDiagram\nA->>B: hi\n"), 0.0);
}

#[test]
fn test_orchestrator_dispatches_requirement() {
    // Full end-to-end through the public API (auto-detection)
    let output = figurehead::render(MINIMAL_EXAMPLE).unwrap();
    assert!(output.contains("<<requirement>>"));
    assert!(output.contains("satisfies"));
}

#[test]
fn test_unknown_relationship_endpoint_does_not_panic() {
    let input = "requirementDiagram\nrequirement a {\nid: 1\n}\na - contains -> ghost\n";
    let output = render(input);
    assert!(output.contains("<<requirement>>"));
}

#[test]
fn test_case_insensitive_header_and_keys() {
    let input =
        "REQUIREMENTDIAGRAM\nREQUIREMENT r {\nID: 9\nRISK: High\nVERIFYMETHOD: Inspection\n}\n";
    let output = render(input);
    assert!(output.contains("id: 9"));
    assert!(output.contains("risk: high"));
    assert!(output.contains("verifyMethod: inspection"));
}
