//! Output of `figurehead types`

use std::process::Command;

fn types(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_figurehead"))
        .arg("types")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

const TYPES: &str = "\
Supported diagram types:
  architecture  - Architecture diagrams (architecture-beta)
  block         - Block diagrams (block-beta)
  c4            - C4 diagrams (Context/Container/Component/Dynamic/Deployment)
  class         - Class diagrams with relationships
  er            - Entity-relationship diagrams
  flowchart     - Flowchart diagrams with nodes, edges, and subgraphs
  gantt         - Gantt charts
  gitgraph      - Git commit graphs with branch lanes
  info          - Version info
  journey       - User journey diagrams
  kanban        - Kanban boards
  mindmap       - Mind maps
  packet        - Packet diagrams (RFC-style bit layouts)
  pie           - Pie charts
  quadrant      - Quadrant charts
  radar         - Radar charts
  requirement   - Requirement diagrams
  sankey        - Sankey flow diagrams
  sequence      - Sequence diagrams
  state         - State diagrams with composite states
  timeline      - Timelines
  treemap       - Treemaps
  xychart       - XY charts (bar and line)

Total: 23 diagram types supported
";

#[test]
fn types_shows_each_type_in_alphabetical_order() {
    assert_eq!(types(&[]), TYPES);
}

#[test]
fn types_json_shows_the_same_types() {
    let json: serde_json::Value = serde_json::from_str(&types(&["--json"])).unwrap();
    let mut text = String::from("Supported diagram types:\n");
    for entry in json["supported_types"].as_array().unwrap() {
        assert_eq!(entry["status"], "supported");
        let [name, description] = ["name", "description"].map(|key| entry[key].as_str().unwrap());
        text += &format!("  {name:<13} - {description}\n");
    }
    text += &format!("\nTotal: {} diagram types supported\n", json["total"]);
    assert_eq!(text, TYPES);
}
