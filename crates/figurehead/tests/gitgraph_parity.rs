//! Mermaid feature-parity integration tests for the gitgraph plugin
//!
//! Each test uses syntax taken from (or modeled directly on) the mermaid
//! docs at packages/mermaid/src/docs/syntax/gitgraph.md and the
//! gitGraph.langium grammar.

use figurehead::core::{Database, Direction, Parser, Renderer};
use figurehead::plugins::gitgraph::{
    CommitType, GitGraphDatabase, GitGraphParser, GitGraphRenderer,
};
use figurehead::{render, CharacterSet};

fn parse(input: &str) -> anyhow::Result<GitGraphDatabase> {
    let parser = GitGraphParser::new();
    let mut db = GitGraphDatabase::new();
    parser.parse(input, &mut db)?;
    Ok(db)
}

// =============================================================================
// Orientation: gitGraph LR: / TB: / BT: header suffix
// =============================================================================

#[test]
fn test_orientation_suffix_lr() {
    let db = parse("gitGraph LR:\n   commit\n   commit").unwrap();
    assert_eq!(db.direction(), Direction::LeftRight);
}

#[test]
fn test_orientation_suffix_tb() {
    // From docs: gitGraph TB: renders commits vertically
    let db = parse("gitGraph TB:\n   commit\n   commit\n   commit").unwrap();
    assert_eq!(db.direction(), Direction::TopDown);

    let output = render("gitGraph TB:\n   commit\n   commit").unwrap();
    // Vertical rendering: commits on separate lines connected by |
    assert!(output.contains('│') || output.contains('|'));
}

#[test]
fn test_orientation_suffix_bt() {
    let db = parse("gitGraph BT:\n   commit\n   commit").unwrap();
    assert_eq!(db.direction(), Direction::BottomUp);

    // BT renders with the newest commit on top
    let output = render("gitGraph BT:\n   commit id: \"old\"\n   commit id: \"new\"").unwrap();
    let old_pos = output.find("old").unwrap();
    let new_pos = output.find("new").unwrap();
    assert!(new_pos < old_pos, "BT should place newest commit first");
}

#[test]
fn test_default_orientation_is_lr() {
    // Mermaid's default gitGraph orientation is LR, not TD
    let db = parse("gitGraph\n   commit\n   commit").unwrap();
    assert_eq!(db.direction(), Direction::LeftRight);
}

// =============================================================================
// Merge with id:/tag:/type: attributes (was a parse break)
// =============================================================================

#[test]
fn test_merge_with_all_attributes() {
    // From docs: merge develop id: "customID" tag: "customTag" type: REVERSE
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   commit id: "C"
   merge develop id: "customID" tag: "customTag" type: REVERSE"#;
    let db = parse(input).unwrap();

    // The merge commit must exist with its custom id (previously the whole
    // merge was silently dropped)
    assert!(db.has_node("customID"));
    let meta = db.commit_meta("customID").unwrap();
    assert_eq!(meta.tags, vec!["customTag".to_string()]);
    // type: REVERSE overrides the merge glyph
    assert_eq!(meta.commit_type, CommitType::Reverse);

    // Merge commit has two parents: current head C and develop head B
    assert_eq!(db.in_degree("customID"), 2);
    assert!(db.predecessors("customID").contains(&"B"));
    assert!(db.predecessors("customID").contains(&"C"));

    let output = render(input).unwrap();
    assert!(output.contains("[customTag]"));
}

#[test]
fn test_merge_bare_still_works() {
    let input = r#"gitGraph
   commit
   branch develop
   checkout develop
   commit
   checkout main
   merge develop"#;
    let db = parse(input).unwrap();
    // 2 commits + merge commit
    assert_eq!(db.node_count(), 3);
    // Merge commit renders with the distinct merge glyph
    let output = render(input).unwrap();
    assert!(output.contains('◉'));
}

// =============================================================================
// Commit types NORMAL / REVERSE / HIGHLIGHT rendered as distinct glyphs
// =============================================================================

