//! Layout rules that each text drawing must obey, whatever the layout engine.
//!
//! A. The inside of a node box holds only its label and padding.
//! B. Each edge label and cardinality appears in full, as often as in the source.
//! C. A subgraph box does not overlap a node that is outside the subgraph.

const FLOWCHART: &str = include_str!("../../../samples/01_flowchart.mmd");
const CLASS: &str = include_str!("../../../samples/03_class.mmd");
const STATE: &str = include_str!("../../../samples/04_state.mmd");
const ER: &str = include_str!("../../../samples/05_er.mmd");
const C4: &str = include_str!("../../../samples/22_c4.mmd");

struct Drawing {
    text: String,
    grid: Vec<Vec<char>>,
}

/// A box as `[top, bottom, left, right]`. All four sides are part of the box.
type Rect = [usize; 4];

fn draw(source: &str) -> Drawing {
    read(figurehead::render(source).expect("the source must render"))
}

fn read(text: String) -> Drawing {
    let width = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    let pad = |l: &str| format!("{l:width$}").chars().collect();
    let grid = text.lines().map(pad).collect();
    Drawing { text, grid }
}

/// A label can touch a blank or a line character, but not other text.
fn is_text(c: char) -> bool {
    c.is_alphanumeric() || (c.is_ascii() && !" |-+/\\<>=".contains(c))
}

/// Returns the first and last column of the run without blanks that holds `left..=right`.
fn run(row: &[char], left: usize, right: usize) -> Option<(usize, usize)> {
    if row[left..=right].contains(&' ') {
        return None;
    }
    let before = row[..left].iter().rev().take_while(|&&c| c != ' ').count();
    let after = row[right..].iter().take_while(|&&c| c != ' ').count();
    Some((left - before, right + after - 1))
}

impl Drawing {
    /// Finds the row and column of each full copy of `label` that does not join other text.
    // Limit: the check needs each label on one row.
    fn find(&self, label: &str) -> Vec<(usize, usize)> {
        let label: Vec<char> = label.chars().collect();
        let mut found = Vec::new();
        for (y, row) in self.grid.iter().enumerate() {
            for (x, cells) in row.windows(label.len()).enumerate() {
                let joined = (x > 0 && is_text(row[x - 1]))
                    || row.get(x + label.len()).is_some_and(|&c| is_text(c));
                if cells == label && !joined {
                    found.push((y, x));
                }
            }
        }
        found
    }

    fn find_one(&self, label: &str) -> (usize, usize) {
        let found = self.find(label);
        let text = &self.text;
        assert_eq!(found.len(), 1, "copies of node label `{label}` in:\n{text}");
        found[0]
    }

    /// Reads the box around a node label from its top and bottom borders.
    // Limit: the node has one text row, and each border covers the label without a gap.
    // Limit: the check can accept a line that covers the label above or below it as a border.
    // A line can touch a corner. If lines or a subgraph border touch both corners on one
    // side, the box is too wide. Do not use trapezoids, because their borders differ in width.
    fn node(&self, label: &str) -> Rect {
        let (y, left) = self.find_one(label);
        let right = left + label.chars().count() - 1;
        let border = |row: usize| run(&self.grid[row], left, right).map(|cols| (row, cols));
        let top = (0..y).rev().find_map(border);
        let bottom = (y + 1..self.grid.len()).find_map(border);
        let (Some((top, (l1, r1))), Some((bottom, (l2, r2)))) = (top, bottom) else {
            panic!("cannot read the box of `{label}`:\n{}", self.text);
        };
        let through = (l1 < l2 && r1 > r2) || (l1 > l2 && r1 < r2);
        assert!(!through, "a line goes through `{label}`:\n{}", self.text);
        [top, bottom, l1.max(l2), r1.min(r2)]
    }

