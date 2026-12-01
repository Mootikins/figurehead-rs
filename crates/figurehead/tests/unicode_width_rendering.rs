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

/// The number of canvas cells, which is the sum of the character widths.
fn cells(text: &str) -> usize {
    text.chars().filter_map(UnicodeWidthChar::width).sum()
}

/// Assert that all the lines use the same number of canvas cells.
fn assert_same_width(lines: &[&str], output: &str) {
    for line in lines {
        assert_eq!(cells(line), cells(lines[0]), "{line:?} in:\n{output}");
    }
}

const ARABIC: &str = "سلام بلا حلا إجمالا";
/// `str::width` is less than the number of canvas cells for each of these texts.
const JOINED_TEXTS: [&str; 3] = [
    ARABIC,
    "🏳️\u{200d}🌈 🏳️\u{200d}🌈 🤷\u{200d}♂️ ok",
    "👨\u{200d}👩\u{200d}👧",
];

#[test]
fn state_note_joined_text_stays_inside_the_border() {
    for text in JOINED_TEXTS {
        for side in ["right", "left"] {
            let output = figurehead::render(&format!(
                "stateDiagram-v2\n  [*] --> A\n  note {side} of A : {text}"
            ))
            .unwrap();
            let borders: Vec<_> = output
                .lines()
                .filter(|line| line.contains(['┄', '┆']))
                .map(|line| {
                    let cols = border_cols(line, &['┌', '┐', '└', '┘', '┆']);
                    if side == "right" {
                        cols[cols.len() - 2..].to_vec()
                    } else {
                        cols[..2].to_vec()
                    }
                })
                .collect();
            assert_eq!(borders.len(), 3, "{output}");
            assert!(borders.iter().all(|b| *b == borders[0]), "{output}");
        }
    }
}

#[test]
fn quadrant_joined_text_does_not_cover_the_border() {
    for text in JOINED_TEXTS {
        let output = figurehead::render(&format!(
            "quadrantChart\n  y-axis \"{text}\" --> High\n  quadrant-1 \"{text}\"\n  \"{text}\": [0.98, 0.5]"
        ))
        .unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 21, "{output}");
        assert_same_width(&lines, &output);
        for line in &lines {
            assert_eq!(
                border_cols(line, VERTICALS)[0],
                border_cols(lines[0], VERTICALS)[0],
                "{output}"
            );
        }
    }
}

#[test]
fn quadrant_joined_title_and_x_axis_are_centered() {
    for text in JOINED_TEXTS {
        let output = figurehead::render(&format!(
            "quadrantChart\n  title {text}\n  x-axis \"{text}\" --> \"{text}\""
        ))
        .unwrap();
        let half = cells(text) / 2;
        let indent = |line: &str| line.len() - line.trim_start().len();
        assert_eq!(
            indent(output.lines().next().unwrap()),
            30 - half,
            "{output}"
        );
        assert_eq!(
            indent(output.lines().last().unwrap()),
            15 - half,
            "{output}"
        );
    }
}

#[test]
fn c4_joined_text_keeps_the_box_the_arrow_and_the_title_aligned() {
    for text in ["بلا حلا علا ملا سلا", JOINED_TEXTS[1], JOINED_TEXTS[2]] {
        let output = figurehead::render(&format!(
            "C4Context\n  title {text}\n  Person(a, \"{text}\")\n  System(s, \"Sys\")\n  Rel(a, s, \"x\")"
        ))
        .unwrap();
        let lines: Vec<&str> = output.lines().collect();
        let boxes = &lines[2..6];
        let left: Vec<_> = boxes
            .iter()
            .map(|line| border_cols(line, VERTICALS)[..3].to_vec())
            .collect();
        assert!(left.iter().all(|cols| *cols == left[0]), "{output}");
        assert!(lines[3].contains("│ Sys"), "{output}");

        let width = boxes.iter().map(|line| cells(line)).max().unwrap();
        let indent = lines[0].len() - lines[0].trim_start().len();
        assert_eq!(indent, width / 2 - cells(text) / 2, "{output}");
    }
}