#[test]
fn test_commit_types_distinct_glyphs_unicode() {
    // From docs
    let input = r#"gitGraph
   commit id: "Normal"
   commit id: "Reverse" type: REVERSE
   commit id: "Highlight" type: HIGHLIGHT"#;
    let output = render(input).unwrap();
    assert!(output.contains('○'), "NORMAL commit glyph:\n{output}");
    assert!(output.contains('⊗'), "REVERSE commit glyph:\n{output}");
    assert!(output.contains('■'), "HIGHLIGHT commit glyph:\n{output}");
}

#[test]
fn test_commit_types_distinct_glyphs_ascii() {
    let input = r#"gitGraph
   commit id: "Normal"
   commit id: "Reverse" type: REVERSE
   commit id: "Highlight" type: HIGHLIGHT"#;
    let db = parse(input).unwrap();
    let renderer = GitGraphRenderer::with_style(CharacterSet::Ascii);
    let output = renderer.render(&db).unwrap();
    assert!(output.contains('*'), "NORMAL ascii glyph:\n{output}");
    assert!(output.contains('x'), "REVERSE ascii glyph:\n{output}");
    assert!(output.contains('#'), "HIGHLIGHT ascii glyph:\n{output}");
    // CharacterSet must be respected: no unicode glyphs in ascii mode
    assert!(!output.contains('○') && !output.contains('⊗') && !output.contains('■'));
}

// =============================================================================
// Commit tags rendered as [tag] labels
// =============================================================================

#[test]
fn test_commit_tag_rendered() {
    // From docs: commit id: "Normal" tag: "v1.0.0"
    let output = render("gitGraph\n   commit id: \"Normal\" tag: \"v1.0.0\"").unwrap();
    assert!(output.contains("Normal"));
    assert!(output.contains("[v1.0.0]"));
}

#[test]
fn test_multiple_tags_rendered() {
    let output = render("gitGraph\n   commit tag: \"v1.0\" tag: \"rc1\"").unwrap();
    assert!(output.contains("[v1.0]"));
    assert!(output.contains("[rc1]"));
}

// =============================================================================
// Spurious branch pseudo-node fix
// =============================================================================

#[test]
fn test_branch_statement_creates_no_commit_node() {
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B""#;
    let db = parse(input).unwrap();
    // Exactly the two real commits; no "branch_develop" pseudo-node
    assert_eq!(db.node_count(), 2);
    assert!(!db.has_node("branch_develop"));

    // The branch name appears exactly once, as a lane label — not as an
    // extra commit glyph in the graph
    let output = render(input).unwrap();
    assert_eq!(output.matches("develop").count(), 1);
    assert_eq!(
        output.matches('○').count(),
        2,
        "exactly two commit glyphs:\n{output}"
    );
}

// =============================================================================
// Branch fork edge (first commit on a new branch connects to fork point)
// =============================================================================

#[test]
fn test_branch_first_commit_links_to_fork_point() {
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B""#;
    let db = parse(input).unwrap();
    assert!(db.predecessors("B").contains(&"A"));
}

// =============================================================================
// cherry-pick with validations
// =============================================================================

#[test]
fn test_cherry_pick_docs_example() {
    // Exact example from the mermaid docs (cherry-pick of a merge commit)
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
    let db = parse(input).unwrap();
    // A cherry-pick commit exists, tagged with its source
    let tagged = db
        .nodes()
        .find(|n| {
            db.commit_meta(&n.id)
                .map(|m| m.tags.iter().any(|t| t == "cherry-pick:MERGE|parent:B"))
                .unwrap_or(false)
        })
        .expect("cherry-pick commit should exist");
    assert_eq!(
        db.commit_meta(&tagged.id).unwrap().commit_type,
        CommitType::CherryPick
    );

    let output = render(input).unwrap();
    assert!(output.contains("cherry-pick:MERGE"));
}

