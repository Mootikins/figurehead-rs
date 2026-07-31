//! Integration tests for the quadrant chart plugin
//!
//! Uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/quadrantChart.md).

use figurehead::core::{CharacterSet, RenderConfig};
use figurehead::plugins::orchestrator::Orchestrator;

/// Render through the full orchestrator pipeline with a given character set
fn render_with(input: &str, style: CharacterSet) -> anyhow::Result<String> {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    let orchestrator = Orchestrator::all_plugins(config);
    orchestrator.process(input)
}

fn render_unicode(input: &str) -> String {
    render_with(input, CharacterSet::Unicode).expect("render should succeed")
}

fn render_ascii(input: &str) -> String {
    render_with(input, CharacterSet::Ascii).expect("render should succeed")
}

/// Find the (col, row) coordinates of every occurrence of `c` in the output
fn find_char(output: &str, c: char) -> Vec<(usize, usize)> {
    let mut coords = Vec::new();
    for (row, line) in output.lines().enumerate() {
        for (col, ch) in line.chars().enumerate() {
            if ch == c {
                coords.push((col, row));
            }
        }
    }
    coords
}

/// Find the (col, row) of the start of the first occurrence of `text`
fn find_text(output: &str, text: &str) -> Option<(usize, usize)> {
    for (row, line) in output.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let needle: Vec<char> = text.chars().collect();
        if needle.is_empty() || chars.len() < needle.len() {
            continue;
        }
        for col in 0..=(chars.len() - needle.len()) {
            if chars[col..col + needle.len()] == needle[..] {
                return Some((col, row));
            }
        }
    }
    None
}

const CAMPAIGN_EXAMPLE: &str = "quadrantChart
    title Reach and engagement of campaigns
    x-axis Low Reach --> High Reach
    y-axis Low Engagement --> High Engagement
    quadrant-1 We should expand
    quadrant-2 Need to promote
    quadrant-3 Re-evaluate
    quadrant-4 May be improved
    Campaign A: [0.3, 0.6]
    Campaign B: [0.45, 0.23]
    Campaign C: [0.57, 0.69]
    Campaign D: [0.78, 0.34]
    Campaign E: [0.40, 0.34]
    Campaign F: [0.35, 0.78]";

#[test]
fn doc_example_renders_all_elements() {
    let output = render_unicode(CAMPAIGN_EXAMPLE);

    // Title
    assert!(output.contains("Reach and engagement of campaigns"));
    // Axis labels
    assert!(output.contains("Low Reach"));
    assert!(output.contains("High Reach"));
    assert!(output.contains("Low Engagement"));
    assert!(output.contains("High Engagement"));
    // Quadrant labels
    assert!(output.contains("We should expand"));
    assert!(output.contains("Need to promote"));
    assert!(output.contains("Re-evaluate"));
    assert!(output.contains("May be improved"));
    // All six points with unicode markers
    for name in [
        "Campaign A",
        "Campaign B",
        "Campaign C",
        "Campaign D",
        "Campaign E",
        "Campaign F",
    ] {
        assert!(
            output.contains(name),
            "missing point name {name} in:\n{output}"
        );
    }
    assert_eq!(
        find_char(&output, '●').len(),
        6,
        "expected 6 point markers:\n{output}"
    );
    // Box drawing frame with center cross
    assert!(output.contains('┌'));
    assert!(output.contains('┼'));
    assert!(output.contains('┘'));
}

#[test]
fn doc_example_ascii_style() {
    let output = render_ascii(CAMPAIGN_EXAMPLE);

    assert_eq!(
        find_char(&output, '*').len(),
        6,
        "expected 6 ascii markers:\n{output}"
    );
    assert!(output.contains('+'));
    assert!(output.contains('-'));
    assert!(output.contains('|'));
    // No unicode drawing characters in ascii mode
    for c in ['●', '┌', '┼', '─', '│'] {
        assert!(
            !output.contains(c),
            "unexpected unicode char {c} in ascii output:\n{output}"
        );
    }
}

