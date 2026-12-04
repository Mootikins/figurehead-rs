//! Integration tests for the er (entity-relationship) diagram plugin
//!
//! Exercises real examples from the mermaid documentation
//! (packages/mermaid/src/docs/syntax/entityRelationshipDiagram.md) through
//! the full DiagramPipeline (parse → layout → render).

use figurehead::core::{CharacterSet, Diagnostics, DiagramPipeline, RenderConfig};
use figurehead::plugins::er::ErPipeline;

fn render(input: &str) -> String {
    ErPipeline
        .render(input, &RenderConfig::default(), &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("failed to render:\n{}\nerror: {}", input, e))
}

fn render_with_style(input: &str, style: CharacterSet) -> String {
    let config = RenderConfig {
        style,
        ..Default::default()
    };
    ErPipeline
        .render(input, &config, &mut Diagnostics::default())
        .unwrap_or_else(|e| panic!("failed to render:\n{}\nerror: {}", input, e))
}

// ---------------------------------------------------------------------------
// Detection
// ---------------------------------------------------------------------------

#[test]
fn detects_er_diagram_header() {
    assert!(ErPipeline.confidence("erDiagram\n  A ||--o{ B : has") > 0.5);
    assert!(ErPipeline.confidence("  erDiagram") > 0.5);
    assert_eq!(ErPipeline.confidence("flowchart LR\n A-->B"), 0.0);
    assert_eq!(ErPipeline.confidence("classDiagram\n A"), 0.0);
}

// ---------------------------------------------------------------------------
// Doc examples
// ---------------------------------------------------------------------------