#[test]
fn test_cherry_pick_simple() {
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   commit id: "C"
   cherry-pick id: "B""#;
    let db = parse(input).unwrap();
    let picked = db
        .nodes()
        .find(|n| {
            db.commit_meta(&n.id)
                .map(|m| m.tags.iter().any(|t| t == "cherry-pick:B"))
                .unwrap_or(false)
        })
        .expect("cherry-pick commit should exist");
    // Cherry-pick has two parents: current head C and source B
    assert!(db.predecessors(&picked.id).contains(&"C"));
    assert!(db.predecessors(&picked.id).contains(&"B"));
}

#[test]
fn test_cherry_pick_source_must_exist() {
    let err = parse("gitGraph\n   commit\n   cherry-pick id: \"nope\"").unwrap_err();
    assert!(err.to_string().contains("Source commit id should exist"));
}

#[test]
fn test_cherry_pick_requires_id() {
    let err = parse("gitGraph\n   commit\n   cherry-pick").unwrap_err();
    assert!(err.to_string().contains("Source commit id should exist"));
}

#[test]
fn test_cherry_pick_same_branch_errors() {
    let err =
        parse("gitGraph\n   commit id: \"A\"\n   commit\n   cherry-pick id: \"A\"").unwrap_err();
    assert!(err.to_string().contains("already on current branch"));
}

#[test]
fn test_cherry_pick_merge_commit_requires_parent() {
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   commit id: "C"
   merge develop id: "M"
   branch release
   commit id: "R"
   cherry-pick id: "M""#;
    let err = parse(input).unwrap_err();
    assert!(err
        .to_string()
        .contains("an immediate parent commit must be specified"));
}

#[test]
fn test_cherry_pick_invalid_parent_errors() {
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   commit id: "C"
   cherry-pick id: "B" parent: "C""#;
    let err = parse(input).unwrap_err();
    assert!(err.to_string().contains("not an immediate parent"));
}

#[test]
fn test_cherry_pick_empty_current_branch_errors() {
    // "empty" is created before any commit exists, so its head is null —
    // matching mermaid, cherry-picking onto it must fail
    let input = r#"gitGraph
   branch empty
   checkout main
   commit id: "A"
   checkout empty
   cherry-pick id: "A""#;
    let err = parse(input).unwrap_err();
    assert!(err.to_string().contains("has no commits"));
}

// =============================================================================
// branch order: attribute (previously corrupted the branch name)
// =============================================================================

#[test]
fn test_branch_order_attribute_does_not_corrupt_name() {
    // From docs: unordered vs ordered branches
    let input = r#"gitGraph
   commit
   branch test1 order: 3
   branch test2 order: 2
   branch test3 order: 1
   checkout test1
   commit"#;
    let db = parse(input).unwrap();
    assert_eq!(db.node_count(), 2); // checkout test1 must succeed
}

// =============================================================================
// commit msg attribute / bare message string
// =============================================================================

#[test]
fn test_commit_msg_attribute() {
    let db = parse("gitGraph\n   commit msg: \"fix bug\"").unwrap();
    assert_eq!(db.node_count(), 1);
    let meta = db.commit_meta("c1").unwrap();
    assert_eq!(meta.message.as_deref(), Some("fix bug"));
}

#[test]
fn test_commit_bare_message_string() {
    // Grammar: 'msg:'? message=STRING
    let db = parse("gitGraph\n   commit \"fix bug\"").unwrap();
    assert_eq!(db.node_count(), 1);
    let meta = db.commit_meta("c1").unwrap();
    assert_eq!(meta.message.as_deref(), Some("fix bug"));
}

#[test]
fn test_commit_msg_cannot_collide_with_attribute_scanning() {
    // The message contains "tag:" and "id:" — a substring scanner would break
    let db = parse("gitGraph\n   commit msg: \"see tag: v9 and id: x\"").unwrap();
    assert_eq!(db.node_count(), 1);
    assert!(db.has_node("c1"));
    assert!(db.commit_meta("c1").unwrap().tags.is_empty());
}

// =============================================================================
// Mermaid error semantics
// =============================================================================

#[test]
fn test_error_checkout_unknown_branch() {
    let err = parse("gitGraph\n   commit\n   checkout doesNotExist").unwrap_err();
    assert!(err.to_string().contains("not yet created"));
}

