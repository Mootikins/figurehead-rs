//! Parity tests for the user-journey (`journey`) diagram plugin
//!
//! Covers the full mermaid journey grammar:
//! header, `title`, `section`, task lines `name: score: actors`,
//! accTitle/accDescr (graceful ignore), comments, blank lines,
//! indentation, CRLF line endings, and YAML frontmatter tolerance.

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::journey::JourneyPipeline;

/// Doc example from mermaid/packages/mermaid/src/docs/syntax/userJourney.md
const DOC_EXAMPLE: &str = "journey
    title My working day
    section Go to work
      Make tea: 5: Me
      Go upstairs: 3: Me
      Do work: 1: Me, Cat
    section Go home
      Go downstairs: 5: Me
      Sit down: 5: Me
";

fn process(input: &str) -> String {
    JourneyPipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .unwrap()
}

fn process_ascii(input: &str) -> String {
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..Default::default()
    };
    JourneyPipeline
        .render(input, &config, &mut Diagnostics::default())
        .unwrap()
}

#[test]
fn doc_example_renders_all_elements() {
    let out = process(DOC_EXAMPLE);
    // Title
    assert!(out.contains("My working day"), "missing title:\n{out}");
    // Sections
    assert!(out.contains("Go to work"), "missing section:\n{out}");
    assert!(out.contains("Go home"), "missing section:\n{out}");
    // Tasks
    for task in [
        "Make tea",
        "Go upstairs",
        "Do work",
        "Go downstairs",
        "Sit down",
    ] {
        assert!(out.contains(task), "missing task {task}:\n{out}");
    }
    // Actors
    assert!(out.contains("Me, Cat"), "missing actor list:\n{out}");
    // Scores with faces
    assert!(out.contains("5/5 :-)"), "missing happy score:\n{out}");
    assert!(out.contains("3/5 :-|"), "missing neutral score:\n{out}");
    assert!(out.contains("1/5 :-("), "missing sad score:\n{out}");
}

#[test]
fn faces_follow_mermaid_score_ranges() {
    // mermaid svgDraw: score > 3 smile, score < 3 sad, otherwise ambivalent
    let out = process("journey\nsection S\nA: 4: X\nB: 3: X\nC: 2: X\n");
    assert!(out.contains("4/5 :-)"), "{out}");
    assert!(out.contains("3/5 :-|"), "{out}");
    assert!(out.contains("2/5 :-("), "{out}");
}

#[test]
fn orchestrator_detects_and_renders_journey() {
    let out = figurehead::render(DOC_EXAMPLE).unwrap();
    assert!(out.contains("Make tea"), "{out}");
    assert!(out.contains("Go to work"), "{out}");
}

#[test]
fn works_without_title() {
    let out = process("journey\nsection S\nTask one: 3: Me\n");
    assert!(out.contains("Task one"), "{out}");
    assert!(out.contains("S"), "{out}");
}

#[test]
fn tasks_before_any_section_get_implicit_lane() {
    let out = process("journey\nFloating task: 4: Me\n");
    assert!(out.contains("Floating task"), "{out}");
    assert!(out.contains("4/5 :-)"), "{out}");
}

#[test]
fn task_without_actors() {
    // `addTask` in journeyDb.js allows taskData with only a score
    let out = process("journey\nsection S\nLonely: 2\n");
    assert!(out.contains("Lonely"), "{out}");
    assert!(out.contains("2/5 :-("), "{out}");
}

#[test]
fn task_with_unparsable_score_is_ambivalent() {
    // Number('') -> NaN in mermaid; NaN comparisons make the face ambivalent
    let out = process("journey\nsection S\nOdd task: : Me\n");
    assert!(out.contains("Odd task"), "{out}");
    assert!(out.contains(":-|"), "{out}");
}

#[test]
fn task_without_task_data_is_tolerated() {
    // mermaid errors here; we are lenient and render the bare task
    let out = process("journey\nsection S\nJust a name\n");
    assert!(out.contains("Just a name"), "{out}");
}

#[test]
fn multiple_actors_are_listed() {
    let out = process("journey\nsection S\nShip it: 5: Alice, Bob, Carol\n");
    assert!(out.contains("Alice, Bob, Carol"), "{out}");
}

