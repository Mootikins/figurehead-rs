//! Mermaid parity integration tests for the class diagram plugin
//!
//! Each test uses real examples from the mermaid.js documentation
//! (packages/mermaid/src/docs/syntax/classDiagram.md) and verifies the full
//! Input -> Detector -> Parser -> Layout -> Renderer pipeline.

use figurehead::render;

// =============================================================================
// Colon member statements (memberStatement)
// =============================================================================

#[test]
fn test_colon_member_statements() {
    let input = r#"classDiagram
class BankAccount
BankAccount : +String owner
BankAccount : +BigDecimal balance
BankAccount : +deposit(amount)
BankAccount : +withdrawal(amount)"#;

    let output = render(input).unwrap();
    assert!(output.contains("BankAccount"));
    assert!(output.contains("+String owner"));
    assert!(output.contains("+BigDecimal balance"));
    assert!(output.contains("+deposit(amount)"));
    assert!(output.contains("+withdrawal(amount)"));
}

// =============================================================================
// Flagship doc example (notes, colon members, inheritance, bodies)
// =============================================================================

#[test]
fn test_flagship_doc_example() {
    let input = r#"---
title: Animal example
---
classDiagram
    note "From Duck till Zebra"
    Animal <|-- Duck
    note for Duck "can fly<br>can swim<br>can dive<br>can help in debugging"
    Animal <|-- Fish
    Animal <|-- Zebra
    Animal : +int age
    Animal : +String gender
    Animal: +isMammal()
    Animal: +mate()
    class Duck{
        +String beakColor
        +swim()
        +quack()
    }
    class Fish{
        -int sizeInFeet
        -canEat()
    }
    class Zebra{
        +bool is_wild
        +run()
    }"#;

    let output = render(input).unwrap();
    for expected in [
        "Animal",
        "Duck",
        "Fish",
        "Zebra",
        "+int age",
        "+isMammal()",
        "+String beakColor",
        "From Duck till Zebra",
        "can fly",
        "can help in debugging",
    ] {
        assert!(
            output.contains(expected),
            "missing {:?}:\n{}",
            expected,
            output
        );
    }
}

// =============================================================================
// Reversed and two-way relationship operators
// =============================================================================

#[test]
fn test_reversed_relationship_operators() {
    let input = r#"classDiagram
classA --|> classB
classC --* classD
classE --o classF
classG <-- classH
classK <.. classL
classM <|.. classN"#;

    let output = render(input).unwrap();
    for class in ["classA", "classB", "classC", "classD", "classE", "classF"] {
        assert!(output.contains(class), "missing {}", class);
    }
    // Heads present: triangle, filled diamond, open diamond, plain arrows
    assert!(output.contains('◆') || output.contains('▽') || output.contains('▷'));
}

#[test]
fn test_two_way_relation() {
    let input = "classDiagram\n    Animal <|--|> Zebra";
    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
    assert!(output.contains("Zebra"));
    // Triangles on both ends (the boxes stand one above the other)
    assert!(output.contains('△'), "{output}");
    assert!(output.contains('▽'), "{output}");
}

#[test]
fn test_lollipop_relation() {
    let input = "classDiagram\n    bar ()-- foo";
    let output = render(input).unwrap();
    assert!(output.contains("bar"));
    assert!(output.contains("foo"));
    assert!(output.contains('○'));
}

// =============================================================================
// Cardinality / multiplicity
// =============================================================================

#[test]
fn test_cardinality_rendered_near_edge_ends() {
    let input = r#"classDiagram
    Customer "1" --> "*" Ticket"#;

    let output = render(input).unwrap();
    // Customer stands above Ticket: "1" (from side) is above "*" (to side),
    // and "*" is next to the arrow.
    let row = |c: char| output.lines().position(|l| l.contains(c)).unwrap();
    assert!(row('1') < row('*'), "{output}");
    assert_eq!(row('*'), row('v'), "{output}");
}

#[test]
fn test_cardinality_with_label() {
    let input = r#"classDiagram
    Student "1" --> "1..*" Course : enrolls"#;

    let output = render(input).unwrap();
    assert!(output.contains("1..*"));
    assert!(output.contains("enrolls"));
}

// =============================================================================
// Generics (~T~ rendered as <T>)
// =============================================================================

#[test]
fn test_generics() {
    let input = r#"classDiagram
class Square~Shape~{
    int id
    List~int~ position
    setPoints(List~int~ points)
    getPoints() List~int~
}

Square : -List~string~ messages
Square : +setMessages(List~string~ messages)
Square : +getMessages() List~string~
Square : +getDistanceMatrix() List~List~int~~"#;

    let output = render(input).unwrap();
    assert!(output.contains("Square<Shape>"));
    assert!(output.contains("List<int> position"));
    assert!(output.contains("setPoints(List<int> points)"));
    assert!(output.contains("getPoints() : List<int>"));
    // Nested generics
    assert!(output.contains("List<List<int>>"));
    // No raw tildes leak into the output
    assert!(!output.contains('~'));
}