#[test]
fn doc_example_order() {
    // First example in the mermaid docs (with frontmatter title)
    let input = r#"---
title: Order example
---
erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE-ITEM : contains
    CUSTOMER }|..|{ DELIVERY-ADDRESS : uses
"#;
    let out = render(input);
    for needle in [
        "CUSTOMER",
        "ORDER",
        "LINE-ITEM",
        "DELIVERY-ADDRESS",
        "places",
        "contains",
        "uses",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
    // Cardinality text markers
    assert!(out.contains("0..N"), "missing 0..N marker in:\n{}", out);
    assert!(out.contains("1..N"), "missing 1..N marker in:\n{}", out);
    // Non-identifying relationship renders dashed
    assert!(
        out.contains('┆') || out.contains('╌'),
        "missing dashed line for non-identifying relationship in:\n{}",
        out
    );
}

#[test]
fn doc_example_attributes() {
    let input = r#"erDiagram
    CUSTOMER ||--o{ ORDER : places
    CUSTOMER {
        string name
        string custNumber
        string sector
    }
    ORDER ||--|{ LINE-ITEM : contains
    ORDER {
        int orderNumber
        string deliveryAddress
    }
    LINE-ITEM {
        string productCode
        int quantity
        float pricePerUnit
    }
"#;
    let out = render(input);
    for needle in [
        "string name",
        "string custNumber",
        "int",
        "orderNumber",
        "float",
        "pricePerUnit",
    ] {
        assert!(out.contains(needle), "missing {:?} in:\n{}", needle, out);
    }
    // Attribute rows live inside boxes: header separator present
    assert!(out.contains('├'));
}

#[test]
fn doc_example_keys_and_comments() {
    let input = r#"erDiagram
    CAR ||--o{ NAMED-DRIVER : allows
    CAR {
        string registrationNumber PK
        string make
        string model
        string[] parts
    }
    PERSON ||--o{ NAMED-DRIVER : is
    PERSON {
        string driversLicense PK "The license #"
        string(99) firstName "Only 99 characters are allowed"
        string lastName
        string phone UK
        int age
    }
    NAMED-DRIVER {
        string carRegistrationNumber PK, FK
        string driverLicence PK, FK
    }
    MANUFACTURER only one to zero or more CAR : makes
"#;
    let out = render(input);
    assert!(out.contains("registrationNumber PK"), "{}", out);
    assert!(out.contains("PK,FK"), "{}", out);
    assert!(out.contains("UK"), "{}", out);
    assert!(out.contains("\"The license #\""), "{}", out);
    assert!(out.contains("string[]"), "{}", out);
    assert!(out.contains("string(99)"), "{}", out);
    assert!(out.contains("MANUFACTURER"), "{}", out);
    assert!(out.contains("makes"), "{}", out);
}

#[test]
fn doc_example_entity_aliases() {
    let input = r#"erDiagram
    p[Person] {
        string firstName
        string lastName
    }
    a["Customer Account"] {
        string email
    }
    p ||--o| a : has
"#;
    let out = render(input);
    // Aliases are displayed instead of ids
    assert!(out.contains("Person"), "{}", out);
    assert!(out.contains("Customer Account"), "{}", out);
    assert!(out.contains("has"), "{}", out);
    assert!(out.contains("0..1"), "missing zero-or-one marker:\n{}", out);
}

#[test]
fn doc_example_word_alias_cardinalities() {
    let input = r#"erDiagram
    CAR 1 to zero or more NAMED-DRIVER : allows
    PERSON many(0) optionally to 0+ NAMED-DRIVER : is
"#;
    let out = render(input);
    assert!(out.contains("CAR"), "{}", out);
    assert!(out.contains("PERSON"), "{}", out);
    assert!(out.contains("NAMED-DRIVER"), "{}", out);
    assert!(out.contains("0..N"), "{}", out);
    // "optionally to" renders dashed
    assert!(out.contains('┆') || out.contains('╌'), "{}", out);
}

#[test]
fn doc_example_unicode_and_markdown_entities() {
    let out = render("erDiagram\n    \"This ❤ Unicode\"\n");
    assert!(out.contains("This ❤ Unicode"), "{}", out);

    let out = render("erDiagram\n    \"This **is** _Markdown_\"\n");
    assert!(out.contains("This **is** _Markdown_"), "{}", out);
}

// ---------------------------------------------------------------------------
// Directions
// ---------------------------------------------------------------------------

#[test]
fn direction_tb_stacks_vertically() {
    let out = render("erDiagram\n  direction TB\n  A9X ||--o{ B7Y : has\n");
    let lines: Vec<&str> = out.lines().collect();
    let a_line = lines.iter().position(|l| l.contains("A9X")).unwrap();
    let b_line = lines.iter().position(|l| l.contains("B7Y")).unwrap();
    assert!(a_line < b_line, "A should be above B in TB:\n{}", out);
}

#[test]
fn direction_bt_reverses() {
    let out = render("erDiagram\n  direction BT\n  A9X ||--o{ B7Y : has\n");
    let lines: Vec<&str> = out.lines().collect();
    let a_line = lines.iter().position(|l| l.contains("A9X")).unwrap();
    let b_line = lines.iter().position(|l| l.contains("B7Y")).unwrap();
    assert!(a_line > b_line, "A should be below B in BT:\n{}", out);
}

#[test]
fn direction_lr_places_side_by_side() {
    let out = render("erDiagram\n  direction LR\n  A9X ||--o{ B7Y : has\n");
    let a_col = out
        .lines()
        .find(|l| l.contains("A9X"))
        .map(|l| l.find("A9X").unwrap())
        .unwrap();
    let b_col = out
        .lines()
        .find(|l| l.contains("B7Y"))
        .map(|l| l.find("B7Y").unwrap())
        .unwrap();
    assert!(a_col < b_col, "A should be left of B in LR:\n{}", out);
}

#[test]
fn direction_rl_reverses_columns() {
    let out = render("erDiagram\n  direction RL\n  A9X ||--o{ B7Y : has\n");
    let a_col = out
        .lines()
        .find(|l| l.contains("A9X"))
        .map(|l| l.find("A9X").unwrap())
        .unwrap();
    let b_col = out
        .lines()
        .find(|l| l.contains("B7Y"))
        .map(|l| l.find("B7Y").unwrap())
        .unwrap();
    assert!(a_col > b_col, "A should be right of B in RL:\n{}", out);
}

// ---------------------------------------------------------------------------
// Character sets
// ---------------------------------------------------------------------------

#[test]
fn ascii_mode_has_no_unicode() {
    let input = "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  CUSTOMER }|..|{ ADDRESS : uses\n";
    let out = render_with_style(input, CharacterSet::Ascii);
    assert!(out.is_ascii(), "ascii output contains unicode:\n{}", out);
    assert!(out.contains('+'));
    assert!(out.contains('|'));
}

#[test]
fn unicode_mode_uses_box_drawing() {
    let out = render_with_style("erDiagram\n  A ||--o{ B : has\n", CharacterSet::Unicode);
    assert!(out.contains('┌'));
    assert!(out.contains('│'));
}

// ---------------------------------------------------------------------------
// Graceful ignoring of style/accessibility statements
// ---------------------------------------------------------------------------

#[test]
fn style_statements_are_ignored_gracefully() {
    let input = r#"erDiagram
    CUSTOMER ||--o{ ORDER : places
    style CUSTOMER fill:#f9f,stroke:#333
    classDef important fill:#f96
    class ORDER important
    ORDER:::important ||--|{ LINE-ITEM : contains
"#;
    let out = render(input);
    assert!(out.contains("CUSTOMER"));
    assert!(out.contains("ORDER"));
    assert!(out.contains("LINE-ITEM"));
    assert!(!out.contains("important"), "class names must not render");
    assert!(!out.contains("fill"), "styles must not render");
}

#[test]
fn accessibility_statements_are_ignored() {
    let input = "erDiagram\n  accTitle: My title\n  accDescr: My description\n  accDescr {\n    multiline\n    description\n  }\n  title Also a title\n  A ||--|| B : linked\n";
    let out = render(input);
    assert!(out.contains("linked"));
    assert!(!out.contains("My title"));
    assert!(!out.contains("multiline"));
}

// ---------------------------------------------------------------------------
// Preprocessing robustness
// ---------------------------------------------------------------------------

#[test]
fn tolerates_comments_blank_lines_crlf_and_indentation() {
    let input = "erDiagram\r\n%% top comment\r\n\r\n    CUSTOMER ||--o{ ORDER : places\r\n  %% another comment\r\n\tORDER ||--|{ ITEM : contains\r\n";
    let out = render(input);
    assert!(out.contains("CUSTOMER"));
    assert!(out.contains("ITEM"));
}

#[test]
fn tolerates_frontmatter() {
    let input = "---\ntitle: X\nconfig:\n  theme: forest\n---\nerDiagram\n  A ||--|| B : x\n";
    let out = render(input);
    assert!(out.contains('A'));
    assert!(!out.contains("forest"));
}

#[test]
fn unknown_statements_are_skipped_not_fatal() {
    let input = "erDiagram\n  A ||--o{ B : has\n  <<<garbage that is not a statement>>>\n";
    let out = render(input);
    assert!(out.contains('A'));
    assert!(out.contains('B'));
}

// ---------------------------------------------------------------------------
// Structural edge cases
// ---------------------------------------------------------------------------

#[test]
fn entity_only_diagram() {
    let out = render("erDiagram\n  CUSTOMER\n");
    assert!(out.contains("CUSTOMER"));
}

#[test]
fn multiple_root_entities_share_row() {
    let out = render("erDiagram\n  A1E ||--o{ C3E : x\n  B2E ||--o{ C3E : y\n");
    let lines: Vec<&str> = out.lines().collect();
    let a_line = lines.iter().position(|l| l.contains("A1E")).unwrap();
    let b_line = lines.iter().position(|l| l.contains("B2E")).unwrap();
    assert_eq!(a_line, b_line, "roots should share a row:\n{}", out);
}

#[test]
fn long_edge_spanning_layers() {
    let input = "erDiagram\n  A9 ||--o{ B9 : ab\n  B9 ||--o{ C9 : bc\n  A9 ||--o{ C9 : ac\n";
    let out = render(input);
    for needle in ["A9", "B9", "C9", "ab", "bc", "ac"] {
        assert!(out.contains(needle), "missing {:?}:\n{}", needle, out);
    }
}

#[test]
fn cyclic_relationships_terminate() {
    let input = "erDiagram\n  A ||--o{ B : x\n  B ||--o{ A : y\n";
    let out = render(input);
    assert!(out.contains('A'));
    assert!(out.contains('B'));
}

#[test]
fn self_relationship_does_not_crash() {
    let out = render("erDiagram\n  EMPLOYEE ||--o{ EMPLOYEE : manages\n");
    assert!(out.contains("EMPLOYEE"));
}

#[test]
fn duplicate_entity_declarations_merge() {
    let input = "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  CUSTOMER {\n    string name\n  }\n  CUSTOMER {\n    int id\n  }\n";
    let out = render(input);
    // Only one CUSTOMER box with both attributes
    assert_eq!(out.matches("CUSTOMER").count(), 1, "{}", out);
    assert!(out.contains("string name"), "{}", out);
    assert!(out.contains("int"), "{}", out);
}

#[test]
fn all_cardinality_pairs_render_expected_markers() {
    let cases = [
        ("A ||--|| B : r", "1", "1"),
        ("A |o--o| B : r", "0..1", "0..1"),
        ("A }o--o{ B : r", "0..N", "0..N"),
        ("A }|--|{ B : r", "1..N", "1..N"),
    ];
    for (stmt, m1, m2) in cases {
        let out = render(&format!("erDiagram\n  {}\n", stmt));
        assert!(
            out.contains(m1),
            "missing {:?} for {:?}:\n{}",
            m1,
            stmt,
            out
        );
        assert!(
            out.contains(m2),
            "missing {:?} for {:?}:\n{}",
            m2,
            stmt,
            out
        );
    }
}

#[test]
fn hyphenated_and_numeric_entity_names() {
    let out = render("erDiagram\n  LINE-ITEM ||--|| ORDER2 : of\n");
    assert!(out.contains("LINE-ITEM"));
    assert!(out.contains("ORDER2"));
}

#[test]
fn quoted_entity_names_with_spaces_in_relationships() {
    let out = render("erDiagram\n  \"Big Customer\" ||--o{ \"Small Order\" : places\n");
    assert!(out.contains("Big Customer"), "{}", out);
    assert!(out.contains("Small Order"), "{}", out);
}

#[test]
fn empty_diagram_errors() {
    assert!(ErPipeline
        .render(
            "erDiagram\n",
            &RenderConfig::default(),
            &mut Diagnostics::default()
        )
        .is_err());
}

// ---------------------------------------------------------------------------
// Regressions
// ---------------------------------------------------------------------------

#[test]
fn mirrored_cardinality_glyph_orientations_accepted() {
    // mermaid's lexer (erDiagram.jison) treats both orientations of each
    // cardinality glyph pair as the same token: |o and o| are ZERO_OR_ONE,
    // }o and o{ are ZERO_OR_MORE, }| and |{ are ONE_OR_MORE. These used to
    // be rejected on the "wrong" side and the statement silently dropped.
    let cases = [
        ("A o|--|| B : x", "0..1", "1"),
        ("A ||--|o B : x", "1", "0..1"),
        ("A o{--}o B : x", "0..N", "0..N"),
        ("A |{--}| B : x", "1..N", "1..N"),
        ("A }|--}o B : x", "1..N", "0..N"),
    ];
    for (stmt, m1, m2) in cases {
        let out = render(&format!("erDiagram\n  {}\n", stmt));
        assert!(
            out.contains(m1) && out.contains(m2),
            "missing marker {:?}/{:?} for {:?}:\n{}",
            m1,
            m2,
            stmt,
            out
        );
        assert!(out.contains('x'), "missing label for {:?}:\n{}", stmt, out);
    }
}

#[test]
fn label_does_not_overwrite_connector_corner() {
    // The line from PRODUCT goes down (and can turn) to LINE-ITEM. The
    // label `ordered in` must not hide a corner: past the label rows, the
    // line ends in a line glyph.
    let out = render(include_str!("../../../samples/05_er.mmd"));
    let grid: Vec<Vec<char>> = out.lines().map(|l| l.chars().collect()).collect();
    let product = out.lines().position(|l| l.contains("PRODUCT")).unwrap();
    let (top, x) = (product + 1..grid.len())
        .find_map(|y| {
            let at = grid[y].iter().rposition(|&c| c == '┬')?;
            (grid[y][at - 1] == '─').then_some((y, at))
        })
        .unwrap_or_else(|| panic!("no line from PRODUCT in:\n{}", out));
    // The rows of the label `ordered in` are skipped; any other cell that
    // is not `│` ends the line (a blank cell is a cut line).
    let end = (top + 1..grid.len())
        .filter(|&y| !out.lines().nth(y).unwrap().contains("ordered in"))
        .map(|y| grid[y].get(x).copied().unwrap_or(' '))
        .find(|&c| c != '│')
        .unwrap();
    assert!(
        "┘└┐┌┴┤├".contains(end),
        "corner hidden by a label in:\n{}",
        out
    );
}

#[test]
fn label_does_not_overwrite_connector_corner_in_a_tight_layout() {
    // With a tight run, the label used to start on the corner cell. The
    // line then ended at the label: `─ xx` with no corner.
    let out = render("erDiagram\n  A ||--|| B : xx\n  CC\n");
    let row = out
        .lines()
        .find(|l| l.contains(" xx") || l.starts_with("xx"))
        .unwrap_or_else(|| panic!("label missing in:\n{}", out));
    let chars: Vec<char> = row.chars().collect();
    let at = row.find("xx").map(|b| row[..b].chars().count()).unwrap();
    let before = at.checked_sub(1).and_then(|k| chars.get(k)).copied();
    let after = chars.get(at + 2).copied();
    assert!(
        before != Some('─') && after != Some('─'),
        "a line ends at the label in:\n{}",
        out
    );
}

/// The words of a drawing: the text between spaces and line glyphs
fn words(out: &str) -> Vec<&str> {
    out.split(|c: char| c.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&c))
        .filter(|w| !w.is_empty())
        .collect()
}

#[test]
fn parallel_relationships_keep_their_labels_apart() {
    let out = render("erDiagram\n  A ||--o{ B : r1\n  A ||--o{ B : r2\n  A ||--o{ B : r3\n");
    let mut found = words(&out);
    found.sort_unstable();
    assert_eq!(
        found,
        ["0..N", "0..N", "0..N", "1", "1", "1", "A", "B", "r1", "r2", "r3"],
        "in:\n{out}"
    );
}

#[test]
fn relationships_from_one_entity_do_not_share_a_line() {
    let out = render(
        "erDiagram\n  P ||--o| A : x\n  P }o--o| B : y\n  P |o--o| C : z\n  P }|--o| D : w\n",
    );
    let p = out.lines().position(|l| l.contains(" P ")).unwrap();
    let border = out.lines().nth(p + 1).unwrap();
    assert_eq!(border.matches('┬').count(), 4, "in:\n{out}");
}

#[test]
fn many_parallel_relationships_keep_labels_whole_and_lines_below() {
    let input: String = (0..8)
        .map(|k| format!("  A ||--o{{ B : \"relationship number {k}\"\n"))
        .fold("erDiagram\n".to_string(), |s, l| s + &l);
    let out = render(&input);
    for k in 0..8 {
        let label = format!("relationship number {k}");
        assert_eq!(out.matches(&label).count(), 1, "`{label}` in:\n{out}");
    }
    // Eight cardinalities `1`, and the `1` of `relationship number 1`
    let count = |w: &str| words(&out).iter().filter(|x| **x == w).count();
    assert_eq!((count("1"), count("0..N")), (9, 8), "in:\n{out}");
    // No line goes around the top of A: the drawing starts with its border.
    let first = out.lines().next().unwrap().trim();
    assert!(first.starts_with('┌') && first.ends_with('┐'), "in:\n{out}");
    // Each label stands next to its own line: follow the line from its
    // port on A (the lines leave A in the order of the relationships) down
    // to the row above the label.
    let grid: Vec<Vec<char>> = out.lines().map(|l| l.chars().collect()).collect();
    let at = |x: usize, y: usize| grid[y].get(x).copied().unwrap_or(' ');
    let follow = |mut x: usize, until: usize| {
        let (mut y, mut step) = (3, 0i64);
        while y < until {
            match (step, at(x, y)) {
                // Down: a corner turns the line to the side.
                (0, '┘') => step = -1,
                (0, '└') => step = 1,
                (0, _) => {}
                // Across: a corner turns the line down. A crossing shows
                // only the vertical line.
                (_, '┐' | '┌') => step = 0,
                _ => {}
            }
            if step == 0 {
                y += 1;
            } else {
                x = x.checked_add_signed(step as isize).unwrap();
            }
        }
        x
    };
    let lines: Vec<usize> = (0..grid[2].len()).filter(|&x| grid[2][x] == '┬').collect();
    assert_eq!(lines.len(), 8, "in:\n{out}");
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();
    for (k, &port) in lines.iter().enumerate() {
        let label: Vec<char> = format!("relationship number {k}").chars().collect();
        let (y, start) = (0..grid.len())
            .find_map(|y| {
                let at = grid[y].windows(label.len()).position(|w| w == label)?;
                Some((y, at))
            })
            .unwrap();
        let end = start + label.len() - 1;
        // ER pads a label with one space at each side.
        let x = follow(port, y - 1);
        assert_eq!(at(x, y - 1), '│', "label {k} in:\n{out}");
        assert!(
            start <= x + 2 && x <= end + 2,
            "label {k} is not next to its line in:\n{out}"
        );
        spans.push((y, start, end));
    }
    // Two labels share a row only if they stand apart (1 column or more
    // between them, besides the padding).
    for (k, a) in spans.iter().enumerate() {
        for b in &spans[k + 1..] {
            let apart = a.2 + 3 < b.1 || b.2 + 3 < a.1;
            assert!(a.0 != b.0 || apart, "two labels near in a row in:\n{out}");
        }
    }
}

#[test]
fn a_fan_of_four_relationships_has_no_crossing() {
    // The Mermaid demo er.html#4: four relationships from Person to four
    // boxes below it, with long labels
    let out = render(
        "erDiagram\n  p[Person] {\n    string firstName\n    string lastName\n  }\n  \
         a[\"Customer Account\"] {\n    string email\n  }\n  \
         b[\"Customer Account Secondary\"] {\n    string email\n  }\n  \
         c[\"Customer Account Tertiary\"] {\n    string email\n  }\n  \
         d[\"Customer Account Nth\"] {\n    string email\n  }\n  \
         p ||--o| a : \"has<br />one\"\n  \
         p ||--o| b : \"has<br />one<br />two\"\n  \
         p ||--o| c : \"has<br />one<br />two<br />three\"\n  \
         p ||--o| d : \"has<br />one<br />two<br />three<br />...<br />Nth\"\n",
    );
    assert_eq!(out.matches('┼').count(), 0, "in:\n{out}");
}

#[test]
fn twenty_self_relationships_hide_no_label() {
    let input: String = (0..20)
        .map(|k| format!("  A ||--o{{ A : \"self relationship {k}\"\n"))
        .fold("erDiagram\n".to_string(), |s, l| s + &l);
    let mut diagnostics = Diagnostics::default();
    let out = ErPipeline
        .render(&input, &RenderConfig::default(), &mut diagnostics)
        .unwrap();
    for k in 0..20 {
        let label = format!("self relationship {k}");
        let found = out
            .lines()
            .filter(|l| words(l).windows(3).any(|w| w.join(" ") == label));
        assert_eq!(found.count(), 1, "`{label}` in:\n{out}");
    }
    // No fallback line covers the name of the box.
    assert_eq!(
        words(&out).iter().filter(|w| **w == "A").count(),
        1,
        "in:\n{out}"
    );
    // Twenty cardinalities `1`, and the `1` of `self relationship 1`
    let count = |w: &str| words(&out).iter().filter(|x| **x == w).count();
    assert_eq!((count("1"), count("0..N")), (21, 20), "in:\n{out}");
    // Each warning names the relationship and the label text.
    for d in diagnostics.items() {
        let text = d.to_string();
        assert!(text.starts_with("'A to A': "), "{text}");
        if text.contains("label") {
            assert!(text.contains("the label '"), "{text}");
        }
    }
}

#[test]
fn a_crowded_diagram_keeps_each_label() {
    // Five relationships each way between A and B, and five self
    // relationships, left to right. Each label shows; a label without room
    // near its line is a footnote, with a warning that names it.
    let mut input = "erDiagram\ndirection LR\n".to_string();
    for (from, to, name) in [("A", "B", "r"), ("B", "A", "s"), ("A", "A", "t")] {
        for k in 0..5 {
            input += &format!("  {from} ||--o{{ {to} : {name}{k}\n");
        }
    }
    let input = input.as_str();
    let mut diagnostics = Diagnostics::default();
    let out = ErPipeline
        .render(input, &RenderConfig::default(), &mut diagnostics)
        .unwrap();
    let count = |w: &str| words(&out).iter().filter(|x| **x == w).count();
    for k in 0..5 {
        for name in [format!("r{k}"), format!("s{k}"), format!("t{k}")] {
            assert_eq!(count(&name), 1, "`{name}` in:\n{out}");
        }
    }
    assert_eq!((count("1"), count("0..N")), (15, 15), "in:\n{out}");
    // Each marker `[n]` has a line `[n] text` below the drawing.
    let notes: Vec<&str> = out.lines().filter(|l| l.starts_with('[')).collect();
    for (k, line) in notes.iter().enumerate() {
        let marker = format!("[{}]", k + 1);
        assert!(line.starts_with(&format!("{marker} ")), "{line}");
        assert_eq!(out.matches(&marker).count(), 2, "`{marker}` in:\n{out}");
    }
    // Each footnote has a warning that names the relationship and the text.
    let texts: Vec<String> = diagnostics.items().iter().map(|d| d.to_string()).collect();
    for k in 1..=notes.len() {
        let named = texts.iter().any(|t| {
            t.starts_with("'")
                && t.contains("the label '")
                && t.contains(&format!("footnote [{k}]"))
        });
        assert!(named, "{texts:?}");
    }
}

#[test]
fn a_side_line_does_not_meet_a_divider() {
    // LR (docs#10): a line on the divider row below the name turned the
    // divider into `┼`.
    let input = "erDiagram
    direction LR
    CUSTOMER ||--o{ ORDER : places
    CUSTOMER {
        string name
        string custNumber
        string sector
    }
    ORDER ||--|{ LINE-ITEM : contains
    ORDER {
        int orderNumber
        string deliveryAddress
    }
    LINE-ITEM {
        string productCode
        int quantity
        float pricePerUnit
    }";
    let out = render(input);
    assert!(!out.contains('┼'), "{out}");
}