#[test]
fn comments_blank_lines_and_indentation_are_tolerated() {
    let input = "journey\n\n  %% a mermaid comment\n\t# a hash comment\n    title T\n\n    section S\n\n        Task: 3: Me\n";
    let out = process(input);
    assert!(out.contains("Task"), "{out}");
    assert!(!out.contains("mermaid comment"), "{out}");
    assert!(!out.contains("hash comment"), "{out}");
}

#[test]
fn crlf_line_endings_are_tolerated() {
    let input = "journey\r\ntitle T\r\nsection S\r\nTask: 3: Me\r\n";
    let out = process(input);
    assert!(out.contains("Task"), "{out}");
    assert!(out.contains('T'), "{out}");
}

#[test]
fn yaml_frontmatter_is_tolerated() {
    let input =
        "---\ntitle: front matter\nconfig:\n  theme: dark\n---\njourney\nsection S\nTask: 3: Me\n";
    let out = process(input);
    assert!(out.contains("Task"), "{out}");
    assert!(!out.contains("front matter"), "{out}");
}

#[test]
fn acc_title_and_descr_are_gracefully_ignored() {
    let input = "journey\naccTitle: The acc title\naccDescr: Single line description\ntitle Real title\nsection S\nTask: 3: Me\n";
    let out = process(input);
    assert!(out.contains("Real title"), "{out}");
    assert!(out.contains("Task"), "{out}");
    assert!(!out.contains("acc title"), "{out}");
    assert!(!out.contains("Single line description"), "{out}");
}

#[test]
fn multiline_acc_descr_is_gracefully_ignored() {
    let input =
        "journey\naccDescr {\n  A user journey for\n  family shopping\n}\nsection S\nTask: 3: Me\n";
    let out = process(input);
    assert!(out.contains("Task"), "{out}");
    assert!(!out.contains("family shopping"), "{out}");
}

#[test]
fn header_is_case_insensitive() {
    // the jison lexer runs with case-insensitive options
    let out = process("JOURNEY\nsection S\nTask: 3: Me\n");
    assert!(out.contains("Task"), "{out}");
}

#[test]
fn keywords_are_case_insensitive() {
    let out = process("journey\nTITLE Big Day\nSECTION Morning\nTask: 3: Me\n");
    assert!(out.contains("Big Day"), "{out}");
    assert!(out.contains("Morning"), "{out}");
}

#[test]
fn ascii_style_has_no_unicode_box_chars() {
    let out = process_ascii(DOC_EXAMPLE);
    assert!(out.is_ascii(), "expected pure ASCII output:\n{out}");
    assert!(out.contains('+'), "{out}");
    assert!(out.contains("Make tea"), "{out}");
}

#[test]
fn unicode_style_uses_box_drawing_chars() {
    let out = process(DOC_EXAMPLE);
    assert!(
        out.contains('\u{250c}') || out.contains('\u{2500}'),
        "expected box drawing chars:\n{out}"
    );
}

#[test]
fn empty_journey_does_not_error() {
    let out = process("journey\n");
    // Nothing to draw, but must not fail
    assert!(out.is_empty() || !out.contains("error"), "{out}");
}

#[test]
fn empty_section_renders_lane_with_label() {
    let out = process("journey\nsection Empty lane\n");
    assert!(out.contains("Empty lane"), "{out}");
}

#[test]
fn confidence_detects_journey_header_only() {
    let p = JourneyPipeline;
    assert!(p.confidence("journey\nsection S\n") > 0.5);
    assert!(p.confidence("  %% comment\njourney\n") > 0.5);
    assert_eq!(p.confidence("graph LR; A-->B"), 0.0);
    assert_eq!(p.confidence("pie\n\"a\": 1"), 0.0);
}

#[test]
fn score_out_of_range_still_renders() {
    let out = process("journey\nsection S\nWeird: 7: Me\n");
    assert!(out.contains("7/5 :-)"), "{out}");
}

#[test]
fn section_names_allow_spaces_and_punctuation() {
    let out = process("journey\nsection Order from website!\nBuy: 5: Me\n");
    assert!(out.contains("Order from website!"), "{out}");
}

#[test]
fn task_data_extra_colon_pieces_are_ignored() {
    // journeyDb.addTask only uses pieces[0] (score) and pieces[1] (actors)
    let out = process("journey\nsection S\nTask: 5: Me: extra stuff\n");
    assert!(out.contains("Task"), "{out}");
    assert!(out.contains("5/5"), "{out}");
    assert!(out.contains("Me"), "{out}");
    assert!(!out.contains("extra stuff"), "{out}");
}
