//! Branch-lane topology parity tests for the gitgraph plugin
//!
//! Inputs are taken from (or modeled directly on) the mermaid docs at
//! packages/mermaid/src/docs/syntax/gitgraph.md. They verify mermaid's
//! defining gitgraph visual: one lane per branch, commits in sequence-order
//! slots, fork/merge elbows, lane labels, and lane ordering rules.

use figurehead::core::{Parser, Renderer};
use figurehead::plugins::gitgraph::{GitGraphDatabase, GitGraphParser, GitGraphRenderer};
use figurehead::{render, CharacterSet};

/// Index of the (glyph) line a branch lane starts on, found by its label
fn lane_line(output: &str, branch: &str) -> usize {
    output
        .lines()
        .position(|l| {
            l.starts_with(branch) && l[branch.len()..].chars().next().is_none_or(|c| c == ' ')
        })
        .unwrap_or_else(|| panic!("no lane labeled '{branch}' in:\n{output}"))
}

fn lane_content<'a>(output: &'a str, branch: &str) -> &'a str {
    output.lines().nth(lane_line(output, branch)).unwrap()
}

// =============================================================================
// Docs "Usage" example: fork out of main and merge back
// =============================================================================

const DOCS_BASIC: &str = r#"gitGraph
   commit
   commit
   branch develop
   checkout develop
   commit
   commit
   checkout main
   merge develop
   commit
   commit"#;

#[test]
fn test_each_branch_gets_its_own_lane() {
    let output = render(DOCS_BASIC).unwrap();
    let main_row = lane_line(&output, "main");
    let develop_row = lane_line(&output, "develop");
    assert!(main_row < develop_row, "main lane above develop:\n{output}");

    // main lane: 4 normal commits + the merge commit
    let main_line = lane_content(&output, "main");
    assert_eq!(main_line.matches('○').count(), 4, "{output}");
    assert_eq!(main_line.matches('◉').count(), 1, "{output}");

    // develop lane: exactly its own 2 commits
    let develop_line = lane_content(&output, "develop");
    assert_eq!(develop_line.matches('○').count(), 2, "{output}");
}

#[test]
fn test_fork_and_merge_elbows_drawn() {
    let output = render(DOCS_BASIC).unwrap();
    // Branch creation leaves the parent lane downward...
    assert!(output.contains('┬'), "fork tee expected:\n{output}");
    assert!(output.contains('└'), "fork corner expected:\n{output}");
    // ...and the merge edge elbows back up into the target lane
    assert!(output.contains('┘'), "merge corner expected:\n{output}");
    // Vertical elbow segments connect the lanes
    assert!(
        output.contains('│'),
        "lane-change vertical expected:\n{output}"
    );
}

#[test]
fn test_commits_advance_in_sequence_columns() {
    let output = render(DOCS_BASIC).unwrap();
    // c3/c4 (develop) sit in columns between c2 and the merge commit c5
    let main_line = lane_content(&output, "main");
    let develop_line = lane_content(&output, "develop");
    let merge_x = main_line.chars().position(|c| c == '◉').unwrap();
    let first_develop_x = develop_line.chars().position(|c| c == '○').unwrap();
    let last_main_before = main_line
        .chars()
        .take(first_develop_x)
        .filter(|&c| c == '○')
        .count();
    assert_eq!(last_main_before, 2, "c1 and c2 precede develop's commits");
    assert!(
        first_develop_x < merge_x,
        "develop commits placed before the merge column:\n{output}"
    );
}

// =============================================================================
// Branch ordering: order: attribute and mainBranchOrder (docs examples)
// =============================================================================

#[test]
fn test_branch_order_attribute_sorts_lanes() {
    // From docs: "Customizing branch ordering"
    let input = r#"gitGraph
   commit
   branch test1 order: 3
   branch test2 order: 2
   branch test3 order: 1"#;
    let output = render(input).unwrap();
    let rows: Vec<usize> = ["main", "test3", "test2", "test1"]
        .iter()
        .map(|b| lane_line(&output, b))
        .collect();
    assert!(
        rows.windows(2).all(|w| w[0] < w[1]),
        "lanes ordered main, test3, test2, test1:\n{output}"
    );
}