#[test]
fn point_positions_map_to_quadrants() {
    let input = "quadrantChart
    Low Point: [0.1, 0.1]
    High Point: [0.9, 0.9]";
    let output = render_unicode(input);

    let markers = find_char(&output, '●');
    assert_eq!(markers.len(), 2, "expected 2 markers:\n{output}");
    let cross = find_char(&output, '┼');
    assert_eq!(cross.len(), 1, "expected one center cross:\n{output}");
    let (cx, cy) = cross[0];

    // High Point (0.9, 0.9) is top-right: right of and above the center cross
    // Low Point (0.1, 0.1) is bottom-left: left of and below the center cross
    let high = markers.iter().find(|(x, y)| *x > cx && *y < cy);
    let low = markers.iter().find(|(x, y)| *x < cx && *y > cy);
    assert!(high.is_some(), "no marker in top-right quadrant:\n{output}");
    assert!(
        low.is_some(),
        "no marker in bottom-left quadrant:\n{output}"
    );
}

#[test]
fn quadrant_labels_map_to_correct_quadrants() {
    let input = "quadrantChart
    quadrant-1 One
    quadrant-2 Two
    quadrant-3 Three
    quadrant-4 Four";
    let output = render_unicode(input);

    let cross = find_char(&output, '┼');
    assert_eq!(cross.len(), 1);
    let (cx, cy) = cross[0];

    let one = find_text(&output, "One").expect("quadrant-1 text");
    let two = find_text(&output, "Two").expect("quadrant-2 text");
    let three = find_text(&output, "Three").expect("quadrant-3 text");
    let four = find_text(&output, "Four").expect("quadrant-4 text");

    // 1 = top right, 2 = top left, 3 = bottom left, 4 = bottom right
    assert!(
        one.0 > cx && one.1 < cy,
        "quadrant-1 not top-right:\n{output}"
    );
    assert!(
        two.0 < cx && two.1 < cy,
        "quadrant-2 not top-left:\n{output}"
    );
    assert!(
        three.0 < cx && three.1 > cy,
        "quadrant-3 not bottom-left:\n{output}"
    );
    assert!(
        four.0 > cx && four.1 > cy,
        "quadrant-4 not bottom-right:\n{output}"
    );
}

#[test]
fn x_axis_left_only() {
    let input = "quadrantChart
    x-axis Urgent";
    let output = render_unicode(input);
    assert!(output.contains("Urgent"));
}

#[test]
fn y_axis_bottom_only() {
    let input = "quadrantChart
    y-axis Not Important";
    let output = render_unicode(input);
    assert!(output.contains("Not Important"));
}

#[test]
fn axis_labels_with_quotes() {
    // From the docs config/theme example (frontmatter stripped)
    let input = "quadrantChart
  x-axis Urgent --> Not Urgent
  y-axis Not Important --> \"Important ❤\"
  quadrant-1 Plan
  quadrant-2 Do
  quadrant-3 Delegate
  quadrant-4 Delete";
    let output = render_unicode(input);
    assert!(output.contains("Urgent"));
    assert!(output.contains("Not Urgent"));
    assert!(output.contains("Important ❤"));
    // Quotes are stripped from rendered labels
    assert!(!output.contains('"'));
    for label in ["Plan", "Do", "Delegate", "Delete"] {
        assert!(output.contains(label));
    }
}

#[test]
fn styling_example_is_parsed_and_ignored() {
    // Point styling example from the docs: direct styles, classes, classDef
    let input = "quadrantChart
  title Reach and engagement of campaigns
  x-axis Low Reach --> High Reach
  y-axis Low Engagement --> High Engagement
  quadrant-1 We should expand
  quadrant-2 Need to promote
  quadrant-3 Re-evaluate
  quadrant-4 May be improved
  Campaign A: [0.9, 0.0] radius: 12
  Campaign B:::class1: [0.8, 0.1] color: #ff3300, radius: 10
  Campaign C: [0.7, 0.2] radius: 25, color: #00ff33, stroke-color: #10f0f0
  Campaign D: [0.6, 0.3] radius: 15, stroke-color: #00ff0f, stroke-width: 5px ,color: #ff33f0
  Campaign E:::class2: [0.5, 0.4]
  Campaign F:::class3: [0.4, 0.5] color: #0000ff
  classDef class1 color: #109060
  classDef class2 color: #908342, radius : 10, stroke-color: #310085, stroke-width: 10px
  classDef class3 color: #f00fff, radius : 10";
    let output = render_unicode(input);

    for name in [
        "Campaign A",
        "Campaign B",
        "Campaign C",
        "Campaign D",
        "Campaign E",
        "Campaign F",
    ] {
        assert!(output.contains(name), "missing {name}:\n{output}");
    }
    assert_eq!(find_char(&output, '●').len(), 6);
    // Styling metadata never leaks into the output
    assert!(!output.contains("classDef"));
    assert!(!output.contains("class1"));
    assert!(!output.contains("radius"));
    assert!(!output.contains("#ff3300"));
    assert!(!output.contains(":::"));
}