#[test]
fn xychart_emoji_labels_do_not_touch_and_keep_the_axis_straight() {
    let hearts = "❤️".repeat(8);
    let output = figurehead::render(&format!(
        "xychart-beta\n  x-axis [\"{hearts}\", \"{hearts}\", \"ok\"]\n  bar [3, 5, 4]"
    ))
    .unwrap();
    let labels = output.lines().last().unwrap();
    assert_eq!(labels.split_whitespace().count(), 3, "{output}");

    let hearts = "❤️".repeat(30);
    let output = figurehead::render(&format!(
        "xychart-beta horizontal\n  x-axis [\"{hearts}\", \"ok\"]\n  bar [3, 5]"
    ))
    .unwrap();
    let axis: Vec<usize> = output
        .lines()
        .filter_map(|line| line.find(['┤', '└']).map(|at| line[..at].width()))
        .collect();
    assert_eq!(axis, [17; 3], "{output}");
}

#[test]
fn state_note_cjk_text_stays_inside_the_border() {
    let output = figurehead::render(
        "stateDiagram-v2\n  [*] --> A\n  note right of A : 日本語のノートです 長いテキスト 終わり",
    )
    .unwrap();
    let note: Vec<&str> = output
        .lines()
        .filter_map(|line| line.find(['┌', '┆', '└']).map(|_| line))
        .filter(|line| line.contains(['┄', '┆']))
        .collect();
    assert_eq!(note.len(), 4, "the text must use two lines:\n{output}");
    assert_same_width(&note, &output);
    assert!(note[1].ends_with("┆") && note[2].ends_with("┆"), "{output}");
}

#[test]
fn quadrant_cjk_labels_do_not_cover_the_border() {
    let output = figurehead::render(
        "quadrantChart\n  y-axis 低リスク --> 高リスク\n  quadrant-1 日本語の象限\n  点の名前: [0.9, 0.5]",
    )
    .unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 21, "{output}");
    assert_same_width(&lines, &output);
    for line in &lines {
        assert_eq!(
            border_cols(line, VERTICALS).first(),
            border_cols(lines[0], VERTICALS).first(),
            "{output}"
        );
    }
}

#[test]
fn xychart_cjk_categories_align_with_the_axis() {
    let chart = "x-axis [日本, 東京都, abc]\n  bar [3, 5, 7]";
    let output = figurehead::render(&format!("xychart-beta\n  {chart}")).unwrap();
    let lines: Vec<&str> = output.lines().collect();
    let ticks = border_cols(lines[lines.len() - 2], &['┬']);
    let labels = border_cols(lines[lines.len() - 1], &['日', '東', 'a']);
    assert_eq!(
        labels,
        [ticks[0] - 2, ticks[1] - 3, ticks[2] - 1],
        "{output}"
    );

    let output = figurehead::render(&format!("xychart-beta horizontal\n  {chart}")).unwrap();
    let axis: Vec<_> = output
        .lines()
        .flat_map(|line| border_cols(line, &['┤', '└']))
        .collect();
    assert_eq!(axis, [7; 4], "{output}");
}

#[test]
fn c4_cjk_boxes_and_boundaries_are_rectangular() {
    let output = figurehead::render(
        "C4Context\n  Enterprise_Boundary(b, \"境界\") {\n    Person(a, \"日本語の顧客の名前\")\n    System(s, \"システム\")\n  }",
    )
    .unwrap();
    let lines: Vec<&str> = output.lines().collect();
    assert_same_width(&lines, &output);
    assert_borders_aligned(&lines[1..lines.len() - 1], "c4 elements");
}

#[test]
fn flowchart_subgraph_title_keeps_its_text_and_the_corners() {
    for title in [
        "日本語のタイトル",
        "日",
        "日本語のとても長いタイトル日本語のとても長いタイトル",
        "A long title that is much wider than the node",
        "لالالالالالالالالا",
        "👨\u{200d}👩\u{200d}👧\u{200d}👦 family",
        "❤️❤️❤️❤️",
        "one<br>two",
    ] {
        // The canvas does not keep characters without a width.
        let expected: String = title
            .replace("<br>", " ")
            .chars()
            .filter(|c| UnicodeWidthChar::width(*c) != Some(0))
            .collect();
        // In the first box, the title sets the width. In the second, the nodes do.
        for nodes in ["A", "A[A wide node label] ~~~ B[A wide node label]"] {
            let output =
                figurehead::render(&format!("graph LR\nsubgraph s[\"{title}\"]\n{nodes}\nend"))
                    .unwrap();
            let lines: Vec<&str> = output.lines().collect();
            let top = lines[0];
            assert!(top.starts_with('╔') && top.ends_with('╗'), "{output}");
            assert!(top.contains(&format!(" {expected} ")), "{output}");
            assert_eq!(
                border_cols(top, &['╔', '╗']),
                border_cols(lines[lines.len() - 1], &['╚', '╝']),
                "{output}"
            );
        }
    }
}
