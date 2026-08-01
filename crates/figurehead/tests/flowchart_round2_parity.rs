//! Round-2 mermaid parity integration tests for the flowchart plugin.
//!
//! Covers edge-label/arrowhead collision fixes, nested subgraphs, edges to
//! subgraph ids, and per-subgraph direction. Examples are taken from (or
//! closely modeled on) the mermaid.js flowchart docs
//! (`packages/mermaid/src/docs/syntax/flowchart.md`).

use figurehead::core::{Parser, Renderer};
use figurehead::plugins::flowchart::{FlowchartDatabase, FlowchartParser, FlowchartRenderer};

fn render_flow(input: &str) -> String {
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser
        .parse(input, &mut db)
        .unwrap_or_else(|e| panic!("parse failed for input:\n{}\nerror: {}", input, e));
    FlowchartRenderer::new().render(&db).unwrap()
}

// =========================================================================
// Task 1: edge labels and arrowheads must not collide with node boxes
// =========================================================================

const COLLISION_INPUT: &str = "flowchart LR\n  start-node([Begin]) --> A[\"Quoted (label)\"] & B{Choice}\n  B <--> C[(DB)]\n  A -- inline text --> D\n";

#[test]
fn lr_edge_arrowhead_does_not_collide_with_node_box() {
    let output = render_flow(COLLISION_INPUT);

    // The A -- inline text --> D edge used to stab D's left border with a
    // vertical arrowhead. In an LR layout, edges must enter targets
    // horizontally: no up/down arrowheads should appear at all.
    assert!(
        !output.contains('▲') && !output.contains('▼'),
        "LR edge should arrive horizontally, got:\n{}",
        output
    );
    // No doubled verticals from an edge hugging a node border.
    assert!(
        !output.contains("││"),
        "edge line collides with node border:\n{}",
        output
    );
}

#[test]
fn lr_edge_label_is_rendered_completely() {
    let output = render_flow(COLLISION_INPUT);
    assert!(
        output.contains("inline text"),
        "full edge label should be visible, got:\n{}",
        output
    );
}

#[test]
fn lr_collision_regression_exact_output() {
    let output = render_flow(COLLISION_INPUT);
    // Exact expected rendering (regression lock for the collision fix):
    // the edge into D arrives horizontally and the inline label sits on the
    // edge line without touching any node box.
    let expected = [
        "                                                  ┌──────┐",
        "             ┌────────────────┐                 ┌▶│  D   │",
        "          ┌─▶│ Quoted (label) │── inline text ──┘ └──────┘",
        "╭───────╮ │  └────────────────┘",
        "( Begin )─┤                                       ╭⠒⠒⠒⠒⠒⠒╮",
        "╰───────╯ │  ◆────────────────◆                   │      │",
        "          └─▶│     Choice     │◀─────────────────▶│  DB  │",
        "             ◆────────────────◆                   │      │",
        "                                                  ╰⠒⠒⠒⠒⠒⠒╯",
    ]
    .join("\n");
    assert_eq!(
        output.trim_end_matches('\n'),
        expected,
        "actual:\n{}",
        output
    );
}
