//! Integration tests for the timeline diagram plugin
//!
//! Uses real examples from the mermaid documentation
//! (mermaid/packages/mermaid/src/docs/syntax/timeline.md).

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

const SOCIAL_MEDIA: &str = "timeline
    title History of Social Media Platform
    2002 : LinkedIn
    2004 : Facebook
         : Google
    2005 : YouTube
    2006 : Twitter
";

#[test]
fn test_basic_timeline_renders_periods_and_events() {
    let output = render(SOCIAL_MEDIA).unwrap();
    for text in ["2002", "2004", "2005", "2006"] {
        assert!(output.contains(text), "missing period {text} in:\n{output}");
    }
    for text in ["LinkedIn", "Facebook", "Google", "YouTube", "Twitter"] {
        assert!(output.contains(text), "missing event {text} in:\n{output}");
    }
}

#[test]
fn test_title_is_rendered() {
    let output = render(SOCIAL_MEDIA).unwrap();
    assert!(
        output.contains("History of Social Media Platform"),
        "missing title in:\n{output}"
    );
}

#[test]
fn test_continuation_line_appends_event_to_previous_period() {
    // "Google" is on a continuation line under 2004: it must appear
    // below Facebook (later line) rather than becoming its own period.
    let output = render(SOCIAL_MEDIA).unwrap();
    let facebook_line = output
        .lines()
        .position(|l| l.contains("Facebook"))
        .expect("Facebook not rendered");
    let google_line = output
        .lines()
        .position(|l| l.contains("Google"))
        .expect("Google not rendered");
    assert!(
        google_line > facebook_line,
        "Google should stack below Facebook:\n{output}"
    );
}

#[test]
fn test_multiple_events_on_one_line() {
    let input = "timeline
    title History of Social Media Platform
    2002 : LinkedIn
    2004 : Facebook : Google
    2005 : YouTube
    2006 : Twitter
";
    let output = render(input).unwrap();
    assert!(output.contains("Facebook"), "output:\n{output}");
    assert!(output.contains("Google"), "output:\n{output}");
}

#[test]
fn test_sections_are_rendered() {
    let input = "timeline
    title Timeline of Industrial Revolution
    section 17th-20th century
        Industry 1.0 : Machinery, Water power, Steam <br>power
        Industry 2.0 : Electricity, Internal combustion engine, Mass production
        Industry 3.0 : Electronics, Computers, Automation
    section 21st century
        Industry 4.0 : Internet, Robotics, Internet of Things
        Industry 5.0 : Artificial intelligence, Big data, 3D printing
";
    let output = render(input).unwrap();
    assert!(output.contains("17th-20th century"), "output:\n{output}");
    assert!(output.contains("21st century"), "output:\n{output}");
    assert!(output.contains("Industry 1.0"), "output:\n{output}");
    assert!(output.contains("Industry 5.0"), "output:\n{output}");
    assert!(output.contains("Machinery"), "output:\n{output}");
}

#[test]
fn test_br_forces_line_break() {
    let input = "timeline
    2000 : Steam <br>power
";
    let output = render(input).unwrap();
    // "Steam" and "power" must be on different lines
    let steam_line = output
        .lines()
        .position(|l| l.contains("Steam"))
        .expect("Steam not rendered");
    let power_line = output
        .lines()
        .position(|l| l.contains("power"))
        .expect("power not rendered");
    assert!(power_line > steam_line, "<br> should break line:\n{output}");
}

#[test]
fn test_long_text_wraps() {
    let input = "timeline
        section Stone Age
          7600 BC : Britain's oldest known house was built in Orkney, Scotland
          6000 BC : Sea levels rise and Britain becomes an island.<br> The people who live here are hunter-gatherers.
";
    let output = render(input).unwrap();
    assert!(output.contains("7600 BC"), "output:\n{output}");
    assert!(output.contains("Orkney"), "output:\n{output}");
    // No rendered line should exceed a sane width even with long text
    let max_width = output.lines().map(|l| l.chars().count()).max().unwrap();
    assert!(max_width <= 120, "line too wide ({max_width}):\n{output}");
}

