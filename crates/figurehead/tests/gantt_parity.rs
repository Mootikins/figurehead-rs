//! Integration tests for mermaid gantt parity
//!
//! Examples taken from mermaid docs (packages/mermaid/src/docs/syntax/gantt.md)
//! and the upstream jison grammar / ganttDb semantics.

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::gantt::{GanttParser, GanttPipeline};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn render(input: &str) -> String {
    GanttPipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .expect("gantt should render")
}

fn render_ascii(input: &str) -> String {
    let config = RenderConfig {
        style: CharacterSet::Ascii,
        ..Default::default()
    };
    GanttPipeline
        .render(input, &config, &mut Diagnostics::default())
        .expect("gantt should render in ascii")
}

/// First example in the gantt docs
const INTRO_EXAMPLE: &str = "gantt
    title A Gantt Diagram
    dateFormat YYYY-MM-DD
    section Section
        A task          :a1, 2014-01-01, 30d
        Another task    :after a1, 20d
    section Another
        Task in Another :2014-01-12, 12d
        another task    :24d
";

/// The large \"Syntax\" example from the gantt docs
const SYNTAX_EXAMPLE: &str = "gantt
    dateFormat  YYYY-MM-DD
    title       Adding GANTT diagram functionality to mermaid
    excludes    weekends
    %% (`excludes` accepts specific dates in YYYY-MM-DD format, days of the week (\"sunday\") or \"weekends\", but not the word \"weekdays\".)

    section A section
    Completed task            :done,    des1, 2014-01-06,2014-01-08
    Active task               :active,  des2, 2014-01-09, 3d
    Future task               :         des3, after des2, 5d
    Future task2              :         des4, after des3, 5d

    section Critical tasks
    Completed task in the critical line :crit, done, 2014-01-06,24h
    Implement parser and jison          :crit, done, after des1, 2d
    Create tests for parser             :crit, active, 3d
    Future task in critical line        :crit, 5d
    Create tests for renderer           :2d
    Add to mermaid                      :until isadded
    Functionality added                 :milestone, isadded, 2014-01-25, 0d

    section Documentation
    Describe gantt syntax               :active, a1, after des1, 3d
    Add gantt diagram to demo page      :after a1  , 20h
    Add another diagram to demo page    :doc1, after a1  , 48h

    section Last section
    Describe gantt syntax               :after doc1, 3d
    Add gantt diagram to demo page      :20h
    Add another diagram to demo page    :48h
";

/// Multi-id `after`/`until` example from the gantt docs
const FRUIT_EXAMPLE: &str = "gantt
    apple :a, 2017-07-20, 1w
    banana :crit, b, 2017-07-23, 1d
    cherry :active, c, after b a, 1d
    kiwi   :d, 2017-07-20, until b c
";

#[test]
fn doc_intro_example_renders() {
    let out = render(INTRO_EXAMPLE);
    assert!(out.contains("A Gantt Diagram"), "missing title:\n{out}");
    assert!(out.contains("Section"), "missing section header:\n{out}");
    assert!(out.contains("Another"), "missing section header:\n{out}");
    for task in ["A task", "Another task", "Task in Another", "another task"] {
        assert!(out.contains(task), "missing task {task}:\n{out}");
    }
    assert!(out.contains('░'), "missing task bars:\n{out}");
    assert!(out.contains("2014-01-01"), "missing date scale:\n{out}");
}

#[test]
fn doc_syntax_example_renders() {
    let out = render(SYNTAX_EXAMPLE);
    assert!(out.contains("Adding GANTT diagram functionality to mermaid"));
    for section in [
        "A section",
        "Critical tasks",
        "Documentation",
        "Last section",
    ] {
        assert!(out.contains(section), "missing section {section}:\n{out}");
    }
    assert!(out.contains('█'), "missing done bars:\n{out}");
    assert!(out.contains('▓'), "missing active bars:\n{out}");
    assert!(out.contains('░'), "missing future bars:\n{out}");
    assert!(out.contains('◆'), "missing milestone:\n{out}");
    assert!(out.contains('!'), "missing crit markers:\n{out}");
    assert!(out.contains('·'), "missing weekend shading:\n{out}");
}

#[test]
fn doc_syntax_example_stays_within_width() {
    let out = render(SYNTAX_EXAMPLE);
    for line in out.lines() {
        let width = line.chars().count();
        assert!(width <= 120, "line too wide ({width}): {line}");
    }
}

#[test]
fn doc_fruit_example_renders() {
    let out = render(FRUIT_EXAMPLE);
    for task in ["apple", "banana", "cherry", "kiwi"] {
        assert!(out.contains(task), "missing task {task}:\n{out}");
    }
    assert!(out.contains("2017-07-20"), "missing date scale:\n{out}");
}

#[test]
fn ascii_renders_without_unicode() {
    let out = render_ascii(SYNTAX_EXAMPLE);
    assert!(out.is_ascii(), "ascii output contains unicode:\n{out}");
    assert!(out.contains('#'), "missing done bars:\n{out}");
    assert!(out.contains('='), "missing active bars:\n{out}");
    assert!(out.contains('*'), "missing milestone:\n{out}");
}

#[test]
fn doc_excludes_note_example() {
    // From the docs' \"A note to users\": excluded days extend the bar to
    // the right rather than creating a gap inside the task.
    let out = render(
        "gantt
    dateFormat YYYY-MM-DD
    excludes weekends
    section Section
        A task :a1, 2024-01-04, 3d
",
    );
    assert!(out.contains('░'), "missing bar:\n{out}");
    assert!(out.contains('·'), "missing excluded-day shading:\n{out}");
}

#[test]
fn compact_and_unicode_math_styles_render() {
    // Every CharacterSet value must produce output
    for style in [
        CharacterSet::Ascii,
        CharacterSet::Unicode,
        CharacterSet::UnicodeMath,
        CharacterSet::Compact,
    ] {
        let config = RenderConfig {
            style,
            ..Default::default()
        };
        let out = GanttPipeline
            .render(INTRO_EXAMPLE, &config, &mut Diagnostics::default())
            .expect("all styles should render");
        assert!(out.contains("A task"), "style {style} broke output");
    }
}

#[test]
fn dd_mm_yyyy_dateformat_renders() {
    let out = render(
        "gantt
    dateFormat DD-MM-YYYY
    title In DD-MM-YYYY
    task one :06-01-2014, 3d
    task two :3d
",
    );
    assert!(
        out.contains("2014-01-06"),
        "date scale uses ISO labels:\n{out}"
    );
}

#[test]
fn hour_scale_example_renders() {
    // Short spans get sub-day granularity with HH:mm ticks
    let out = render(
        "gantt
    dateFormat YYYY-MM-DD
    prep :2024-03-01, 6h
    run  :12h
    wrap :6h
",
    );
    assert!(out.contains("2024-03-01"), "missing first tick:\n{out}");
    assert!(out.contains(':'), "missing hour ticks:\n{out}");
}

#[test]
fn tolerated_directives_do_not_break() {
    // axisFormat / tickInterval / todayMarker / weekday / click / accTitle
    // are terminal-meaningless: parsed and ignored
    let out = render(
        "gantt
    dateFormat YYYY-MM-DD
    axisFormat %d/%m
    tickInterval 1week
    weekday monday
    todayMarker stroke-width:5px,stroke:#0f0,opacity:0.5
    accTitle: Accessible title
    accDescr: Accessible description
    section One
    a task :a1, 2014-01-01, 3d
    click a1 href \"https://example.com\"
",
    );
    assert!(out.contains("a task"));
}

#[test]
fn vert_example_renders_marker_line() {
    let out = render(
        "gantt
    dateFormat YYYY-MM-DD
    section Section
        A task :a1, 2014-01-01, 10d
        Release :vert, 2014-01-05, 0d
        Another task :a2, 2014-01-03, 6d
",
    );
    let marker_rows = out.lines().filter(|l| l.contains('│')).count();
    assert!(marker_rows >= 3, "vert marker should cross rows:\n{out}");
}

#[test]
fn milestone_doc_example() {
    let out = render(
        "gantt
    dateFormat HH:mm
    axisFormat %H:%M
    Initial milestone : milestone, m1, 17:49, 2m
    Task A : 10m
    Task B : m2, after m1, 5m
    Final milestone : milestone, m2, 18:08, 4m
",
    );
    assert!(out.contains('◆'), "missing milestones:\n{out}");
}

#[test]
fn pipeline_detects_gantt() {
    assert!(GanttPipeline.confidence(INTRO_EXAMPLE) > 0.5);
    assert_eq!(GanttPipeline.confidence("flowchart LR\n A-->B"), 0.0);
}

/// Returns the error. The time limit stops a broken check from blocking CI.
fn schedule_error(statements: &str) -> String {
    let input = format!("gantt\ndateFormat YYYY-MM-DD\n{statements}\n");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let error = GanttParser::new().parse(&input).unwrap_err();
        sender.send(error.to_string())
    });
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the parser must return an error in 10 seconds")
}

