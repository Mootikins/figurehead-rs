//! Snapshot tests for ASCII rendering output
//!
//! These tests compare rendered output against golden files in tests/fixtures/.
//! To update fixtures after fixing rendering, run the tests with UPDATE_FIXTURES=1

use figurehead::{render, render_with_style, CharacterSet};
use std::fs;
use std::path::Path;

/// Compare rendered output to a fixture file
fn assert_fixture(name: &str, input: &str) {
    assert_output(name, render(input).expect("render should succeed"));
}

fn assert_output(name: &str, output: String) {
    let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{}.txt", name));

    if std::env::var("UPDATE_FIXTURES").is_ok() {
        fs::write(&fixture_path, &output).expect("failed to write fixture");
        println!("Updated fixture: {}", fixture_path.display());
        return;
    }

    let expected = fs::read_to_string(&fixture_path).unwrap_or_else(|_| {
        panic!(
            "Fixture not found: {}\nRun with UPDATE_FIXTURES=1 to create it.\n\nActual output:\n{}",
            fixture_path.display(),
            output
        )
    });

    if output != expected {
        panic!(
            "Snapshot mismatch for '{}'!\n\n=== Expected ===\n{}\n=== Actual ===\n{}\n=== Diff ===\nRun with UPDATE_FIXTURES=1 to update.",
            name, expected, output
        );
    }
}

#[test]
fn test_simple_chain_lr() {
    assert_fixture("simple_chain_lr", "graph LR; A-->B-->C");
}

#[test]
fn test_simple_chain_td() {
    assert_fixture("simple_chain_td", "graph TD; A-->B-->C");
}

#[test]
fn test_diamond_decision_td() {
    assert_fixture(
        "diamond_decision_td",
        "graph TD; A[Start]-->B{Decision}-->C[End]",
    );
}

#[test]
fn test_diamond_decision_lr() {
    assert_fixture(
        "diamond_decision_lr",
        "graph LR; A[Start]-->B{Decision}-->C[End]",
    );
}

#[test]
fn test_complex_flowchart() {
    assert_fixture(
        "complex_flowchart",
        r#"graph LR
            A[Start] --> B{Decision}
            B -->|Yes| C[Process 1]
            B -->|No| D[Process 2]
            C --> E[End]
            D --> E"#,
    );
}

#[test]
fn test_all_shapes() {
    assert_fixture(
        "all_shapes",
        r#"graph TD
            A[Rectangle]
            B(Rounded)
            C{Diamond}
            D((Circle))
            E[[Subroutine]]
            F{{Hexagon}}
            G[(Cylinder)]
            H[/Parallelogram/]
            I[/Trapezoid\\]"#,
    );
}

#[test]
fn test_labeled_edges() {
    assert_fixture("labeled_edges", "graph TD; A-->|yes|B; A-->|no|C");
}

#[test]
fn test_asymmetric_shape() {
    assert_fixture("asymmetric_shape", "graph LR; A>Flag]");
}

#[test]
fn test_long_labels() {
    assert_fixture(
        "long_labels",
        "graph LR; A[This is a very long label]-->B[Another long label here]",
    );
}

#[test]
fn test_subgraph_td() {
    assert_fixture(
        "subgraph_td",
        r#"graph TD
            subgraph "Group"
                A --> B
                B --> C
            end
            C --> D"#,
    );
}

#[test]
fn test_subgraph_lr() {
    assert_fixture(
        "subgraph_lr",
        r#"graph LR
            subgraph "Services"
                API --> DB
            end
            Client --> API
            DB --> Backup"#,
    );
}

#[test]
fn test_subgraph_multiple() {
    assert_fixture(
        "subgraph_multiple",
        r#"graph TD
            subgraph "Alpha"
                A --> B
            end
            subgraph "Beta"
                C --> D
            end
            B --> C"#,
    );
}

// =============================================================================
// Flowchart Complex Tests
// =============================================================================

#[test]
fn test_flowchart_multi_path() {
    assert_fixture(
        "flowchart_multi_path",
        r#"graph TD
            Start[Start] --> Auth{Authenticated?}
            Auth -->|Yes| Load[Load Data]
            Auth -->|No| Login[Login Page]
            Login --> Auth
            Load --> Process{Process Type}
            Process -->|A| TypeA[Handler A]
            Process -->|B| TypeB[Handler B]
            TypeA --> End[End]
            TypeB --> End"#,
    );
}

// =============================================================================
// Git Graph Snapshots
// =============================================================================

