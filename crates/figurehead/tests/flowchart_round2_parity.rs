//! Round-2 mermaid parity integration tests for the flowchart plugin.
//!
//! Covers edge-label/arrowhead collision fixes, nested subgraphs, edges to
//! subgraph ids, and per-subgraph direction. Examples are taken from (or
//! closely modeled on) the mermaid.js flowchart docs
//! (`packages/mermaid/src/docs/syntax/flowchart.md`).

use figurehead::core::{Database, Parser, Renderer};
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
        "╔═ Outer ════════════╗",
        "║                    ║",
        "║ ╔═ Inner ══╗       ║",
        "║ ║          ║       ║",
        "║ ║  ┌───┐   ║ ┌───┐ ║",
        "║ ║  │ A │   ║ │ C │ ║",
        "║ ║  └┬──┘   ║ └───┘ ║",
        "║ ║   │      ║       ║",
        "║ ║   │      ║       ║",
        "║ ║   │      ║       ║",
        "║ ║   ▼      ║       ║",
        "║ ║  ┌───┐   ║       ║",
        "║ ║  │ B │   ║       ║",
        "║ ║  └───┘   ║       ║",
        "║ ║          ║       ║",
        "║ ╚══════════╝       ║",
        "║                    ║",
        "╚════════════════════╝",
    ]
    .join("\n");
    assert_eq!(
        output.trim_end_matches('\n'),
        expected,
        "actual:\n{}",
        output
    );
}

// =========================================================================
// Task 3: edges to/from subgraph ids connect to the subgraph box
// =========================================================================

/// The mermaid docs example for subgraph-to-subgraph edges
const SUBGRAPH_EDGE_INPUT: &str = "flowchart TB\n    c1-->a2\n    subgraph one\n    a1-->a2\n    end\n    subgraph two\n    b1-->b2\n    end\n    subgraph three\n    c1-->c2\n    end\n    one --> two\n    three --> two\n";

#[test]
fn subgraph_id_edges_do_not_create_phantom_nodes() {
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser.parse(SUBGRAPH_EDGE_INPUT, &mut db).unwrap();

    // `one`, `two`, `three` are subgraphs, not nodes
    assert!(db.get_node("one").is_none(), "phantom node 'one' created");
    assert!(db.get_node("two").is_none(), "phantom node 'two' created");
    assert!(
        db.get_node("three").is_none(),
        "phantom node 'three' created"
    );
    assert_eq!(db.subgraph_count(), 3);

    // Real member nodes still exist
    for id in ["a1", "a2", "b1", "b2", "c1", "c2"] {
        assert!(db.get_node(id).is_some(), "missing node {}", id);
    }
}

#[test]
fn subgraph_id_edges_render_without_phantom_boxes() {
    let output = render_flow(SUBGRAPH_EDGE_INPUT);

    // No phantom node boxes labeled with the subgraph ids: the ids appear
    // only as box titles (embedded in ═ borders), never inside │ … │ walls.
    for id in ["one", "two", "three"] {
        let boxed = format!("│ {} │", id);
        assert!(
            !output.contains(&boxed),
            "subgraph id '{}' rendered as node box:\n{}",
            id,
            output
        );
        assert!(
            output.contains(id),
            "subgraph title '{}' missing:\n{}",
            id,
            output
        );
    }
}

#[test]
fn subgraph_id_edges_order_layers() {
    // `one --> two` must place two's members in later layers than one's
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser.parse(SUBGRAPH_EDGE_INPUT, &mut db).unwrap();

    use figurehead::core::LayoutAlgorithm;
    let layout = figurehead::plugins::flowchart::FlowchartLayoutAlgorithm::new()
        .layout(&db)
        .unwrap();

    let node_y = |id: &str| {
        layout
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.y)
            .unwrap_or_else(|| panic!("node {} not positioned", id))
    };
    // TB flow: all of one's members must be above all of two's members
    assert!(
        node_y("a1") < node_y("b1") && node_y("a2") < node_y("b1"),
        "subgraph 'two' should be laid out below 'one'"
    );
}

// =========================================================================
// Task 4: per-subgraph direction honored in layout
// =========================================================================