#[test]
fn test_unordered_branches_come_before_ordered() {
    // From docs: main first, unordered branches by appearance, then ordered
    let input = r#"gitGraph
   commit
   branch test1 order: 3
   branch test2
   branch test3
   branch test4 order: 1"#;
    let output = render(input).unwrap();
    let rows: Vec<usize> = ["main", "test2", "test3", "test4", "test1"]
        .iter()
        .map(|b| lane_line(&output, b))
        .collect();
    assert!(
        rows.windows(2).all(|w| w[0] < w[1]),
        "lane order main, test2, test3, test4, test1:\n{output}"
    );
}

#[test]
fn test_main_branch_order_config() {
    // From docs: mainBranchOrder: 2 pushes main between ordered branches
    let input = r#"---
config:
  gitGraph:
    mainBranchOrder: 2
---
gitGraph
   commit
   branch test1 order: 3
   branch test2
   branch test3 order: 1"#;
    let output = render(input).unwrap();
    let rows: Vec<usize> = ["test2", "test3", "main", "test1"]
        .iter()
        .map(|b| lane_line(&output, b))
        .collect();
    assert!(
        rows.windows(2).all(|w| w[0] < w[1]),
        "lane order test2, test3, main, test1:\n{output}"
    );
}

// =============================================================================
// showBranches config (docs example hides lane labels)
// =============================================================================

#[test]
fn test_show_branches_false_hides_lane_labels() {
    let input = r#"---
config:
  gitGraph:
    showBranches: false
---
gitGraph
   commit
   branch develop
   commit
   checkout main
   merge develop"#;
    let output = render(input).unwrap();
    assert!(!output.contains("main"), "{output}");
    assert!(!output.contains("develop"), "{output}");
    // The topology is still drawn on separate lanes
    assert!(output.contains('◉'), "{output}");
    assert!(output.contains('│'), "{output}");
}

// =============================================================================
// Cherry-pick lane placement (docs example)
// =============================================================================

#[test]
fn test_cherry_pick_glyph_lands_in_acting_branch_lane() {
    let input = r#"gitGraph
    commit id: "ZERO"
    branch develop
    branch release
    commit id:"A"
    checkout main
    commit id:"ONE"
    checkout develop
    commit id:"B"
    checkout main
    merge develop id:"MERGE"
    commit id:"TWO"
    checkout release
    cherry-pick id:"MERGE" parent:"B"
    commit id:"THREE"
    checkout develop
    commit id:"C""#;
    let output = render(input).unwrap();
    let release_line = lane_content(&output, "release");
    assert!(
        release_line.contains('◎'),
        "cherry-pick glyph on the release lane:\n{output}"
    );
    let main_line = lane_content(&output, "main");
    assert!(
        main_line.contains('◉'),
        "merge commit on the main lane:\n{output}"
    );
}

// =============================================================================
// The large "hidden branches" docs example: 7 branches, multiple merges
// =============================================================================

#[test]
fn test_docs_seven_branch_example_renders() {
    let input = r#"---
config:
  logLevel: 'debug'
  theme: 'base'
  gitGraph:
    showBranches: false
---
      gitGraph
        commit
        branch hotfix
        checkout hotfix
        commit
        branch develop
        checkout develop
        commit id:"ash" tag:"abc"
        branch featureB
        checkout featureB
        commit type:HIGHLIGHT
        checkout main
        checkout hotfix
        commit type:NORMAL
        checkout develop
        commit type:REVERSE
        checkout featureB
        commit
        checkout main
        merge hotfix
        checkout featureB
        commit
        checkout develop
        branch featureA
        commit
        checkout develop
        merge hotfix
        checkout featureA
        commit
        checkout featureB
        commit
        checkout develop
        merge featureA
        branch release
        checkout release
        commit
        checkout main
        commit
        checkout release
        merge main
        checkout develop"#;
    let output = render(input).unwrap();
    // showBranches: false — no lane labels
    assert!(!output.contains("featureB"), "{output}");
    assert!(!output.contains("hotfix"), "{output}");
    // Distinct commit type glyphs survive lane layout
    assert!(output.contains('■'), "HIGHLIGHT glyph:\n{output}");
    assert!(output.contains('⊗'), "REVERSE glyph:\n{output}");
    assert_eq!(output.matches('◉').count(), 4, "four merges:\n{output}");
    assert!(output.contains("[abc]"), "tag rendered:\n{output}");
}