// =============================================================================
// Class labels and backtick names
// =============================================================================

#[test]
fn test_class_labels() {
    let input = r#"classDiagram
    class Animal["Animal with a label"]
    class Car["Car with *! symbols"]
    Animal --> Car"#;

    let output = render(input).unwrap();
    assert!(output.contains("Animal with a label"));
    assert!(output.contains("Car with *! symbols"));
}

#[test]
fn test_backtick_class_names() {
    let input = r#"classDiagram
    class `Animal Class!`
    class `Car Class`
    `Animal Class!` --> `Car Class`"#;

    let output = render(input).unwrap();
    assert!(output.contains("Animal Class!"));
    assert!(output.contains("Car Class"));
}

// =============================================================================
// Extended class-name character set
// =============================================================================

#[test]
fn test_extended_charset_names() {
    let input = r#"classDiagram
    namespaceA.ClassB --> Class-C
    foo.bar.Baz : +method()"#;

    let output = render(input).unwrap();
    assert!(output.contains("namespaceA.ClassB"));
    assert!(output.contains("Class-C"));
    assert!(output.contains("foo.bar.Baz"));
    assert!(output.contains("+method()"));
}

// =============================================================================
// Annotations
// =============================================================================

#[test]
fn test_annotation_in_body() {
    let input = r#"classDiagram
class Shape{
    <<interface>>
    noOfVertices
    draw()
}"#;

    let output = render(input).unwrap();
    assert!(output.contains("«interface»"));
    // Annotation centered above the class name
    let annotation_row = output
        .lines()
        .position(|l| l.contains("«interface»"))
        .unwrap();
    let name_row = output.lines().position(|l| l.contains("Shape")).unwrap();
    assert!(annotation_row < name_row);
}

#[test]
fn test_annotation_standalone() {
    let input = r#"classDiagram
class Shape
<<interface>> Shape
Shape : noOfVertices
Shape : draw()"#;

    let output = render(input).unwrap();
    assert!(output.contains("«interface»"));
    assert!(output.contains("noOfVertices"));
}

// =============================================================================
// Notes
// =============================================================================

#[test]
fn test_notes() {
    let input = r#"classDiagram
    note "This is a general note"
    note for MyClass "This is a note for a class"
    class MyClass"#;

    let output = render(input).unwrap();
    assert!(output.contains("This is a general note"));
    assert!(output.contains("This is a note for a class"));
    // The attached note stands beside its class, with a dotted connector
    // from the side of the class to the side of the note.
    let row = output.lines().find(|l| l.contains("MyClass")).unwrap();
    assert!(row.contains("├┄┄┄┄┤"), "{output}");
}

#[test]
fn test_note_br_splitting() {
    let input = r#"classDiagram
    class Duck
    note for Duck "can fly<br>can swim""#;

    let output = render(input).unwrap();
    // Lines split, not rendered literally
    assert!(output.contains("can fly"));
    assert!(output.contains("can swim"));
    assert!(!output.contains("<br>"));
}

// =============================================================================
// Comments, blank lines, directives, frontmatter, CRLF
// =============================================================================

#[test]
fn test_comments() {
    let input = "classDiagram\n%% this is a comment\nclass Shape";
    let output = render(input).unwrap();
    assert!(output.contains("Shape"));
    assert!(!output.contains("comment"));
}

#[test]
fn test_init_directive_ignored() {
    let input = "%%{init: {'theme':'dark'}}%%\nclassDiagram\n  class Animal";
    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
}

#[test]
fn test_frontmatter_tolerated() {
    let input = "---\ntitle: Animal example\nconfig:\n  class:\n    hideEmptyMembersBox: true\n---\nclassDiagram\n  class Animal";
    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
}

#[test]
fn test_crlf_and_indentation() {
    let input = "classDiagram\r\n    class Animal\r\n    Animal <|-- Dog\r\n";
    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
    assert!(output.contains("Dog"));
}

#[test]
fn test_classdiagram_v2_header() {
    let input = "classDiagram-v2\n  class Animal";
    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
}

// =============================================================================
// Method parameters and return types
// =============================================================================

#[test]
fn test_method_parameters_preserved() {
    let input = r#"classDiagram
class BankAccount{
    +String owner
    +deposit(amount)
    +withdrawal(amount)
}"#;

    let output = render(input).unwrap();
    assert!(output.contains("+deposit(amount)"));
    assert!(output.contains("+withdrawal(amount)"));
}

