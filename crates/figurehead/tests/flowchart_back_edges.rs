//! Regression tests: back-edge (cycle) routing must skirt node bounding
//! boxes instead of cutting through node interiors.

use figurehead::core::{LayoutAlgorithm, Parser};
use figurehead::plugins::flowchart::{
    FlowchartDatabase, FlowchartLayoutAlgorithm, FlowchartLayoutResult, FlowchartParser,
};

fn layout_of(input: &str) -> FlowchartLayoutResult {
    let parser = FlowchartParser::new();
    let mut db = FlowchartDatabase::new();
    parser
        .parse(input, &mut db)
        .unwrap_or_else(|e| panic!("parse failed for input:\n{}\nerror: {}", input, e));
    FlowchartLayoutAlgorithm::new().layout(&db).unwrap()
}

/// Assert that no multi-segment (back-edge) waypoint segment crosses the
/// bounding box of a node that is not one of the edge's own endpoints.
fn assert_segments_avoid_nodes(input: &str) {
    let layout = layout_of(input);
    for edge in &layout.edges {
        if edge.waypoints.len() <= 2 {
            continue;
        }
        for pair in edge.waypoints.windows(2) {
            let (x1, y1) = pair[0];
            let (x2, y2) = pair[1];
            let (lox, hix) = (x1.min(x2), x1.max(x2));
            let (loy, hiy) = (y1.min(y2), y1.max(y2));
            for node in &layout.nodes {
                if node.id == edge.from_id || node.id == edge.to_id {
                    continue;
                }
                let overlaps = hix >= node.x
                    && lox < node.x + node.width
                    && hiy >= node.y
                    && loy < node.y + node.height;
                assert!(
                    !overlaps,
                    "edge {}->{} segment ({},{})-({},{}) crosses node '{}' \
                     bbox ({},{} {}x{})\ninput:\n{}",
                    edge.from_id,
                    edge.to_id,
                    x1,
                    y1,
                    x2,
                    y2,
                    node.id,
                    node.x,
                    node.y,
                    node.width,
                    node.height,
                    input
                );
            }
        }
    }
}

#[test]
fn td_cycle_with_branch_avoids_nodes() {
    assert_segments_avoid_nodes("graph TD\n  A --> B\n  B --> C\n  C --> A\n  B --> D\n");
}

#[test]
fn lr_cycle_with_branch_avoids_nodes() {
    assert_segments_avoid_nodes("graph LR\n  A --> B\n  B --> C\n  C --> A\n  B --> D\n");
}

#[test]
fn td_simple_cycle_avoids_nodes() {
    assert_segments_avoid_nodes("graph TD\n  A --> B\n  B --> C\n  C --> A\n");
}

#[test]
fn lr_simple_cycle_avoids_nodes() {
    assert_segments_avoid_nodes("graph LR\n  A --> B\n  B --> C\n  C --> A\n");
}

#[test]
fn bt_cycle_with_branch_avoids_nodes() {
    assert_segments_avoid_nodes("graph BT\n  A --> B\n  B --> C\n  C --> A\n  B --> D\n");
}

#[test]
fn rl_cycle_with_branch_avoids_nodes() {
    assert_segments_avoid_nodes("graph RL\n  A --> B\n  B --> C\n  C --> A\n  B --> D\n");
}

// ------------------------------------------------------------------
// Rendered-output checks for the originally reported repro cases
// ------------------------------------------------------------------

#[test]
fn td_cycle_with_branch_keeps_boxes_intact() {
    let output =
        figurehead::render("graph TD\n  A --> B\n  B --> C\n  C --> A\n  B --> D\n").unwrap();
    // Before the fix the back-edge's horizontal run was drawn straight
    // through the C and D boxes: `│ C │─│─D─│──┘`
    assert!(
        ["C", "D"].iter().all(|n| output.lines().any(|l| {
            let t: String = l.split('│').map(str::trim).collect::<Vec<_>>().join("|");
            t.contains(&format!("|{n}|"))
        })),
        "node boxes corrupted by back-edge routing:\n{}",
        output
    );
}

#[test]
fn back_edge_arrows_touch_target_border() {
    // The back-edge arrowhead must sit directly adjacent to the target
    // node's border, with no blank gap between them.
    for input in [
        "graph TD\n  A --> B\n  B --> C\n  C --> A\n",
        "graph LR\n  A --> B\n  B --> C\n  C --> A\n",
    ] {
        let output = figurehead::render(input).unwrap();
        let grid: Vec<Vec<char>> = output.lines().map(|l| l.chars().collect()).collect();
        let mut found = false;
        for (y, row) in grid.iter().enumerate() {
            for (x, &c) in row.iter().enumerate() {
                match c {
                    '◀' => {
                        found = true;
                        let left = if x > 0 { grid[y][x - 1] } else { ' ' };
                        assert_ne!(
                            left, ' ',
                            "gap between ◀ arrow at ({},{}) and target:\n{}",
                            x, y, output
                        );
                    }
                    '▲' => {
                        found = true;
                        let above = if y > 0 {
                            *grid[y - 1].get(x).unwrap_or(&' ')
                        } else {
                            ' '
                        };
                        assert_ne!(
                            above, ' ',
                            "gap between ▲ arrow at ({},{}) and target:\n{}",
                            x, y, output
                        );
                    }
                    '▶' => {
                        found = true;
                        let right = *row.get(x + 1).unwrap_or(&' ');
                        assert_ne!(right, ' ', "gap after ▶ at ({x},{y}):\n{output}");
                    }
                    _ => {}
                }
            }
        }
        assert!(found, "expected a back-edge arrowhead in:\n{}", output);
    }
}
