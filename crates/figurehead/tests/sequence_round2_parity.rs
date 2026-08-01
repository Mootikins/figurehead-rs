//! Round-2 mermaid feature-parity integration tests for the sequence plugin.
//!
//! Covers: create/destroy participant lifecycle, --style plumbing through
//! the orchestrator, deep frame nesting quality, actor distinction and
//! named HTML entity decoding. Examples come from
//! mermaid/packages/mermaid/src/docs/syntax/sequenceDiagram.md.

use figurehead::core::{CharacterSet, Parser, RenderConfig};
use figurehead::plugins::sequence::{
    SequenceDatabase, SequenceItem, SequenceParser, SequenceRenderer,
};
use figurehead::plugins::Orchestrator;

fn parse(input: &str) -> SequenceDatabase {
    let mut db = SequenceDatabase::new();
    SequenceParser::new().parse(input, &mut db).unwrap();
    db
}

fn render(input: &str) -> String {
    let db = parse(input);
    SequenceRenderer::new().render(&db).unwrap()
}

fn render_ascii(input: &str) -> String {
    let db = parse(input);
    SequenceRenderer::with_style(CharacterSet::Ascii)
        .render(&db)
        .unwrap()
}

/// The mermaid docs create/destroy example
const CREATE_DESTROY_EXAMPLE: &str = "sequenceDiagram
    Alice->>Bob: Hello Bob, how are you ?
    Bob->>Alice: Fine, thank you. And you?
    create participant Carl
    Alice->>Carl: Hi Carl!
    create actor D as Donald
    Carl->>D: Hi!
    destroy Carl
    Alice-xCarl: We are too many
    destroy Bob
    Bob->>Alice: I agree";

// ---------------------------------------------------------------------------
// create / destroy lifecycle
// ---------------------------------------------------------------------------

#[test]
fn create_emits_lifecycle_items() {
    let db = parse("sequenceDiagram\n    A->>B: hi\n    create participant C\n    A->>C: welcome");
    assert!(db
        .items()
        .iter()
        .any(|i| matches!(i, SequenceItem::Create(id) if id == "C")));
}

#[test]
fn destroy_emits_lifecycle_items() {
    let db = parse("sequenceDiagram\n    A->>B: hi\n    destroy B\n    A-xB: bye");
    assert!(db
        .items()
        .iter()
        .any(|i| matches!(i, SequenceItem::Destroy(id) if id == "B")));
}

#[test]
fn created_participant_has_no_top_header() {
    let output = render("sequenceDiagram\n    Alice->>Bob: Hello\n    create participant Carl\n    Alice->>Carl: Hi Carl!");
    let lines: Vec<&str> = output.lines().collect();
    // The first three rows are the header band: Carl must not appear there
    let header_band = lines[..3].join("\n");
    assert!(!header_band.contains("Carl"), "output:\n{}", output);
    // But Carl's box appears later, mid-diagram
    assert!(output.contains("Carl"), "output:\n{}", output);
}

#[test]
fn created_participant_box_is_at_message_row() {
    let output = render("sequenceDiagram\n    Alice->>Bob: Hello\n    create participant Carl\n    Alice->>Carl: Hi Carl!");
    let lines: Vec<&str> = output.lines().collect();
    let carl_row = lines.iter().position(|l| l.contains("Carl")).unwrap();
    let msg_row = lines.iter().position(|l| l.contains("Hi Carl!")).unwrap();
    // The mid-diagram box's label row is the creating-message row
    assert_eq!(carl_row, msg_row, "output:\n{}", output);
    // With a border above and below
    assert!(lines[carl_row - 1].contains('┌'), "output:\n{}", output);
    assert!(lines[carl_row + 1].contains('└'), "output:\n{}", output);
}

#[test]
fn destroyed_participant_lifeline_ends_with_cross() {
    let output = render("sequenceDiagram\n    Alice->>Bob: hi\n    destroy Bob\n    Alice-xBob: bye\n    Alice->>Alice: alone now");
    assert!(output.contains('✕'), "output:\n{}", output);
    let lines: Vec<&str> = output.lines().collect();
    let cross_row = lines.iter().position(|l| l.contains('✕')).unwrap();
    // No lifeline below the cross in the cross's column
    let col = lines[cross_row].chars().position(|c| c == '✕').unwrap();
    for line in &lines[cross_row + 1..] {
        let ch = line.chars().nth(col).unwrap_or(' ');
        assert_ne!(ch, '│', "lifeline continues after ✕:\n{}", output);
    }
}

