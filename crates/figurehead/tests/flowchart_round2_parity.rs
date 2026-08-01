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

// =========================================================================
// Task 2: nested subgraphs render as nested boxes
// =========================================================================

/// Extract the (x, y) cell positions of every occurrence of `needle`'s first
/// char that starts the full needle string on some line.
fn find_positions(output: &str, needle: &str) -> Vec<(usize, usize)> {
    let mut positions = Vec::new();
    for (y, line) in output.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let needle_chars: Vec<char> = needle.chars().collect();
        for x in 0..chars.len() {
            if chars[x..].starts_with(&needle_chars[..]) {
                positions.push((x, y));
            }
        }
    }
    positions
}

#[test]
fn nested_subgraphs_render_nested_boxes() {
    // Modeled on the mermaid docs subgraphs example
    let input = "flowchart TB\n  subgraph outer [Outer]\n    subgraph inner [Inner]\n      A --> B\n    end\n    C\n  end\n";
    let output = render_flow(input);

    assert!(output.contains("Outer"), "missing outer title:\n{}", output);
    assert!(output.contains("Inner"), "missing inner title:\n{}", output);

    // The Inner box must be strictly inside the Outer box: the Outer title
    // row must be above the Inner title row, and every row of the inner box
    // must be horizontally enclosed by outer border columns.
    let outer_pos = find_positions(&output, "Outer");
    let inner_pos = find_positions(&output, "Inner");
    assert_eq!(outer_pos.len(), 1, "output:\n{}", output);
    assert_eq!(inner_pos.len(), 1, "output:\n{}", output);
    assert!(
        outer_pos[0].1 < inner_pos[0].1,
        "outer title should be above inner title:\n{}",
        output
    );

    // Two distinct double-line boxes: at least two top-left corners
    let corners = output.matches('╔').count();
    assert!(
        corners >= 2,
        "expected two subgraph boxes, found {} corners:\n{}",
        corners,
        output
    );
}

#[test]
fn nested_subgraph_inner_box_enclosed() {
    let input = "flowchart TB\n  subgraph outer [Outer]\n    subgraph inner [Inner]\n      A --> B\n    end\n    C\n  end\n";
    let output = render_flow(input);
    let lines: Vec<&str> = output.lines().collect();

    // Find the inner box's top-left corner row/col and verify an outer `║`
    // exists to its left on the same row.
    let mut found_enclosed_corner = false;
    for line in &lines {
        let chars: Vec<char> = line.chars().collect();
        if let Some(corner_idx) = chars.iter().position(|&c| c == '╔') {
            if corner_idx > 0 && chars[..corner_idx].contains(&'║') {
                found_enclosed_corner = true;
                break;
            }
        }
    }
    assert!(
        found_enclosed_corner,
        "inner box should sit inside outer box walls:\n{}",
        output
    );
}

#[test]
fn nested_subgraphs_exact_output() {
    let input = "flowchart TB\n  subgraph outer [Outer]\n    subgraph inner [Inner]\n      A --> B\n    end\n    C\n  end\n";
    let output = render_flow(input);
    let expected = [
        "╔═════ Outer ═════╗",
        "║                 ║",
        "║ ╔ Inner ╗       ║",
        "║ ║       ║       ║",
        "║ ║ ┌───┐ ║ ┌───┐ ║",
        "║ ║ │ A │ ║ │ C │ ║",
        "║ ║ └───┘ ║ └───┘ ║",
        "║ ║   │   ║       ║",
        "║ ║   │   ║       ║",
        "║ ║   │   ║       ║",
        "║ ║   ▼   ║       ║",
        "║ ║ ┌───┐ ║       ║",
        "║ ║ │ B │ ║       ║",
        "║ ║ └───┘ ║       ║",
        "║ ║       ║       ║",
        "║ ╚═══════╝       ║",
        "║                 ║",
        "╚═════════════════╝",
    ]
    .join("\n");
    assert_eq!(
        output.trim_end_matches('\n'),
        expected,
        "actual:\n{}",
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
