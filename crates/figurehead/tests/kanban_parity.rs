//! Integration tests for the kanban diagram plugin
//!
//! Uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/kanban.md).

use figurehead::core::{CharacterSet, RenderConfig};
use figurehead::plugins::orchestrator::Orchestrator;
use figurehead::render;

fn render_ascii(input: &str) -> String {
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..RenderConfig::default()
    };
    let orchestrator = Orchestrator::all_plugins(config);
    orchestrator.process(input).unwrap()
}

const FULL_EXAMPLE: &str = "---
config:
  kanban:
    ticketBaseUrl: 'https://mermaidchart.atlassian.net/browse/#TICKET#'
---
kanban
  Todo
    [Create Documentation]
    docs[Create Blog about the new diagram]
  [In progress]
    id6[Create renderer so that it works in all cases. We also add some extra text here for testing purposes. And some more just for the extra flare.]
  id9[Ready for deploy]
    id8[Design grammar]@{ assigned: 'knsv' }
  id10[Ready for test]
    id4[Create parsing tests]@{ ticket: MC-2038, assigned: 'K.Sveidqvist', priority: 'High' }
    id66[last item]@{ priority: 'Very Low', assigned: 'knsv' }
  id11[Done]
    id5[define getData]
    id2[Title of diagram is more than 100 chars when user duplicates diagram with 100 char]@{ ticket: MC-2036, priority: 'Very High'}
    id3[Update DB function]@{ ticket: MC-2037, assigned: knsv, priority: 'High' }

  id12[Can't reproduce]
    id3[Weird flickering in Firefox]
";

#[test]
fn test_minimal_kanban() {
    let input = "kanban\n  column1[Column Title]\n    task1[Task Description]\n";
    let output = render(input).unwrap();
    assert!(output.contains("Column Title"), "output:\n{output}");
    assert!(output.contains("Task Description"), "output:\n{output}");
}

#[test]
fn test_full_example_columns_present() {
    let output = render(FULL_EXAMPLE).unwrap();
    for title in [
        "Todo",
        "In progress",
        "Ready for deploy",
        "Ready for test",
        "Done",
        "Can't reproduce",
    ] {
        assert!(
            output.contains(title),
            "missing column {title} in:\n{output}"
        );
    }
}

#[test]
fn test_full_example_cards_present() {
    let output = render(FULL_EXAMPLE).unwrap();
    for text in [
        "Create Documentation",
        "Design grammar",
        "define getData",
        "Weird flickering",
        "Firefox",
    ] {
        assert!(output.contains(text), "missing card {text} in:\n{output}");
    }
}

#[test]
fn test_metadata_footer_rendered() {
    let output = render(FULL_EXAMPLE).unwrap();
    assert!(output.contains("MC-2038"), "output:\n{output}");
    assert!(output.contains("K.Sveidqvist"), "output:\n{output}");
    assert!(output.contains("High"), "output:\n{output}");
    assert!(output.contains("Very Low"), "output:\n{output}");
}

#[test]
fn test_metadata_unquoted_values() {
    let input =
        "kanban\n  todo[Todo]\n    id3[Update Database Function]@{ ticket: MC-2037, assigned: 'knsv', priority: 'High' }\n";
    let output = render(input).unwrap();
    assert!(output.contains("MC-2037"), "output:\n{output}");
    assert!(output.contains("knsv"), "output:\n{output}");
    // Quotes are stripped from values
    assert!(!output.contains("'knsv'"), "output:\n{output}");
}

#[test]
fn test_bare_text_column_and_auto_id_card() {
    let input = "kanban\n  Todo\n    [Create Documentation]\n";
    let output = render(input).unwrap();
    assert!(output.contains("Todo"), "output:\n{output}");
    assert!(output.contains("Create Documentation"), "output:\n{output}");
    // Brackets must not leak into output
    assert!(
        !output.contains("[Create Documentation]"),
        "brackets leaked:\n{output}"
    );
}

#[test]
fn test_long_card_text_wraps() {
    let output = render(FULL_EXAMPLE).unwrap();
    assert!(output.contains("Create renderer"), "output:\n{output}");
    let max_width = output.lines().map(|l| l.chars().count()).max().unwrap();
    assert!(max_width <= 130, "line too wide ({max_width}):\n{output}");
}

#[test]
fn test_columns_wrap_to_multiple_rows() {
    // Six columns cannot fit side by side in ~100 cols: expect wrapping
    let output = render(FULL_EXAMPLE).unwrap();
    let todo_line = output
        .lines()
        .position(|l| l.contains("Todo"))
        .expect("Todo missing");
    let last_line = output
        .lines()
        .position(|l| l.contains("Can't reproduce"))
        .expect("Can't reproduce missing");
    assert!(
        last_line > todo_line,
        "expected later column rows to wrap below:\n{output}"
    );
}

#[test]
fn test_duplicate_ids_tolerated() {
    // id3 appears twice in the doc example
    let output = render(FULL_EXAMPLE).unwrap();
    assert!(output.contains("Update DB function"), "output:\n{output}");
    assert!(output.contains("Weird flickering"), "output:\n{output}");
}

#[test]
fn test_class_and_icon_suffixes_ignored() {
    let input = "kanban\n  todo[Todo]:::styleclass\n    t1[Task one]:::urgent\n    t2[Task two]::icon(fa fa-book)\n";
    let output = render(input).unwrap();
    assert!(output.contains("Todo"), "output:\n{output}");
    assert!(output.contains("Task one"), "output:\n{output}");
    assert!(output.contains("Task two"), "output:\n{output}");
    assert!(!output.contains("styleclass"), "output:\n{output}");
    assert!(!output.contains("urgent"), "output:\n{output}");
    assert!(!output.contains("fa-book"), "output:\n{output}");
}

#[test]
fn test_comments_blank_lines_and_crlf_tolerated() {
    let input = "kanban\r\n%% comment line\r\n\r\n  todo[Todo]\r\n    t1[Task]\r\n";
    let output = render(input).unwrap();
    assert!(output.contains("Todo"), "output:\n{output}");
    assert!(output.contains("Task"), "output:\n{output}");
    assert!(!output.contains("comment line"), "output:\n{output}");
}

#[test]
fn test_frontmatter_config_tolerated() {
    let output = render(FULL_EXAMPLE).unwrap();
    assert!(!output.contains("ticketBaseUrl"), "output:\n{output}");
    assert!(!output.contains("atlassian"), "output:\n{output}");
}

#[test]
fn test_quoted_card_text() {
    let input = "kanban\n  todo[Todo]\n    t1[\"Quoted [text] here\"]\n";
    let output = render(input).unwrap();
    assert!(output.contains("Quoted [text] here"), "output:\n{output}");
}

#[test]
fn test_ascii_mode_is_pure_ascii() {
    let output = render_ascii(FULL_EXAMPLE);
    assert!(output.is_ascii(), "non-ascii char in:\n{output}");
    assert!(output.contains("Todo"));
}

#[test]
fn test_unicode_mode_uses_box_drawing() {
    let output = render("kanban\n  todo[Todo]\n    t1[Task]\n").unwrap();
    assert!(
        output.contains('─') || output.contains('│'),
        "expected unicode box drawing in:\n{output}"
    );
}

#[test]
fn test_columns_side_by_side() {
    let input = "kanban\n  a[Alpha]\n    t1[one]\n  b[Beta]\n    t2[two]\n";
    let output = render(input).unwrap();
    // Both column titles should appear on the same line
    let has_side_by_side = output
        .lines()
        .any(|l| l.contains("Alpha") && l.contains("Beta"));
    assert!(has_side_by_side, "columns not side by side:\n{output}");
}

#[test]
fn test_detection_dispatches_to_kanban() {
    let orchestrator = Orchestrator::all_plugins(RenderConfig::default());
    let detected = orchestrator
        .detect_diagram_type("kanban\n  todo[Todo]\n")
        .unwrap();
    assert_eq!(detected, "kanban");
}