    /// Reads a subgraph box from its title row down to its full bottom border.
    // Limit: the title is on the top border or between the side borders. No line touches
    // the ends of the title row or is between the title and a side border. The bottom
    // border has no gap, and no line touches its corners. A row without blanks directly
    // above the title counts as the top border.
    fn subgraph(&self, title: &str, inside: &[&str]) -> Rect {
        let (top, start) = self.find_one(title);
        let row = &self.grid[top];
        let end = start + title.chars().count();
        let l = row[..start].iter().rposition(|&c| c != ' ');
        let r = row[end..].iter().position(|&c| c != ' ');
        let (Some(l), Some(r)) = (l, r.map(|n| end + n)) else {
            panic!("cannot read the sides of `{title}`:\n{}", self.text);
        };
        let (left, right) = (run(row, l, l).unwrap().0, run(row, r, r).unwrap().1);
        let mut below = top;
        for label in inside {
            let node @ [t, b, l, r] = self.node(label);
            assert!(
                top < t && left < l && r < right,
                "cannot read `{title}`, `{label}` {node:?} is not inside:\n{}",
                self.text
            );
            below = below.max(b);
        }
        let bottom = (below + 1..self.grid.len())
            .find(|&y| !self.grid[y][left..=right].contains(&' '))
            .unwrap_or_else(|| panic!("cannot read the bottom of `{title}`:\n{}", self.text));
        assert_eq!(
            run(&self.grid[bottom], left, right),
            Some((left, right)),
            "cannot read the sides of `{title}`:\n{}",
            self.text
        );
        let above = top
            .checked_sub(1)
            .filter(|&y| !self.grid[y][left..=right].contains(&' '));
        [above.unwrap_or(top), bottom, left, right]
    }

    /// Checks rule A.
    // Limit: do not use shapes with marks in their inside columns, such as subroutines
    // and parallelograms. Use labels of two characters or more.
    fn check_nodes(&self, labels: &[&str]) {
        for label in labels {
            let [top, bottom, left, right] = self.node(label);
            let rows = self.grid[top + 1..bottom].iter();
            let inside: String = rows.flat_map(|row| &row[left + 1..right]).collect();
            assert_eq!(inside.trim(), *label, "rule A in:\n{}", self.text);
        }
    }

    /// Checks rule B. Repeat a label in `expected` as often as the source has it.
    // Limit: the check does not connect a label to its edge. Do not use node text as a label.
    // Limit: a line can touch a label end, because the class control correctly has `1──0..*`.
    fn check_labels(&self, expected: &[&str]) {
        let mut errors = String::new();
        for label in expected {
            let want = expected.iter().filter(|e| *e == label).count();
            let found = self.find(label).len();
            let error = format!("rule B: expected {want} of `{label}`, found {found}\n");
            if found != want && !errors.contains(&error) {
                errors += &error;
            }
        }
        assert!(errors.is_empty(), "{errors}{}", self.text);
    }

    /// Checks rule C. A shared border cell is an overlap.
    fn check_subgraph(&self, title: &str, inside: &[&str], outside: &[&str]) {
        let group @ [top, bottom, left, right] = self.subgraph(title, inside);
        for label in outside {
            let node @ [t, b, l, r] = self.node(label);
            assert!(
                b < top || bottom < t || r < left || right < l,
                "rule C: `{title}` {group:?} overlaps `{label}` {node:?}:\n{}",
                self.text
            );
        }
    }
}

// Controls. These drawings obey the rules today.

#[test]
fn control_flowchart_loop() {
    let d = draw("flowchart TD\nA{Valid?} -->|Yes| B[Go]\nA -->|No| C[Fix]\nC --> A");
    d.check_nodes(&["Valid?", "Go", "Fix"]);
    d.check_labels(&["Yes", "No"]);
}

#[test]
fn control_cylinder() {
    draw("flowchart TD\nA[Load] --> B[(Database)] --> C[Done]").check_nodes(&["Database"]);
}

#[test]
fn control_two_classes() {
    let d = draw("classDiagram\nOwner \"1\" o-- \"0..*\" Animal : owns");
    d.check_labels(&["1", "0..*", "owns"]);
}

#[test]
fn control_one_er_relationship() {
    draw("erDiagram\nA ||--|{ C : x").check_labels(&["1", "1..N", "x"]);
}

#[test]
fn control_c4_relationship() {
    let d =
        draw("C4Context\nPerson(a, Ann)\nPerson(b, Bob)\nRel(a, b, \"Uses the web\", \"HTTPS\")");
    d.check_labels(&["Uses the web", "[HTTPS]"]);
}