#[test]
fn destroy_cross_is_ascii_in_ascii_mode() {
    let output =
        render_ascii("sequenceDiagram\n    Alice->>Bob: hi\n    destroy Bob\n    Alice-xBob: bye");
    assert!(output.is_ascii(), "output:\n{}", output);
    assert!(output.contains('X'), "output:\n{}", output);
}

#[test]
fn mermaid_docs_create_destroy_example_renders() {
    let output = render(CREATE_DESTROY_EXAMPLE);
    assert!(output.contains("Hello Bob, how are you ?"));
    assert!(output.contains("Hi Carl!"));
    assert!(output.contains("We are too many"));
    assert!(output.contains("I agree"));
    assert!(output.contains("Carl"));
    assert!(output.contains("Donald"));
    // Two destroys => two crosses
    assert_eq!(output.matches('✕').count(), 2, "output:\n{}", output);
    // Carl must not be in the top header band
    let lines: Vec<&str> = output.lines().collect();
    assert!(
        !lines[..3].join("\n").contains("Carl"),
        "output:\n{}",
        output
    );
}

#[test]
fn create_inside_frame_does_not_corrupt_border() {
    let output = render(
        "sequenceDiagram\n    A->>B: go\n    loop retry\n        create participant W\n        A->>W: spawn\n    end",
    );
    // Frame top border row must still contain the loop label
    assert!(output.contains("loop retry"), "output:\n{}", output);
    // Frame is closed
    assert!(
        output.contains('└') && output.contains('┘'),
        "output:\n{}",
        output
    );
}

#[test]
fn destroy_without_following_message_is_tolerated() {
    // Lenient: mermaid errors here, we just keep the lifeline
    let output = render("sequenceDiagram\n    A->>B: hi\n    destroy B");
    assert!(output.contains('A') && output.contains('B'));
}

// ---------------------------------------------------------------------------
// --style plumbing through the orchestrator
// ---------------------------------------------------------------------------

#[test]
fn orchestrator_plumbs_ascii_style_to_sequence_renderer() {
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..RenderConfig::default()
    };
    let mut orchestrator = Orchestrator::all_plugins(config);
    orchestrator.register_default_detectors();
    let output = orchestrator
        .process("sequenceDiagram\n    Alice->>Bob: Hello\n    loop check\n        Bob->>Bob: think\n    end")
        .unwrap();
    assert!(output.is_ascii(), "expected pure ASCII output:\n{}", output);
    assert!(output.contains('+'), "output:\n{}", output);
}

#[test]
fn orchestrator_default_style_is_unicode() {
    let mut orchestrator = Orchestrator::all_plugins(RenderConfig::default());
    orchestrator.register_default_detectors();
    let output = orchestrator
        .process("sequenceDiagram\n    Alice->>Bob: Hello")
        .unwrap();
    assert!(output.contains('┌'), "output:\n{}", output);
}

// ---------------------------------------------------------------------------
// Deep frame nesting quality
// ---------------------------------------------------------------------------

#[test]
fn three_level_nesting_keeps_frame_borders_intact() {
    let output = render(
        "sequenceDiagram\n    A->>B: go\n    alt outer\n        loop mid\n            opt deep\n                B->>B: think\n                B->>A: reply\n            end\n        end\n    else other\n        A->>B: fallback\n    end",
    );
    let lines: Vec<&str> = output.lines().collect();
    // All three labels present
    for label in ["alt outer", "loop mid", "opt deep"] {
        assert!(output.contains(label), "missing {}:\n{}", label, output);
    }
    // Each frame's top-left corner column must carry a matching vertical
    // border below it until the bottom corner in the same column.
    for kw in ["alt", "loop", "opt"] {
        let top = lines
            .iter()
            .position(|l| l.contains(&format!("{} ", kw)))
            .unwrap();
        let col = lines[top]
            .chars()
            .position(|c| c == '┌')
            .unwrap_or_else(|| panic!("no corner on {} row:\n{}", kw, output));
        let col_chars: Vec<char> = lines
            .iter()
            .map(|l| l.chars().nth(col).unwrap_or(' '))
            .collect();
        let bottom = col_chars
            .iter()
            .rposition(|c| *c == '└')
            .unwrap_or_else(|| panic!("no bottom corner for {}:\n{}", kw, output));
        for (row, c) in col_chars.iter().enumerate().take(bottom).skip(top + 1) {
            assert!(
                *c == '│' || *c == '├',
                "frame {} side broken at row {} (found {:?}):\n{}",
                kw,
                row,
                c,
                output
            );
        }
    }
}