// =============================================================================
// mainBranchName + merge tags (MetroLine docs example)
// =============================================================================

#[test]
fn test_metroline_example_renames_main_lane() {
    let input = r#"---
config:
  gitGraph:
    showBranches: true
    showCommitLabel: true
    mainBranchName: 'MetroLine1'
---
      gitGraph
        commit id:"NewYork"
        commit id:"Dallas"
        branch MetroLine2
        commit id:"LosAngeles"
        commit id:"Chicago"
        commit id:"Houston"
        branch MetroLine3
        commit id:"Phoenix"
        commit type: HIGHLIGHT id:"Denver"
        commit id:"Boston"
        checkout MetroLine1
        commit id:"Atlanta"
        merge MetroLine3
        commit id:"Miami"
        commit id:"Washington"
        merge MetroLine2 tag:"MY JUNCTION"
        commit id:"Boston"
        commit id:"Detroit"
        commit type:REVERSE id:"SanFrancisco""#;
    let output = render(input).unwrap();
    let l1 = lane_line(&output, "MetroLine1");
    let l2 = lane_line(&output, "MetroLine2");
    let l3 = lane_line(&output, "MetroLine3");
    assert!(l1 < l2 && l2 < l3, "creation-order lanes:\n{output}");
    assert!(output.contains("[MY JUNCTION]"), "{output}");
    // Both merges land on the renamed main lane
    assert_eq!(
        lane_content(&output, "MetroLine1").matches('◉').count(),
        2,
        "{output}"
    );
}

// =============================================================================
// TB / BT orientations transpose the lanes
// =============================================================================

#[test]
fn test_tb_orientation_lanes_are_columns() {
    let input = r#"gitGraph TB:
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   merge develop"#;
    let output = render(input).unwrap();
    let first_line = output.lines().next().unwrap();
    assert!(
        first_line.contains("main") && first_line.contains("develop"),
        "TB shows branch names as column headers:\n{output}"
    );
    // main's column is left of develop's
    assert!(
        first_line.find("main").unwrap() < first_line.find("develop").unwrap(),
        "{output}"
    );
    // Commits stack downward: A above B above the merge
    let a = output.find("A").unwrap();
    let b = output.find("B").unwrap();
    let merge = output.find('◉').unwrap();
    assert!(a < b && b < merge, "sequence flows downward:\n{output}");
}

#[test]
fn test_bt_orientation_newest_commit_on_top() {
    let input = r#"gitGraph BT:
   commit id: "old"
   branch develop
   commit id: "fresh"
   checkout main
   merge develop"#;
    let output = render(input).unwrap();
    let merge = output.find('◉').unwrap();
    let fresh = output.find("fresh").unwrap();
    let old = output.find("old").unwrap();
    assert!(
        merge < fresh && fresh < old,
        "BT stacks newest first:\n{output}"
    );
}

// =============================================================================
// CharacterSet: lane topology in pure ASCII
// =============================================================================

#[test]
fn test_ascii_charset_lane_rendering() {
    let parser = GitGraphParser::new();
    let mut db = GitGraphDatabase::new();
    parser.parse(DOCS_BASIC, &mut db).unwrap();
    let output = GitGraphRenderer::with_style(CharacterSet::Ascii)
        .render(&db)
        .unwrap();

    assert!(output.contains('*'), "ascii commit glyph:\n{output}");
    assert!(output.contains('@'), "ascii merge glyph:\n{output}");
    assert!(output.contains('|'), "ascii vertical:\n{output}");
    assert!(output.contains('+'), "ascii junction:\n{output}");
    assert!(
        output.chars().all(|c| c.is_ascii()),
        "no unicode in ascii mode:\n{output}"
    );
}

// =============================================================================
// Branches without commits still get labeled lanes
// =============================================================================

#[test]
fn test_empty_branch_still_gets_a_lane() {
    let input = "gitGraph\n   commit\n   branch develop";
    let output = render(input).unwrap();
    assert!(output.contains("develop"), "{output}");
    assert!(lane_line(&output, "main") < lane_line(&output, "develop"));
}