#[test]
fn test_error_duplicate_branch() {
    let err = parse("gitGraph\n   commit\n   branch main").unwrap_err();
    assert!(err.to_string().contains("existing branch"));
}

#[test]
fn test_error_merge_self() {
    let err = parse("gitGraph\n   commit\n   merge main").unwrap_err();
    assert!(err.to_string().contains("itself"));
}

#[test]
fn test_error_merge_unknown_branch() {
    let err = parse("gitGraph\n   commit\n   merge ghost").unwrap_err();
    assert!(err.to_string().contains("does not exist"));
}

#[test]
fn test_error_merge_branch_without_commits() {
    let input = r#"gitGraph
   commit
   branch develop
   checkout main
   merge develop"#;
    let err = parse(input).unwrap_err();
    // develop's head equals main's head (no commits since fork)
    assert!(err.to_string().contains("same head"));
}

#[test]
fn test_error_merge_current_branch_without_commits() {
    let input = r#"gitGraph
   branch develop
   commit
   checkout main
   checkout develop
   merge main"#;
    let err = parse(input).unwrap_err();
    assert!(err.to_string().contains("has no commits"));
}

#[test]
fn test_error_merge_duplicate_custom_id() {
    let input = r#"gitGraph
   commit id: "A"
   branch develop
   commit id: "B"
   checkout main
   commit id: "C"
   merge develop id: "A""#;
    let err = parse(input).unwrap_err();
    assert!(err.to_string().contains("already exists"));
}

// =============================================================================
// Frontmatter config and title
// =============================================================================

#[test]
fn test_frontmatter_title_rendered() {
    let input = "---\ntitle: Example Git diagram\n---\ngitGraph\n   commit\n   commit";
    let output = render(input).unwrap();
    assert!(output.contains("Example Git diagram"));
}

#[test]
fn test_frontmatter_main_branch_name() {
    // From docs: customize the main branch name
    let input = r#"---
config:
  gitGraph:
    mainBranchName: 'MetroLine1'
---
gitGraph
   commit id: "NewYork"
   branch MetroLine2
   commit id: "Paris"
   checkout MetroLine1
   commit id: "Berlin""#;
    let db = parse(input).unwrap();
    assert_eq!(db.node_count(), 3);
    assert_eq!(
        db.commit_meta("Berlin").unwrap().branch.as_deref(),
        Some("MetroLine1")
    );
}

#[test]
fn test_frontmatter_show_commit_label_false() {
    let input = "---\nconfig:\n  gitGraph:\n    showCommitLabel: false\n---\ngitGraph\n   commit id: \"Hidden\" tag: \"v1\"";
    let output = render(input).unwrap();
    assert!(
        !output.contains("Hidden"),
        "label must be hidden:\n{output}"
    );
    // Tags are still rendered
    assert!(output.contains("[v1]"));
}

#[test]
fn test_frontmatter_parallel_commits_tolerated() {
    let input =
        "---\nconfig:\n  gitGraph:\n    parallelCommits: true\n---\ngitGraph\n   commit\n   commit";
    let output = render(input).unwrap();
    assert!(!output.is_empty());
}

#[test]
fn test_frontmatter_theme_tolerated() {
    // Themes are meaningless in a terminal: parse-and-ignore
    let input = "---\nconfig:\n  theme: 'forest'\n  themeVariables:\n    git0: '#ff0000'\n---\ngitGraph\n   commit\n   commit";
    let output = render(input).unwrap();
    assert!(!output.is_empty());
}

#[test]
fn test_init_directive_main_branch_name() {
    let input = "%%{init: {'gitGraph': {'mainBranchName': 'trunk'}}}%%\ngitGraph\n   commit\n   branch dev\n   checkout trunk\n   commit";
    let db = parse(input).unwrap();
    assert_eq!(db.node_count(), 2);
    assert_eq!(
        db.commit_meta("c1").unwrap().branch.as_deref(),
        Some("trunk")
    );
}