#[test]
fn test_mermaid_return_types() {
    let input = r#"classDiagram
class BankAccount{
    +String owner
    +deposit(amount) bool
    +withdrawal(amount) int
}"#;

    let output = render(input).unwrap();
    assert!(output.contains("+deposit(amount) : bool"));
    assert!(output.contains("+withdrawal(amount) : int"));
    // The return type must not appear as a phantom attribute row
    assert!(!output
        .lines()
        .any(|l| l.trim_start_matches('│').trim() == "bool"));
}

// =============================================================================
// Duplicate class statement merging
// =============================================================================

#[test]
fn test_duplicate_class_statements_merge() {
    let input = r#"classDiagram
class Animal
Animal <|-- Dog
class Animal {
    +age
}"#;

    let output = render(input).unwrap();
    // Only one Animal box: "Animal" appears exactly once
    let count = output.matches("Animal").count();
    assert_eq!(count, 1, "expected one Animal box:\n{}", output);
    assert!(output.contains("+age"));
}

// =============================================================================
// Direction statement
// =============================================================================

#[test]
fn test_direction_lr() {
    let input = r#"classDiagram
  direction LR
  A --> B
  B --> C
  C --> D"#;

    let output = render(input).unwrap();
    // LR: the four classes of a chain flow on a single row of boxes
    let box_top_rows = output.lines().filter(|l| l.contains('┌')).count();
    assert_eq!(box_top_rows, 1, "expected single row:\n{}", output);
}

#[test]
fn test_direction_tb() {
    let input = r#"classDiagram
  direction TB
  A --> B"#;

    let output = render(input).unwrap();
    let box_top_rows = output.lines().filter(|l| l.contains('┌')).count();
    assert_eq!(box_top_rows, 2, "expected two stacked rows:\n{}", output);
}

// =============================================================================
// Namespaces
// =============================================================================

#[test]
fn test_namespace_grouping() {
    let input = r#"classDiagram
namespace BaseShapes {
    class Triangle
    class Rectangle {
      double width
      double height
    }
}"#;

    let output = render(input).unwrap();
    assert!(output.contains("BaseShapes"));
    assert!(output.contains("Triangle"));
    assert!(output.contains("Rectangle"));
    assert!(output.contains("double width"));
    // Titled enclosure frame (double-line box)
    assert!(output.contains('╔'));
    assert!(output.contains('╚'));
}

// =============================================================================
// Relationship labels on vertical edges
// =============================================================================

#[test]
fn test_vertical_edge_label_rendered() {
    // Four classes force a second grid row; A-D is a vertical edge
    let input = r#"classDiagram
    class A
    class B
    class C
    class D
    A --> D : owns"#;

    let output = render(input).unwrap();
    assert!(
        output.contains("owns"),
        "vertical label missing:\n{}",
        output
    );
}

// =============================================================================
// Graceful ignores (click/style/classDef/cssClass/acc*)
// =============================================================================

#[test]
fn test_interaction_statements_ignored() {
    let input = r#"classDiagram
    class Shape
    class Shape2
    click Shape2 href "https://www.github.com" "This is a tooltip for a link"
    callback Shape "callbackFunction" "This is a tooltip for a callback"
    link Shape "https://www.github.com" "tooltip""#;

    let output = render(input).unwrap();
    assert!(output.contains("Shape"));
    assert!(output.contains("Shape2"));
    assert!(!output.contains("github"));
}

#[test]
fn test_style_statements_ignored() {
    let input = r#"classDiagram
    class Animal
    class Mineral
    style Animal fill:#f9f,stroke:#333,stroke-width:4px
    classDef pink fill:#f96
    cssClass "Animal,Mineral" pink
    classDef default fill:#f9f,stroke:#333"#;

    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
    assert!(output.contains("Mineral"));
    assert!(!output.contains("fill"));
}

#[test]
fn test_accessibility_statements_ignored() {
    let input = "classDiagram\naccTitle: My diagram\naccDescr: My description\nclass Animal";
    let output = render(input).unwrap();
    assert!(output.contains("Animal"));
    assert!(!output.contains("My diagram"));
}

// =============================================================================
// Full featured combined example
// =============================================================================

#[test]
fn test_combined_features() {
    let input = r#"classDiagram
    direction LR
    Animal <|-- Duck : inherits
    class Animal {
        <<abstract>>
        +int age
        +isMammal() bool
    }
    class Duck["Mighty Duck"] {
        +swim(distance)
    }"#;

    let output = render(input).unwrap();
    assert!(output.contains("«abstract»"));
    assert!(output.contains("Mighty Duck"));
    assert!(output.contains("+isMammal() : bool"));
    assert!(output.contains("+swim(distance)"));
    assert!(output.contains("inherits"));
    assert!(output.contains('◁'));
}

// =============================================================================
// Edge routing around occupied cells (regression: edges through class boxes)
// =============================================================================