#[test]
fn test_band_wrapping_for_many_periods() {
    let mut input = String::from("timeline\n");
    for year in 2000..2020 {
        input.push_str(&format!("    {year} : event {year}\n"));
    }
    let output = render(&input).unwrap();
    for year in [2000, 2010, 2019] {
        assert!(output.contains(&year.to_string()), "missing {year}");
    }
    let max_width = output.lines().map(|l| l.chars().count()).max().unwrap();
    assert!(
        max_width <= 120,
        "band wrapping failed, line width {max_width}:\n{output}"
    );
}

#[test]
fn test_comments_blank_lines_and_crlf_tolerated() {
    let input = "timeline\r\n%% a comment\r\n\r\n    title Test\r\n    2002 : LinkedIn\r\n";
    let output = render(input).unwrap();
    assert!(output.contains("2002"), "output:\n{output}");
    assert!(output.contains("LinkedIn"), "output:\n{output}");
    assert!(!output.contains("a comment"), "output:\n{output}");
}

#[test]
fn test_frontmatter_tolerated() {
    let input = "---\ntitle: Frontmatter title\nconfig:\n  theme: base\n---\ntimeline\n    2002 : LinkedIn\n";
    let output = render(input).unwrap();
    assert!(output.contains("2002"), "output:\n{output}");
    assert!(output.contains("LinkedIn"), "output:\n{output}");
    assert!(!output.contains("theme"), "output:\n{output}");
}

#[test]
fn test_acc_title_and_descr_ignored() {
    let input = "timeline
    accTitle: my accessible title
    accDescr: my accessible description
    accDescr {
        multiline
        description
    }
    2002 : LinkedIn
";
    let output = render(input).unwrap();
    assert!(output.contains("LinkedIn"), "output:\n{output}");
    assert!(!output.contains("accessible"), "output:\n{output}");
    assert!(!output.contains("multiline"), "output:\n{output}");
}

#[test]
fn test_ascii_mode_is_pure_ascii() {
    let output = render_ascii(SOCIAL_MEDIA);
    assert!(output.is_ascii(), "non-ascii char in:\n{output}");
    assert!(output.contains("2002"));
    assert!(output.contains("LinkedIn"));
}

#[test]
fn test_unicode_mode_uses_box_drawing() {
    let output = render(SOCIAL_MEDIA).unwrap();
    assert!(
        output.contains('─') || output.contains('│'),
        "expected unicode box drawing in:\n{output}"
    );
}

#[test]
fn test_mermaidchart_2023_example() {
    let input = "timeline
        title MermaidChart 2023 Timeline
        section 2023 Q1 <br> Release Personal Tier
          Bullet 1 : sub-point 1a : sub-point 1b
               : sub-point 1c
          Bullet 2 : sub-point 2a : sub-point 2b
        section 2023 Q2 <br> Release XYZ Tier
          Bullet 3 : sub-point <br> 3a : sub-point 3b
               : sub-point 3c
          Bullet 4 : sub-point 4a : sub-point 4b
";
    let output = render(input).unwrap();
    for text in ["Bullet 1", "Bullet 2", "Bullet 3", "Bullet 4"] {
        assert!(output.contains(text), "missing {text} in:\n{output}");
    }
    assert!(output.contains("sub-point 1c"), "output:\n{output}");
    assert!(output.contains("sub-point 4b"), "output:\n{output}");
}

#[test]
fn test_colon_without_space_is_literal() {
    // A colon not followed by whitespace stays inside the text
    let input = "timeline\n    10:30 : coffee break\n";
    let output = render(input).unwrap();
    assert!(output.contains("10:30"), "output:\n{output}");
    assert!(output.contains("coffee break"), "output:\n{output}");
}

#[test]
fn test_period_without_events() {
    let input = "timeline\n    2002\n    2003 : something\n";
    let output = render(input).unwrap();
    assert!(output.contains("2002"), "output:\n{output}");
    assert!(output.contains("something"), "output:\n{output}");
}

#[test]
fn test_detection_dispatches_to_timeline() {
    let orchestrator = Orchestrator::all_plugins(RenderConfig::default());
    let detected = orchestrator.detect_diagram_type(SOCIAL_MEDIA).unwrap();
    assert_eq!(detected, "timeline");
}

#[test]
fn a_tag_that_starts_with_br_stays_in_the_text() {
    let output = figurehead::render("timeline\n    2020 : see <broken> tag").unwrap();
    assert!(output.contains("see <broken> tag"), "{output}");
}