// =============================================================================
// Input tolerance: comments, CRLF, indentation, accessibility statements
// =============================================================================

#[test]
fn test_percent_comments_blank_lines_and_crlf() {
    let input = "gitGraph\r\n\r\n%% a comment line\r\n   commit\r\n\r\n   commit\r\n";
    let db = parse(input).unwrap();
    assert_eq!(db.node_count(), 2);
}

#[test]
fn test_acc_title_and_descr_ignored() {
    let input =
        "gitGraph\n   accTitle: My access title\n   accDescr: My description\n   commit\n   commit";
    let db = parse(input).unwrap();
    assert_eq!(db.node_count(), 2);
}

#[test]
fn test_gitgraph_colon_header_variant() {
    let db = parse("gitGraph:\n   commit\n   commit").unwrap();
    assert_eq!(db.node_count(), 2);
}

#[test]
fn test_quoted_branch_name() {
    // Docs: a branch name that could be confused for a keyword must be quoted
    let input = "gitGraph\n   commit\n   branch \"cherry-pick\"\n   commit";
    let db = parse(input).unwrap();
    assert_eq!(db.node_count(), 2);
    assert_eq!(
        db.commit_meta("c2").unwrap().branch.as_deref(),
        Some("cherry-pick")
    );
}

// =============================================================================
// Deterministic ordering (temporal placement)
// =============================================================================

#[test]
fn test_commits_render_in_statement_order() {
    let input = r#"gitGraph
   commit id: "zeta"
   commit id: "alpha"
   commit id: "mid""#;
    let output = render(input).unwrap();
    let zeta = output.find("zeta").unwrap();
    let alpha = output.find("alpha").unwrap();
    let mid = output.find("mid").unwrap();
    assert!(
        zeta < alpha && alpha < mid,
        "statement order preserved:\n{output}"
    );
}

#[test]
fn test_multi_branch_docs_style_example_renders() {
    // Multi-branch example modeled on the docs; must render without pseudo
    // nodes and with the merge glyph
    let input = r#"gitGraph
   commit id: "init"
   branch feature
   checkout feature
   commit id: "feat-1"
   commit id: "feat-2"
   checkout main
   commit id: "hotfix"
   merge feature tag: "v1.1.0""#;
    let output = render(input).unwrap();
    assert!(output.contains("init"));
    assert!(output.contains("feat-1"));
    assert!(output.contains("[v1.1.0]"));
    assert!(output.contains('◉'));
    assert!(!output.contains("feature\n"), "no branch pseudo-node");
}

#[test]
fn accessibility_block_text_is_not_a_statement() {
    let with_block = "gitGraph\naccDescr {\ncommit to this\nbranch no\n}\ncommit id: \"one\"";
    let without_block = "gitGraph\ncommit id: \"one\"";
    assert_eq!(
        figurehead::render(with_block).unwrap(),
        figurehead::render(without_block).unwrap()
    );
}

// =============================================================================
// A repeated commit ID (gitGraphAst.ts `commit`): Mermaid replaces the record
// under the ID and gives it a new `seq`. Thus the commit takes the new parent,
// the new branch and the last position. Its children keep the link to the ID.
// =============================================================================

#[test]
fn test_repeated_commit_id_later_on_another_branch() {
    let input =
        "gitGraph\n  commit id: \"A\"\n  commit id: \"B\"\n  branch x\n  commit id: \"A\"\n";
    let db = parse(input).unwrap();
    assert_eq!(db.commit_sequence(), ["B", "A"]);
    assert_eq!(db.branch_of("A"), "x");
    assert_eq!(db.predecessors("A"), ["B"]);
    assert_eq!(db.predecessors("B"), ["A"]);

    let output = render(input).unwrap();
    assert_eq!(output.matches('A').count(), 1, "{output}");
    let (b, a) = (output.find('B').unwrap(), output.find('A').unwrap());
    assert!(b < a, "A is after B:\n{output}");
}