#[test]
fn test_same_row_edge_routes_around_intermediate_class() {
    // Animal <|-- Cat used to be drawn as a straight horizontal line straight
    // through Dog's box, showing up as a bogus Dog──Cat connector.
    let input = r#"classDiagram
  Animal <|-- Dog
  Animal <|-- Cat
  Animal <|-- Bird
  Dog : +bark()
  Cat : +meow()
  Bird : +fly()"#;

    let output = render(input).unwrap();
    let name_row = output
        .lines()
        .find(|l| l.contains("Dog") && l.contains("Cat"))
        .expect("name row with Dog and Cat");
    let between = &name_row[name_row.find("Dog").unwrap()..name_row.find("Cat").unwrap()];
    assert!(
        !between.contains('─'),
        "Animal→Cat edge must not run between Dog and Cat boxes:\n{}",
        output
    );
    // The three inheritance edges reach Animal from below. Edges into one
    // parent can share a line, and then they share a triangle.
    let heads = output.matches('△').count();
    assert!(
        (1..=3).contains(&heads),
        "triangle heads at Animal:\n{output}"
    );
}

#[test]
fn test_vertical_edge_lands_on_target_class() {
    // Car *-- Engine with Engine on the next row used to drop a vertical
    // line from Car's center straight onto University's top border.
    let input = r#"classDiagram
    Animal <|-- Dog
    Car *-- Engine
    University o-- Student
    Customer --> Order"#;

    let output = render(input).unwrap();
    let lines: Vec<&str> = output.lines().collect();
    // Find Engine's box: the edge must touch the columns of Engine's box,
    // not University's.
    let engine_row = lines.iter().position(|l| l.contains("Engine")).unwrap();
    let engine_col = lines[engine_row].find("Engine").unwrap();
    // The row above Engine's top border must carry the connector within
    // Engine's column span.
    let above = lines[engine_row - 2];
    let span: String = above
        .chars()
        .skip(engine_col.saturating_sub(6))
        .take("Engine".len() + 10)
        .collect();
    assert!(
        span.contains('│') || span.contains('┌') || span.contains('└') || span.contains('▼'),
        "Car *-- Engine edge must reach Engine's box, got row above Engine: {:?}\n{}",
        above,
        output
    );
}

// ======================================================================}

// Nested generics in a class name (an extension; decision D8)
// =============================================================================

#[test]
fn test_nested_generic_in_a_class_name() {
    let output = render("classDiagram\nclass Box~List~T~~\nBox~List~T~~ <|-- Crate\n").unwrap();
    assert!(output.contains("Box<List<T>>"), "{output}");
    assert!(output.contains("Crate"), "{output}");
    assert!(!output.contains('~'), "{output}");
}

#[test]
fn test_simple_generics_in_a_class_name_do_not_change() {
    for (input, label) in [
        ("classDiagram\nclass Box~T~\n", "Box<T>"),
        ("classDiagram\nclass Box~List<T>~\n", "Box<List<T>>"),
        (
            "classDiagram\nclass Map~K, V~\nMap~K, V~ --> Other~U~\n",
            "Map<K, V>",
        ),
    ] {
        let output = render(input).unwrap();
        assert!(output.contains(label), "{input}\n{output}");
    }
}

#[test]
fn test_deeper_nested_generic_in_a_class_name() {
    let output = render("classDiagram\nclass Box~List~Map~K~~~\n").unwrap();
    assert!(output.contains("Box<List<Map<K>>>"), "{output}");
}

#[test]
fn test_side_line_does_not_meet_a_divider() {
    // RL: the lines meet Student on its side. A line on a divider row
    // turned the divider into `┼`.
    let input = r#"classDiagram
    direction RL
    class Student {
        -idCard : IdCard
    }
    class IdCard{
        -id : int
        -name : string
    }
    class Bike{
        -id : int
        -name : string
    }
    Student "1" --o "1" IdCard : carries
    Student "1" --o "1" Bike : rides"#;
    let output = render(input).unwrap();
    assert!(!output.contains('┼'), "{output}");
}

#[test]
fn two_notes_of_a_class_get_their_lines_in_each_direction() {
    use figurehead::core::{Diagnostics, DiagramPipeline, RenderConfig};
    for direction in ["TB", "BT", "LR", "RL"] {
        let input = format!(
            "classDiagram\n  direction {direction}\n  A --> B\n  note for A \"first\"\n  note for A \"second\"\n"
        );
        let mut diagnostics = Diagnostics::default();
        let output = figurehead::plugins::class::ClassPipeline
            .render(&input, &RenderConfig::default(), &mut diagnostics)
            .unwrap();
        assert!(
            diagnostics.items().is_empty(),
            "{direction}: {diagnostics:?}\n{output}"
        );
    }
}