#[test]
fn title_only_chart() {
    let input = "quadrantChart
    title This is a sample example";
    let output = render_unicode(input);
    assert!(output.contains("This is a sample example"));
    assert!(output.contains('┼'));
}

#[test]
fn empty_chart_renders_grid() {
    let output = render_unicode("quadrantChart");
    assert!(output.contains('┼'));
    assert!(output.contains('┌'));
}

#[test]
fn tolerates_comments_blank_lines_and_crlf() {
    let input = "quadrantChart\r\n\
        %% a comment line\r\n\
        \r\n\
        title Hello\r\n\
        %% another comment\r\n\
        A: [0.5, 0.5]\r\n";
    let output = render_unicode(input);
    assert!(output.contains("Hello"));
    assert!(output.contains('●'));
    assert!(!output.contains("comment"));
}

#[test]
fn tolerates_leading_indentation() {
    let input = "quadrantChart\n\t\ttitle Indented\n\t\tB: [0.2, 0.8]";
    let output = render_unicode(input);
    assert!(output.contains("Indented"));
    assert!(output.contains('B'));
}

#[test]
fn point_out_of_range_is_an_error() {
    let input = "quadrantChart
    Bad: [1.5, 0.5]";
    let result = render_with(input, CharacterSet::Unicode);
    assert!(result.is_err(), "expected error for out-of-range point");
}

#[test]
fn boundary_points_render() {
    let input = "quadrantChart
    Origin: [0, 0]
    Corner: [1, 1]";
    let output = render_unicode(input);
    assert!(output.contains("Origin"));
    assert!(output.contains("Corner"));
    assert_eq!(find_char(&output, '●').len(), 2);
}

#[test]
fn quoted_point_names() {
    let input = "quadrantChart
    \"Point: with colon\": [0.5, 0.5]";
    let output = render_unicode(input);
    assert!(output.contains("Point: with colon"));
}

#[test]
fn colliding_point_labels_are_nudged() {
    // Two points on the same cell-row: both names must survive intact
    let input = "quadrantChart
    Alpha: [0.30, 0.60]
    Beta: [0.32, 0.60]
    Gamma: [0.34, 0.61]";
    let output = render_unicode(input);
    for name in ["Alpha", "Beta", "Gamma"] {
        assert!(
            output.contains(name),
            "missing label {name} after nudging:\n{output}"
        );
    }
}

#[test]
fn acc_title_and_descr_are_ignored() {
    let input = "quadrantChart
    accTitle: An accessibility title
    accDescr: An accessibility description
    title Real Title
    P: [0.5, 0.5]";
    let output = render_unicode(input);
    assert!(output.contains("Real Title"));
    assert!(!output.contains("accessibility"));
}

#[test]
fn detection_confidence() {
    let orchestrator = Orchestrator::with_all_plugins();
    let detected = orchestrator.detect_diagram_type(CAMPAIGN_EXAMPLE).unwrap();
    assert_eq!(detected, "quadrant");
}

#[test]
fn axis_labels_positioned_on_edges() {
    let output = render_unicode(CAMPAIGN_EXAMPLE);
    let lines: Vec<&str> = output.lines().collect();

    // x-axis labels appear on the last line, below the chart body
    let last = lines.last().unwrap();
    assert!(
        last.contains("Low Reach") && last.contains("High Reach"),
        "x-axis labels should be on the bottom line:\n{output}"
    );

    // y-axis labels are in the left gutter, left of the chart border
    let (top_col, top_row) = find_text(&output, "High Engagement").unwrap();
    let (bot_col, bot_row) = find_text(&output, "Low Engagement").unwrap();
    assert!(top_row < bot_row, "top y label above bottom y label");
    let border_col = find_char(&output, '┌')[0].0;
    assert!(top_col <= border_col && bot_col <= border_col);
}