const ALL_WEEKDAYS: &str = "excludes monday,tuesday,wednesday,thursday,friday,saturday,sunday";

#[test]
fn task_over_100_years_with_excludes_is_an_error() {
    for (directives, duration) in [
        (ALL_WEEKDAYS, "5d"),
        (
            "excludes weekends monday tuesday wednesday thursday friday",
            "5d",
        ),
        // Too few included days for the duration
        (&format!("{ALL_WEEKDAYS}\nincludes 2026-02-03"), "5d"),
        ("excludes weekends", "200y"),
    ] {
        let err = schedule_error(&format!("{directives}\nT: 2026-02-01, {duration}"));
        assert!(err.contains("`T` is longer than 100 years"), "{err}");
    }
}

#[test]
fn duration_that_ends_too_late_is_an_error() {
    for excludes in ["", "excludes weekends\n"] {
        for unit in ["ms", "s", "m", "h", "d", "w", "M", "y"] {
            let err = schedule_error(&format!(
                "{excludes}T: 2026-02-01, 99999999999999999999{unit}"
            ));
            assert!(err.contains("`T` ends too late"), "{unit}: {err}");
        }
    }
    let err = schedule_error("T: 2026-02-01, 1000000000000000.5y");
    assert!(err.contains("`T` ends too late"), "{err}");
    let err = schedule_error("T: 2026-02-01, 60000000d\nU: 60000000d");
    assert!(err.contains("`U` ends too late"), "{err}");
}

#[test]
fn enough_included_days_override_full_exclusion() {
    let db = GanttParser::new()
        .parse(&format!(
            "gantt\ndateFormat YYYY-MM-DD\n{ALL_WEEKDAYS}\nincludes 2026-02-03 2026-02-05\nT: 2026-02-01, 2d\n"
        ))
        .unwrap();
    let task = &db.tasks[0];
    assert_eq!((task.end_minutes - task.start_minutes) / (24 * 60), 4);
}

#[test]
fn decades_long_task_with_excludes_is_accepted() {
    render("gantt\ndateFormat YYYY-MM-DD\nexcludes weekends\nT: 2026-02-01, 50y\n");
}