#[test]
fn self_message_inside_nested_frames_stays_inside() {
    let output = render(
        "sequenceDiagram\n    A->>B: go\n    alt a\n        loop b\n            opt c\n                B->>B: a fairly long self label\n            end\n        end\n    end",
    );
    // The self-message label must render fully
    assert!(
        output.contains("a fairly long self label"),
        "output:\n{}",
        output
    );
    // Every row must be free of doubled frame-border corruption: the label
    // must not overwrite a vertical border (no '│' inside the label text)
    let line = output
        .lines()
        .find(|l| l.contains("a fairly long self label"))
        .unwrap();
    let after_label =
        &line[line.find("a fairly long self label").unwrap() + "a fairly long self label".len()..];
    // The three closing frame borders remain after the label
    assert_eq!(after_label.matches('│').count(), 3, "output:\n{}", output);
}

#[test]
fn ascii_three_level_nesting_is_clean() {
    let output = render_ascii(
        "sequenceDiagram\n    A->>B: go\n    alt outer\n        loop mid\n            opt deep\n                B->>B: think\n            end\n        end\n    end",
    );
    assert!(output.is_ascii(), "output:\n{}", output);
    for label in ["alt outer", "loop mid", "opt deep"] {
        assert!(output.contains(label), "missing {}:\n{}", label, output);
    }
}

// ---------------------------------------------------------------------------
// Actor distinction
// ---------------------------------------------------------------------------

#[test]
fn actor_gets_stick_figure_glyph_in_unicode() {
    let output =
        render("sequenceDiagram\n    actor Alice\n    participant Bob\n    Alice->>Bob: Hello");
    assert!(output.contains("☺ Alice"), "output:\n{}", output);
    assert!(!output.contains("☺ Bob"), "output:\n{}", output);
}

#[test]
fn actor_ascii_mode_has_no_glyph() {
    let output = render_ascii("sequenceDiagram\n    actor Alice\n    Alice->>Bob: Hello");
    assert!(output.is_ascii(), "output:\n{}", output);
    assert!(output.contains("Alice"), "output:\n{}", output);
}

// ---------------------------------------------------------------------------
// Named HTML entities
// ---------------------------------------------------------------------------

#[test]
fn named_entities_decoded_in_message_labels() {
    let db = parse("sequenceDiagram\n    A->>B: fish #amp; chips #hearts; #copy;");
    assert_eq!(db.messages().next().unwrap().label, "fish & chips ♥ ©");
}

#[test]
fn mermaid_docs_entity_example() {
    // From the docs: B->>A: I #9829; you #infin; times more!
    let db = parse(
        "sequenceDiagram\n    A->>B: I #9829; you!\n    B->>A: I #9829; you #infin; times more!",
    );
    let labels: Vec<_> = db.messages().map(|m| m.label.as_str()).collect();
    assert_eq!(labels, vec!["I ♥ you!", "I ♥ you ∞ times more!"]);
}

#[test]
fn named_entities_lt_gt_quot() {
    let db = parse("sequenceDiagram\n    A->>B: #lt;tag#gt; #quot;quoted#quot; a#apos;s");
    assert_eq!(db.messages().next().unwrap().label, "<tag> \"quoted\" a's");
}

#[test]
fn named_entity_not_split_by_semicolon_statements() {
    let db = parse("sequenceDiagram;A->>B: salt #amp; pepper;B->>A: ok");
    let labels: Vec<_> = db.messages().map(|m| m.label.as_str()).collect();
    assert_eq!(labels, vec!["salt & pepper", "ok"]);
}

#[test]
fn unknown_named_entity_left_verbatim() {
    let db = parse("sequenceDiagram\n    A->>B: see #notarealentity; here");
    assert_eq!(
        db.messages().next().unwrap().label,
        "see #notarealentity; here"
    );
}

#[test]
fn named_entities_in_notes_and_titles() {
    let db = parse("sequenceDiagram\n    title Fish #amp; Chips\n    Note over A: 5 #lt; 10");
    assert_eq!(db.title(), Some("Fish & Chips"));
    let note_text = db
        .items()
        .iter()
        .find_map(|i| match i {
            SequenceItem::Note(n) => Some(n.text.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(note_text, "5 < 10");
}