#[test]
fn test_repeated_commit_id_directly_after_the_first_copy() {
    let input =
        "gitGraph\n  commit id: \"A\"\n  commit id: \"A\" tag: \"v2\"\n  commit id: \"C\"\n";
    let db = parse(input).unwrap();
    assert_eq!(db.commit_sequence(), ["A", "C"]);
    assert!(db.predecessors("A").is_empty(), "no edge A -> A");
    assert_eq!(db.edge_count(), 1);
    assert_eq!(db.commit_meta("A").unwrap().tags, ["v2"]);

    let output = render(input).unwrap();
    assert_eq!(output.matches('A').count(), 1, "{output}");
    assert!(output.contains("v2"), "{output}");
}

/// The merge commit M has the repeated commit Bo as its second parent. Bo is
/// now after M on the same lane, so Mermaid draws a backward arrow.
const BACKWARD_MERGE: &str = "gitGraph\n  commit id:\"N\"\n  branch dev\n  commit id:\"Bo\"\n  checkout main\n  merge dev id:\"M\"\n  commit id:\"Bo\"\n";

#[test]
fn test_merge_from_a_later_commit_on_the_same_lane_is_drawn_lr() {
    let output = render(BACKWARD_MERGE).unwrap();
    let lines: Vec<&str> = output.lines().collect();
    // Lane row, label row, then the row of the backward link.
    assert!(lines[2].contains('└') && lines[2].contains('┘'), "{output}");
}

#[test]
fn test_merge_from_a_later_commit_on_the_same_lane_is_drawn_tb() {
    let input = BACKWARD_MERGE.replace("gitGraph\n", "gitGraph TB:\n");
    let db = parse(&input).unwrap();
    let output = GitGraphRenderer::new().render(&db).unwrap();
    let corners = ['┌', '└'];
    assert_eq!(
        output.chars().filter(|c| corners.contains(c)).count(),
        2,
        "{output}"
    );
}

#[test]
fn test_title_statement_sets_the_title_and_accessibility_text_does_not() {
    let input =
        "---\ntitle: Old\n---\ngitGraph\n  title New\n  accDescr {\n  title Wrong\n  }\n  commit\n";
    let db = parse(input).unwrap();
    assert_eq!(db.title(), Some("New"));
}

/// X is repeated later on dev and is the second parent of the earlier merge
/// commit c1. The backward link must not run through D1 on the dev lane.
const BACKWARD_FROM_OTHER_LANE: &str = "gitGraph\n  commit id:\"A\"\n  branch dev\n  commit id:\"X\"\n  checkout main\n  merge dev id:\"c1\"\n  checkout dev\n  commit id:\"D1\"\n  commit id:\"X\"\n";

fn link_cells(input: &str, from: &str, to: &str) -> (Vec<(usize, usize)>, (usize, usize)) {
    use figurehead::core::LayoutAlgorithm;
    use figurehead::plugins::gitgraph::GitGraphLayoutAlgorithm;
    let db = parse(input).unwrap();
    let layout = GitGraphLayoutAlgorithm::new().layout(&db).unwrap();
    let edge = layout
        .edges
        .iter()
        .find(|e| e.from_id == from && e.to_id == to)
        .unwrap();
    let mut cells = Vec::new();
    for pair in edge.waypoints.windows(2) {
        let ((x1, y1), (x2, y2)) = (pair[0], pair[1]);
        for x in x1.min(x2)..=x1.max(x2) {
            for y in y1.min(y2)..=y1.max(y2) {
                cells.push((x, y));
            }
        }
    }
    let d1 = layout.commits.iter().find(|c| c.id == "D1").unwrap();
    (cells, (d1.x, d1.y))
}

#[test]
fn test_backward_link_from_another_lane_does_not_cross_a_commit() {
    for header in ["gitGraph\n", "gitGraph TB:\n"] {
        let input = BACKWARD_FROM_OTHER_LANE.replace("gitGraph\n", header);
        let (cells, d1) = link_cells(&input, "X", "c1");
        assert!(
            !cells.contains(&d1),
            "{header}: {cells:?} crosses D1 at {d1:?}"
        );
    }
}