#[test]
fn test_gitgraph_simple_td() {
    assert_fixture(
        "gitgraph_simple_td",
        r#"gitGraph
   commit
   commit
   commit"#,
    );
}

#[test]
fn test_gitgraph_simple_lr() {
    assert_fixture(
        "gitgraph_simple_lr",
        r#"gitGraph LR
   commit
   commit
   commit"#,
    );
}

#[test]
fn test_gitgraph_with_ids() {
    assert_fixture(
        "gitgraph_with_ids",
        r#"gitGraph
   commit id: "Initial"
   commit id: "Feature"
   commit id: "Release""#,
    );
}

#[test]
fn test_gitgraph_with_branch() {
    assert_fixture(
        "gitgraph_with_branch",
        r#"gitGraph
   commit
   branch develop
   checkout develop
   commit
   checkout main
   commit"#,
    );
}

#[test]
fn test_gitgraph_multi_branch() {
    assert_fixture(
        "gitgraph_multi_branch",
        r#"gitGraph
   commit id: "init"
   branch feature
   checkout feature
   commit id: "feat-1"
   commit id: "feat-2"
   checkout main
   commit id: "hotfix"
   branch release
   checkout release
   commit id: "v1.0""#,
    );
}

// =============================================================================
// Sequence Diagram Snapshots
// =============================================================================

#[test]
fn test_sequence_simple() {
    assert_fixture(
        "sequence_simple",
        r#"sequenceDiagram
    Alice->>Bob: Hello
    Bob-->>Alice: Hi"#,
    );
}

#[test]
fn test_sequence_three_participants() {
    assert_fixture(
        "sequence_three_participants",
        r#"sequenceDiagram
    Alice->>Bob: Hello
    Bob->>Charlie: Hi there
    Charlie-->>Alice: Hey!"#,
    );
}

#[test]
fn test_sequence_with_aliases() {
    assert_fixture(
        "sequence_with_aliases",
        r#"sequenceDiagram
    participant A as Alice
    participant B as Bob
    A->>B: Hello Bob!
    B-->>A: Hi Alice!"#,
    );
}

#[test]
fn test_sequence_open_arrows() {
    assert_fixture(
        "sequence_open_arrows",
        r#"sequenceDiagram
    Alice->Bob: Sync call
    Bob-->Alice: Sync response"#,
    );
}

#[test]
fn test_sequence_all_arrow_types() {
    assert_fixture(
        "sequence_all_arrows",
        r#"sequenceDiagram
    participant C as Client
    participant S as Server
    participant D as Database
    C->>S: HTTP Request
    S->>D: Query
    D-->>S: Results
    S-->>C: Response
    C->S: Sync call
    S-->C: Sync response"#,
    );
}

// =============================================================================
// Class Diagram Snapshots
// =============================================================================

#[test]
fn test_class_simple() {
    assert_fixture(
        "class_simple",
        r#"classDiagram
    class Animal"#,
    );
}

#[test]
fn test_class_with_attributes() {
    assert_fixture(
        "class_with_attributes",
        r#"classDiagram
    class Animal {
        +name: string
        -age: int
    }"#,
    );
}

#[test]
fn test_class_with_methods() {
    assert_fixture(
        "class_with_methods",
        r#"classDiagram
    class Animal {
        +name: string
        +eat()
        +sleep(): void
        #digest()*
    }"#,
    );
}

#[test]
fn test_class_multiple() {
    assert_fixture(
        "class_multiple",
        r#"classDiagram
    class Animal {
        +name
    }
    class Dog {
        +breed
    }"#,
    );
}

#[test]
fn test_class_inheritance() {
    assert_fixture(
        "class_inheritance",
        r#"classDiagram
    Animal <|-- Dog
    Animal <|-- Cat"#,
    );
}

#[test]
fn test_class_composition() {
    assert_fixture(
        "class_composition",
        r#"classDiagram
    Person *-- Heart
    Person *-- Brain"#,
    );
}

#[test]
fn test_class_association_with_label() {
    assert_fixture(
        "class_association_label",
        r#"classDiagram
    Customer --> Order : places"#,
    );
}

#[test]
fn test_class_all_relationships() {
    assert_fixture(
        "class_all_relationships",
        r#"classDiagram
    Animal <|-- Dog
    Car *-- Engine
    University o-- Student
    Customer --> Order"#,
    );
}

// =============================================================================
// State Diagram Snapshots
// =============================================================================

#[test]
fn test_state_simple() {
    assert_fixture(
        "state_simple",
        r#"stateDiagram-v2
    [*] --> Still
    Still --> [*]
    Still --> Moving
    Moving --> Still
    Moving --> Crash
    Crash --> [*]"#,
    );
}