/// The mermaid docs example: LR graph with a TB cluster
const SUBGRAPH_DIRECTION_INPUT: &str = "flowchart LR\n  subgraph TOP\n    direction TB\n    top1[top item 1] --> top2[top item 2]\n  end\n  A --> TOP --> B\n";

#[test]
fn subgraph_direction_is_stored() {
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser.parse(SUBGRAPH_DIRECTION_INPUT, &mut db).unwrap();

    let sg = db.subgraph_by_mermaid_id("TOP").expect("TOP subgraph");
    assert_eq!(sg.direction, Some(figurehead::core::Direction::TopDown));
}

#[test]
#[ignore = "item B12: the graph core places a subgraph with its own direction as a shared one"]
fn subgraph_direction_honored_in_layout() {
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser.parse(SUBGRAPH_DIRECTION_INPUT, &mut db).unwrap();

    use figurehead::core::LayoutAlgorithm;
    let layout = figurehead::plugins::flowchart::FlowchartLayoutAlgorithm::new()
        .layout(&db)
        .unwrap();

    let node = |id: &str| {
        layout
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap_or_else(|| panic!("node {} not positioned", id))
    };
    // Inside TOP the flow is TB: top2 strictly below top1, columns overlap
    let (t1, t2) = (node("top1"), node("top2"));
    assert!(
        t2.y >= t1.y + t1.height,
        "top2 should be laid out below top1 (TB inside cluster): top1 y={} h={}, top2 y={}",
        t1.y,
        t1.height,
        t2.y
    );
    assert!(
        t2.x < t1.x + t1.width && t1.x < t2.x + t2.width,
        "top1/top2 should share a column in a TB cluster"
    );
    // Outer flow stays LR: A left of the cluster members, B right of them
    let (a, b) = (node("A"), node("B"));
    assert!(a.x + a.width <= t1.x, "A should be left of the TOP cluster");
    assert!(
        b.x >= t1.x + t1.width,
        "B should be right of the TOP cluster"
    );
}

#[test]
#[ignore = "item B12: the graph core places a subgraph with its own direction as a shared one"]
fn subgraph_direction_renders_vertical_cluster() {
    let output = render_flow(SUBGRAPH_DIRECTION_INPUT);
    assert!(output.contains("TOP"), "missing cluster title:\n{}", output);
    assert!(
        output.contains("top item 1") && output.contains("top item 2"),
        "missing cluster members:\n{}",
        output
    );

    // TB inside the cluster: "top item 1" must be on an earlier line than
    // "top item 2" (in the outer LR flow they would share a line)
    let pos1 = find_positions(&output, "top item 1");
    let pos2 = find_positions(&output, "top item 2");
    assert_eq!(pos1.len(), 1);
    assert_eq!(pos2.len(), 1);
    assert!(
        pos2[0].1 > pos1[0].1,
        "cluster members should stack vertically:\n{}",
        output
    );
}

// =========================================================================
// Task 5 sweep: invisible edges must not leave split/merge artifacts
// =========================================================================

#[test]
fn invisible_edges_leave_no_junction_artifacts() {
    // docs/ideal-output/08_invisible_edges_td.mmd
    let input = "flowchart TD\n  A[Top] --> B[Visible]\n  A ~~~ C[Spacer]\n  C --> D[Bottom]\n";
    let output = render_flow(input);

    // The invisible edge A ~~~ C used to force a split junction on A,
    // drawing a dangling `┴` and a broken horizontal stub.
    assert!(
        !output.contains('┴'),
        "no split junction should be drawn for invisible edges:\n{}",
        output
    );
    // Exactly two visible arrows (A->B and C->D)
    assert_eq!(
        output.matches('▼').count(),
        2,
        "expected two arrows:\n{}",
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
        "             ┌────────────────┐                    ┌───┐",
        "          ┌─▶│ Quoted (label) ├─────inline text───▶│ D │",
        "╭───────╮ │  └────────────────┘                    └───┘",
        "( Begin )─┤",
        "╰───────╯ │                                       ╭⠒⠒⠒⠒⠒⠒╮",
        "          │     ◆──────────◆                      │      │",
        "          └────▶│  Choice  │◀────────────────────▶│  DB  │",
        "                ◆──────────◆                      │      │",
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
