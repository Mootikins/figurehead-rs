//! Regression tests for double-width (CJK) label rendering.
//!
//! AsciiCanvas is display-column addressed: a double-width glyph occupies
//! two cells. Layouts size boxes by unicode display width, so box borders
//! must land on the same terminal columns on every row. These tests assert
//! border alignment by display column for the plugins that size by
//! display width: flowchart, sequence, class, er and mindmap.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Display columns (terminal columns, not char indices) at which any of
/// `targets` occur in `line`.
fn border_cols(line: &str, targets: &[char]) -> Vec<usize> {
    let mut col = 0;
    let mut out = Vec::new();
    for c in line.chars() {
        if targets.contains(&c) {
            out.push(col);
        }
        col += UnicodeWidthChar::width(c).unwrap_or(0);
    }
    out
}

const VERTICALS: &[char] = &[
    '┌', '┐', '└', '┘', '│', '├', '┤', '╔', '╗', '╚', '╝', '║', '╠', '╣',
];

/// Assert that the vertical box borders of consecutive `lines` all sit on
/// the same display columns.
fn assert_borders_aligned(lines: &[&str], context: &str) {
    let expected = border_cols(lines[0], VERTICALS);
    assert!(
        !expected.is_empty(),
        "{context}: no border chars in first line: {:?}",
        lines[0]
    );
    for line in &lines[1..] {
        let cols = border_cols(line, VERTICALS);
        assert_eq!(
            cols, expected,
            "{context}: misaligned borders\nfirst: {:?}\n line: {line:?}",
            lines[0]
        );
    }
}

#[test]
fn flowchart_cjk_labels_have_aligned_borders() {
    let output = figurehead::render("graph LR\n  A[数据库] --> B[服务]").unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 3, "unexpected output:\n{output}");
    // Top corners, side borders and bottom corners of both boxes must be
    // in the same display columns on all three rows.
    assert_borders_aligned(&lines, "flowchart");
    assert!(output.contains("数据库"));
}

#[test]
fn flowchart_mixed_ascii_cjk_box_is_rectangular() {
    let output = figurehead::render("graph TD\n  A[DB 数据库 v2]").unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 3, "unexpected output:\n{output}");
    let widths: Vec<usize> = lines.iter().map(|l| UnicodeWidthStr::width(*l)).collect();
    assert_eq!(widths[0], widths[1], "box sides not aligned:\n{output}");
    assert_eq!(widths[1], widths[2], "box sides not aligned:\n{output}");
}

#[test]
fn sequence_cjk_participant_boxes_aligned() {
    let output = figurehead::render(
        "sequenceDiagram\n    participant 客户端\n    participant 服务器\n    客户端->>服务器: 请求数据\n    服务器-->>客户端: 响应",
    )
    .unwrap();
    let lines: Vec<&str> = output.lines().collect();
    // The first three lines are the participant boxes.
    assert_borders_aligned(&lines[..3], "sequence participant boxes");

    // Lifelines must hang from the center of each participant box.
    let box_cols = border_cols(lines[0], VERTICALS);
    assert_eq!(box_cols.len(), 4, "expected two boxes:\n{output}");
    let centers = [
        (box_cols[0] + box_cols[1] + 1) / 2,
        (box_cols[2] + box_cols[3] + 1) / 2,
    ];
    // The last line is lifeline-only.
    let lifelines = border_cols(lines.last().unwrap(), &['│']);
    assert_eq!(
        lifelines,
        centers.to_vec(),
        "lifelines not centered under boxes:\n{output}"
    );

    // Message arrows must span exactly between the two lifelines.
    let msg_line = lines
        .iter()
        .find(|l| l.contains('▶'))
        .expect("no arrow line");
    let head_col = border_cols(msg_line, &['▶'])[0];
    assert_eq!(head_col, centers[1], "arrowhead misses lifeline:\n{output}");
}

#[test]
fn class_cjk_members_box_aligned() {
    let output =
        figurehead::render("classDiagram\n  class 动物 {\n    +名字 String\n    +叫() void\n  }")
            .unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert!(lines.len() >= 4, "unexpected output:\n{output}");
    // Every row of the class box shares the same left/right border columns.
    assert_borders_aligned(&lines, "class box");
}

#[test]
fn er_cjk_entities_aligned() {
    let output = figurehead::render("erDiagram\n  客户 ||--o{ 订单 : 下单").unwrap();
    let lines: Vec<&str> = output.lines().collect();
    // Two boxes: the first three lines and the last three lines. The box
    // bottoms/tops contain a connector (┬/┴), so compare display widths.
    for (name, blk) in [
        ("top box", &lines[..3]),
        ("bottom box", &lines[lines.len() - 3..]),
    ] {
        let widths: Vec<usize> = blk.iter().map(|l| UnicodeWidthStr::width(*l)).collect();
        assert!(
            widths.windows(2).all(|w| w[0] == w[1]),
            "er {name} sides not aligned ({widths:?}):\n{output}"
        );
    }
}

#[test]
fn mindmap_cjk_root_box_aligned() {
    let output = figurehead::render("mindmap\n  root((思维导图))\n    分支一\n    分支二").unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert!(lines.len() >= 3, "unexpected output:\n{output}");
    // Root box: ╔...╗ / ║...╠ / ╚...╝ — right border on one column.
    let right = |l: &str, c: char| *border_cols(l, &[c]).last().expect("no border");
    let top = right(lines[0], '╗');
    assert_eq!(
        top,
        right(lines[1], '╠'),
        "mindmap root misaligned:\n{output}"
    );
    assert_eq!(
        top,
        right(lines[2], '╝'),
        "mindmap root misaligned:\n{output}"
    );
}

#[test]
fn emoji_labels_have_aligned_borders() {
    let output = figurehead::render("graph LR\n  A[🚀 launch] --> B[🎉 done]").unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 3, "unexpected output:\n{output}");
    assert_borders_aligned(&lines, "emoji flowchart");
}