#[test]
fn control_subgraph() {
    let body = "subgraph Group\nInner --> Second\nend\nSecond --> Outside";
    for direction in ["TD", "LR"] {
        let d = draw(&format!("flowchart {direction}\n{body}"));
        d.check_nodes(&["Inner", "Second", "Outside"]);
        d.check_subgraph("Group", &["Inner", "Second"], &["Outside"]);
    }
}

// Lines cross in this sample, but it obeys the three rules.
#[test]
fn control_state_sample() {
    let d = draw(STATE);
    let inside = ["Loading", "Active", "Saving"];
    let outside = ["Idle", "Paused", "Crashed"];
    d.check_nodes(&inside);
    d.check_nodes(&outside);
    d.check_subgraph("Running", &inside, &outside);
    d.check_labels(&["start", "pause", "resume", "stop", "panic"]);
    d.check_labels(&["loaded", "save", "done"]);
}

// Bad drawings. Each one must fail its check.

#[test]
#[should_panic(expected = "a line goes through `Database`")]
fn rejects_line_above_node_label() {
    let text = "
   ╭────────────╮
───┼────────────┼──▶
   │  Database  │
   ╰────────────╯";
    read(text.into()).check_nodes(&["Database"]);
}

#[test]
#[should_panic(expected = "cannot read the sides of `Group`")]
fn rejects_line_as_subgraph_side() {
    let text = "
┌──────────────────┐
│ Group     │      │
│ ┌───────┐ │   ┌─────┐
│ │ Inner │ │   │ Out │
│ └───────┘ │   └─────┘
└──────────────────┘";
    read(text.into()).check_subgraph("Group", &["Inner"], &["Out"]);
}

#[test]
#[should_panic(expected = "rule C: `Group`")]
fn rejects_node_on_subgraph_top_border() {
    let text = "
               ┌─────┐
               │ Out │
┌──────────────└─────┘
│ Group            │
│ ┌───────┐        │
│ │ Inner │        │
│ └───────┘        │
└──────────────────┘";
    read(text.into()).check_subgraph("Group", &["Inner"], &["Out"]);
}

// Known defects. After a fix, remove the `ignore` line of its test.

#[test]
#[ignore = "known layout defect: a line goes through the Database node"]
fn flowchart_sample_nodes() {
    let d = draw(FLOWCHART);
    d.check_nodes(&["Start", "Authenticated?", "Load Dashboard", "Valid?"]);
    d.check_nodes(&["API Gateway", "Render Page", "Done", "Database"]);
}

#[test]
#[ignore = "known layout defect: the second Yes edge label is missing"]
fn flowchart_sample_labels() {
    draw(FLOWCHART).check_labels(&["Yes", "Yes", "No", "No"]);
}

#[test]
#[ignore = "known layout defect: the Backend border overlaps the Valid? node"]
fn flowchart_sample_subgraph() {
    let inside = ["Database", "Cache Layer", "API Gateway"];
    let d = draw(FLOWCHART);
    d.check_subgraph("Backend", &inside, &["Start", "Authenticated?", "Done"]);
    d.check_subgraph("Backend", &inside, &["Load Dashboard", "Login Form"]);
    d.check_subgraph("Backend", &inside, &["Render Page", "Valid?"]);
}

#[test]
#[ignore = "known layout defect: 0..N overwrites 1..N at entity C"]
fn er_shared_entity_labels() {
    let d = draw("erDiagram\nA ||--|{ C : x\nB ||--o{ C : y");
    d.check_labels(&["1", "1", "1..N", "0..N", "x", "y"]);
}

#[test]
#[ignore = "known layout defect: 0..N overwrites 1..N at LINE-ITEM"]
fn er_sample_labels() {
    let d = draw(ER);
    d.check_labels(&["1", "1", "1", "1..N", "0..N", "0..N"]);
    d.check_labels(&["places", "contains", "ordered in"]);
}

#[test]
#[ignore = "known layout defect: the Owner cardinality 1 is missing"]
fn class_sample_labels() {
    draw(CLASS).check_labels(&["1", "0..*", "owns"]);
}

// A correct drawing can put the technology on its own row, so it is a separate label.
#[test]
#[ignore = "known layout defect: line characters replace the space in Sends e-mails"]
fn c4_sample_labels() {
    let d = draw(C4);
    d.check_labels(&["Uses", "Reads and writes", "[XML/HTTPS]"]);
    d.check_labels(&["Sends e-mails", "[SMTP]"]);
}
