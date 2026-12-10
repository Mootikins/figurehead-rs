//! Tests for `RenderConfig::max_width` width capping across plugins.

use figurehead::core::RenderConfig;
use figurehead::plugins::Orchestrator;

fn max_line_width(output: &str) -> usize {
    output.lines().map(|l| l.chars().count()).max().unwrap_or(0)
}

fn render_with_width(input: &str, max_width: Option<usize>) -> String {
    let config = RenderConfig::default().with_max_width(max_width);
    Orchestrator::all_plugins(config).process(input).unwrap()
}

#[test]
fn flowchart_lr_flips_to_td_when_wider_than_max_width() {
    let input = "flowchart LR\n  A[Start Process] --> B[Validate Input] --> C[Transform Data] --> D[Persist Output] --> E[Done]\n";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(50));

    assert!(
        max_line_width(&wide) > 50,
        "expected uncapped LR flowchart to exceed 50 cols, got {}",
        max_line_width(&wide)
    );
    assert!(
        max_line_width(&narrow) < max_line_width(&wide),
        "expected capped flowchart ({}) to be narrower than uncapped ({})",
        max_line_width(&narrow),
        max_line_width(&wide)
    );
    assert!(
        max_line_width(&narrow) <= 50,
        "expected capped flowchart to fit in 50 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
}

#[test]
fn flowchart_wraps_long_labels_tighter_under_narrow_max_width() {
    let input = "flowchart TD\n  A[This is a fairly long node label that should wrap earlier]\n";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(45));

    assert!(
        max_line_width(&narrow) < max_line_width(&wide),
        "expected narrow width ({}) < default width ({})",
        max_line_width(&narrow),
        max_line_width(&wide)
    );
}

#[test]
fn gantt_respects_max_width() {
    let input = "\
gantt
    title Project Schedule
    dateFormat YYYY-MM-DD
    section Work
    Task Alpha :a1, 2024-01-01, 30d
    Task Beta  :after a1, 30d
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(60));

    assert!(
        max_line_width(&narrow) <= 60,
        "expected gantt to fit within 60 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
    assert!(max_line_width(&narrow) < max_line_width(&wide));
}

#[test]
fn kanban_wraps_columns_under_max_width() {
    let input = "\
kanban
  todo[Todo]
    t1[Write docs]
  doing[In Progress]
    t2[Implement feature]
  review[Review]
    t3[Check tests]
  done[Done]
    t4[Ship it]
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(50));

    assert!(
        max_line_width(&narrow) <= 50,
        "expected kanban to fit within 50 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
    assert!(max_line_width(&narrow) < max_line_width(&wide));
    assert!(narrow.lines().count() > wide.lines().count());
}

#[test]
fn c4_wraps_rows_under_max_width() {
    let input = "\
C4Context
    Person(a, \"User A\", \"First user\")
    Person(b, \"User B\", \"Second user\")
    Person(c, \"User C\", \"Third user\")
    Person(d, \"User D\", \"Fourth user\")
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(60));

    assert!(
        max_line_width(&narrow) <= 60,
        "expected C4 to fit within 60 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
    assert!(max_line_width(&narrow) < max_line_width(&wide));
    assert!(narrow.lines().count() > wide.lines().count());
}

#[test]
fn state_lr_flips_to_td_under_max_width() {
    let input = "\
stateDiagram-v2
    direction LR
    Idle --> Connecting
    Connecting --> Authenticating
    Authenticating --> Connected
    Connected --> Disconnecting
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(45));

    assert!(max_line_width(&wide) > 45);
    assert!(
        max_line_width(&narrow) <= 45,
        "expected state diagram to fit in 45 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
}

#[test]
fn class_lr_flips_to_td_under_max_width() {
    let input = "\
classDiagram
    direction LR
    Controller --> Service
    Service --> Repository
    Repository --> Database
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(45));

    assert!(max_line_width(&wide) > 45);
    assert!(
        max_line_width(&narrow) <= 45,
        "expected class diagram to fit in 45 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
}

#[test]
fn er_lr_flips_to_td_under_max_width() {
    let input = "\
erDiagram
    direction LR
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE_ITEM : contains
    LINE_ITEM }o--|| PRODUCT : references
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(50));

    assert!(max_line_width(&wide) > 50);
    assert!(
        max_line_width(&narrow) < max_line_width(&wide),
        "expected ER diagram ({}) to be narrower than uncapped ({})",
        max_line_width(&narrow),
        max_line_width(&wide)
    );
}

#[test]
fn requirement_lr_flips_to_td_under_max_width() {
    let input = "\
requirementDiagram
    direction LR
    requirement req1 {
        id: 1
        text: First requirement
        risk: low
        verifymethod: test
    }
    requirement req2 {
        id: 2
        text: Second requirement
        risk: low
        verifymethod: test
    }
    element el1 {
        type: service
    }
    el1 - satisfies -> req1
    req1 - derives -> req2
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(50));

    assert!(max_line_width(&wide) > 50);
    assert!(
        max_line_width(&narrow) < max_line_width(&wide),
        "expected requirement diagram ({}) to be narrower than uncapped ({})",
        max_line_width(&narrow),
        max_line_width(&wide)
    );
}

#[test]
fn sequence_wraps_long_messages_under_max_width() {
    let input = "\
sequenceDiagram
    Alice->>Bob: Send a very long request payload with many parameters and query options
    Bob-->>Alice: Return a detailed JSON response with metadata and status
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(50));

    assert!(max_line_width(&wide) > 60);
    assert!(
        max_line_width(&narrow) < max_line_width(&wide),
        "expected sequence diagram ({}) to be narrower than uncapped ({}):\n{narrow}",
        max_line_width(&narrow),
        max_line_width(&wide)
    );
}

#[test]
fn timeline_wraps_bands_under_max_width() {
    let input = "\
timeline
    title History
    2002 : LinkedIn
    2004 : Facebook
    2005 : YouTube
    2006 : Twitter
";
    let wide = render_with_width(input, None);
    let narrow = render_with_width(input, Some(45));

    assert!(
        max_line_width(&narrow) <= 45,
        "expected timeline to fit in 45 cols, got {}:\n{narrow}",
        max_line_width(&narrow)
    );
    assert!(max_line_width(&narrow) < max_line_width(&wide));
    assert!(narrow.lines().count() > wide.lines().count());
}

#[test]
fn compact_mode_uses_one_row_td_arrows_and_preserves_bidirectional_arrows() {
    let chain = "flowchart TD\n  A[Start] --> B[Middle] --> C[End]\n";
    let normal = Orchestrator::all_plugins(RenderConfig::default())
        .process(chain)
        .unwrap();
    let compact = Orchestrator::all_plugins(RenderConfig::default().with_compact(true))
        .process(chain)
        .unwrap();

    // 3 boxes (9 rows) + 2 one-row arrows (2 rows) = 11 lines
    assert_eq!(
        compact.lines().count(),
        11,
        "expected 11 lines in compact mode, got {}:\n{compact}",
        compact.lines().count()
    );
    assert!(compact.lines().count() < normal.lines().count());

    // Bidirectional arrows need 2 cells (start + end marks) so compact mode keeps them sound
    let bidir = "flowchart TD\n  A[Alpha] <--> B[Beta]\n";
    let bidir_out = Orchestrator::all_plugins(RenderConfig::default().with_compact(true))
        .process(bidir)
        .unwrap();
    assert!(bidir_out.contains("Alpha") && bidir_out.contains("Beta"));
}