#[test]
fn test_state_composite() {
    assert_fixture(
        "state_composite",
        r#"stateDiagram-v2
    [*] --> First
    state First {
        [*] --> Second
        Second --> Third
    }
    First --> [*]"#,
    );
}

// =============================================================================
// ER Diagram Snapshots
// =============================================================================

#[test]
fn test_er_simple() {
    assert_fixture(
        "er_simple",
        r#"erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE-ITEM : contains
    CUSTOMER }|..|{ DELIVERY-ADDRESS : uses"#,
    );
}

#[test]
fn test_er_with_attributes() {
    assert_fixture(
        "er_with_attributes",
        r#"erDiagram
    CUSTOMER ||--o{ ORDER : places
    CUSTOMER {
        string name
        string custNumber PK
    }
    ORDER {
        int orderNumber PK
        string deliveryAddress
    }"#,
    );
}

// =============================================================================
// Pie Chart Snapshots
// =============================================================================

#[test]
fn test_pie_simple() {
    assert_fixture(
        "pie_simple",
        r#"pie title Pets adopted by volunteers
    "Dogs" : 386
    "Cats" : 85
    "Rats" : 15"#,
    );
}

// =============================================================================
// Gantt Chart Snapshots
// =============================================================================

#[test]
fn test_gantt_simple() {
    assert_fixture(
        "gantt_simple",
        r#"gantt
    title A Gantt Diagram
    dateFormat YYYY-MM-DD
    section Section
        A task          : a1, 2014-01-01, 30d
        Another task    : after a1, 20d
    section Another
        Task in Another : 2014-01-12, 12d
        another task    : 24d"#,
    );
}

// =============================================================================
// User Journey Snapshots
// =============================================================================

#[test]
fn test_journey_simple() {
    assert_fixture(
        "journey_simple",
        r#"journey
    title My working day
    section Go to work
      Make tea: 5: Me
      Go upstairs: 3: Me
      Do work: 1: Me, Cat
    section Go home
      Go downstairs: 5: Me
      Sit down: 5: Me"#,
    );
}

// =============================================================================
// Timeline Snapshots
// =============================================================================

#[test]
fn test_timeline_simple() {
    assert_fixture(
        "timeline_simple",
        r#"timeline
    title History of Social Media Platform
    2002 : LinkedIn
    2004 : Facebook
         : Google
    2005 : YouTube
    2006 : Twitter"#,
    );
}

// =============================================================================
// Kanban Snapshots
// =============================================================================

#[test]
fn test_kanban_simple() {
    assert_fixture(
        "kanban_simple",
        r#"kanban
  Todo
    [Create Documentation]
    docs[Create Blog about the new diagram]
  [In progress]
    id6[Create renderer so that it works in all cases]
  id9[Ready for deploy]
    id8[Design grammar]"#,
    );
}

// =============================================================================
// Mindmap Snapshots
// =============================================================================

#[test]
fn test_mindmap_simple() {
    assert_fixture(
        "mindmap_simple",
        r#"mindmap
  root((mindmap))
    Origins
      Long history
      Popularisation
    Research
      On effectiveness
      Tools
        Pen and paper
        Mermaid"#,
    );
}

// =============================================================================
// Quadrant Chart Snapshots
// =============================================================================

#[test]
fn test_quadrant_simple() {
    assert_fixture(
        "quadrant_simple",
        r#"quadrantChart
    title Reach and engagement of campaigns
    x-axis Low Reach --> High Reach
    y-axis Low Engagement --> High Engagement
    quadrant-1 We should expand
    quadrant-2 Need to promote
    quadrant-3 Re-evaluate
    quadrant-4 May be improved
    Campaign A: [0.3, 0.6]
    Campaign B: [0.45, 0.23]
    Campaign C: [0.57, 0.69]"#,
    );
}

// =============================================================================
// XY Chart Snapshots
// =============================================================================

#[test]
fn test_xychart_simple() {
    assert_fixture(
        "xychart_simple",
        r#"xychart-beta
    title "Sales Revenue"
    x-axis [jan, feb, mar, apr, may]
    y-axis "Revenue (in $)" 4000 --> 11000
    bar [5000, 6000, 7500, 8200, 9500]
    line [5000, 6000, 7500, 8200, 9500]"#,
    );
}

// =============================================================================
// Packet Diagram Snapshots
// =============================================================================

#[test]
fn test_packet_simple() {
    assert_fixture(
        "packet_simple",
        r#"packet-beta
0-15: "Source Port"
16-31: "Destination Port"
32-63: "Sequence Number"
64-95: "Acknowledgment Number""#,
    );
}

// =============================================================================
// Requirement Diagram Snapshots
// =============================================================================

#[test]
fn test_requirement_simple() {
    assert_fixture(
        "requirement_simple",
        r#"requirementDiagram
    requirement test_req {
        id: 1
        text: the test text.
        risk: high
        verifymethod: test
    }
    element test_entity {
        type: simulation
    }
    test_entity - satisfies -> test_req"#,
    );
}

// =============================================================================
// Info Snapshots
// =============================================================================

#[test]
fn test_info_simple() {
    assert_fixture("info_simple", "info");
}

// =============================================================================
// Block Diagram Snapshots
// =============================================================================

#[test]
fn test_block_simple() {
    assert_fixture(
        "block_simple",
        r#"block-beta
columns 3
  a["Block A"] b["Block B"] c["Block C"]
  d["Wide Block"]:3"#,
    );
}

// =============================================================================
// Architecture Diagram Snapshots
// =============================================================================

#[test]
fn test_architecture_simple() {
    assert_fixture(
        "architecture_simple",
        r#"architecture-beta
    group api(cloud)[API]

    service db(database)[Database] in api
    service disk1(disk)[Storage] in api
    service server(server)[Server] in api

    db:L -- R:server
    disk1:T -- B:db"#,
    );
}

// =============================================================================
// Treemap Snapshots
// =============================================================================

#[test]
fn test_treemap_simple() {
    assert_fixture(
        "treemap_simple",
        r#"treemap-beta
"Category A"
    "Item A1": 10
    "Item A2": 20
"Category B"
    "Item B1": 15
    "Item B2": 25"#,
    );
}

// =============================================================================
// Sankey Diagram Snapshots
// =============================================================================

#[test]
fn test_sankey_simple() {
    assert_fixture(
        "sankey_simple",
        r#"sankey-beta
Agricultural 'waste',Bio-conversion,124.729
Bio-conversion,Liquid,0.597
Bio-conversion,Losses,26.862
Bio-conversion,Solid,280.322
Bio-conversion,Gas,81.144"#,
    );
}

// =============================================================================
// Radar Chart Snapshots
// =============================================================================

#[test]
fn test_radar_simple() {
    assert_fixture(
        "radar_simple",
        r#"radar-beta
  title Grades
  axis m["Math"], s["Science"], e["English"]
  axis h["History"], g["Geography"], a["Art"]
  curve alice["Alice"]{85, 90, 80, 70, 75, 90}
  curve bob["Bob"]{70, 75, 85, 80, 90, 85}

  max 100
  min 0"#,
    );
}

// =============================================================================
// C4 Diagram Snapshots
// =============================================================================

#[test]
fn test_c4_context_simple() {
    assert_fixture(
        "c4_context_simple",
        r#"C4Context
    title System Context diagram for Internet Banking System
    Person(customerA, "Banking Customer A", "A customer of the bank.")
    System(SystemAA, "Internet Banking System", "Allows customers to view information about their bank accounts.")
    System_Ext(SystemE, "E-mail System", "The internal e-mail system.")
    Rel(customerA, SystemAA, "Uses")
    Rel(SystemAA, SystemE, "Sends e-mails", "SMTP")"#,
    );
}

#[test]
fn test_class_full_featured() {
    assert_fixture(
        "class_full_featured",
        r#"classDiagram
    class Vehicle {
        +brand: string
        #year: int
        -vin: string
        +start()
        +stop()
        #maintain()*
        -serialize()$
    }
    class Car {
        +doors: int
        +drive()
    }
    Vehicle <|-- Car"#,
    );
}

/// The other tests use Unicode, so this test renders each sample with ASCII
/// and Compact. Each fixture name is `sample_<file>_<style>`.
#[test]
fn test_samples_ascii_and_compact() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples");
    let mut count = 0;
    for entry in fs::read_dir(samples).expect("samples directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "mmd") {
            continue;
        }
        let input = fs::read_to_string(&path).expect("readable sample");
        let stem = path.file_stem().expect("file name").to_string_lossy();
        for (style_name, style) in [
            ("ascii", CharacterSet::Ascii),
            ("compact", CharacterSet::Compact),
        ] {
            let output = render_with_style(&input, style).expect("render should succeed");
            assert_output(&format!("sample_{stem}_{style_name}"), output);
        }
        count += 1;
    }
    assert_eq!(count, 23, "each diagram type has one sample");
}
