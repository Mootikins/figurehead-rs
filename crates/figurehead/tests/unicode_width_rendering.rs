//! Regression tests for double-width (CJK) label rendering.
//!
//! AsciiCanvas is display-column addressed: a double-width glyph occupies
//! two cells. Layouts size boxes by unicode display width, so box borders
//! must land on the same terminal columns on every row. These tests assert
//! border alignment by display column for the plugins that size by
//! display width: flowchart, sequence, class, er and mindmap.

use figurehead::plugins::state::StatePipeline;
use figurehead::{Diagnostics, DiagramPipeline};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The text in groups with their cells (decision D2). A group is a character
/// with the joiners, VS16, skin tones, keycap marks, tags and joined
/// characters after it, or a flag of two letters. A group of more than one
/// character uses `str::width`. A group of one character uses its width.
fn groups(text: &str) -> Vec<(String, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let joins = |c: char| matches!(c, '\u{200d}' | '\u{fe0f}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}');
    let flag = |c: char| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        i += 1;
        if flag(chars[start]) && chars.get(i).copied().is_some_and(flag) {
            i += 1;
        }
        while i < chars.len() && (joins(chars[i]) || chars[i - 1] == '\u{200d}') {
            i += 1;
        }
        let group: String = chars[start..i].iter().collect();
        let width = if i - start > 1 {
            UnicodeWidthStr::width(group.as_str())
        } else {
            UnicodeWidthChar::width(chars[start]).unwrap_or(0)
        };
        out.push((group, width));
    }
    out
}

/// Display columns (terminal columns, not char indices) at which any of
/// `targets` occur in `line`.
fn border_cols(line: &str, targets: &[char]) -> Vec<usize> {
    let mut col = 0;
    let mut out = Vec::new();
    for (group, width) in groups(line) {
        if group.starts_with(targets) {
            out.push(col);
        }
        col += width;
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
        (box_cols[0] + box_cols[1]).div_ceil(2),
        (box_cols[2] + box_cols[3]).div_ceil(2),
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

/// The number of canvas cells
fn cells(text: &str) -> usize {
    groups(text).iter().map(|(_, width)| width).sum()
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
        .filter_map(|line| line.find(['┤', '└']).map(|at| cells(&line[..at])))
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
        let expected = title.replace("<br>", " ");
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

/// Thai, Hindi, an accent, emoji with ZWJ, VS16, skin tone and flag, Arabic, CJK
const MARKED_TEXTS: [&str; 9] = [
    "ที่นี่",
    "हिन्दी",
    "cafe\u{301}",
    "👨\u{200d}👩\u{200d}👧",
    "❤️",
    "👋🏽",
    "🇫🇷🇯🇵",
    "سلام",
    "日本語",
];

#[test]
fn each_diagram_type_keeps_complete_text() {
    for text in MARKED_TEXTS {
        for source in [
            format!("graph LR\n A[{text}] -->|{text}| B\n"),
            format!("graph TD\n subgraph s[\"{text}\"]\n A\n end"),
            format!("sequenceDiagram\n participant A as {text}\n loop {text}\n A->>B: {text}\n end\n note over A: {text}"),
            format!("classDiagram\n A --> B : {text}\n note for A \"{text}\""),
            format!("stateDiagram-v2\n state \"{text}\" as s\n s --> t : {text}\n note right of s : {text}"),
            format!("stateDiagram-v2\n state \"{text}\" as s {{\n a --> b : {text}\n note right of a : {text}\n }}"),
            format!("erDiagram\n A ||--o{{ B : \"{text}\""),
            format!("pie\n \"{text}\" : 3"),
            format!("gantt\n dateFormat YYYY-MM-DD\n section {text}\n {text} :2026-01-01, 3d"),
            format!("mindmap\n root(({text}))\n  {text}"),
            format!("timeline\n section S\n {text} : {text}"),
            format!("kanban\n c[{text}]\n  t[{text}]"),
            format!("treemap-beta\n \"{text}\": 10"),
            format!("sankey-beta\n{text},B,3"),
            format!("journey\n section {text}\n {text}: 5: Me"),
            format!("packet-beta\n0-15: \"{text}\""),
            format!("quadrantChart\n quadrant-1 {text}\n {text}: [0.3, 0.3]"),
            format!("xychart-beta\n x-axis [\"{text}\", \"a long name\"]\n bar [3, 5]"),
            format!("xychart-beta horizontal\n x-axis [\"{text}\", b]\n bar [3, 5]"),
            format!("block-beta\n a[\"{text}\"]"),
            format!("C4Context\n Person(a, \"{text}\")"),
            format!("architecture-beta\n service a(server)[{text}]"),
        ] {
            let output = figurehead::render(&source).unwrap();
            let found = output.matches(text).count();
            let expected = source.matches(text).count();
            assert!(found >= expected, "{found} of {expected} {text:?}\n{source}\n{output}");
        }
    }
}

#[test]
fn boxes_of_text_with_marks_are_rectangular() {
    for text in MARKED_TEXTS {
        for source in [
            format!("graph TD\n A[{text}]"),
            format!("graph TD\n A([{text}])"),
            format!("classDiagram\n class A[\"{text}\"]"),
            format!("stateDiagram-v2\n state \"{text}{text}{text}\" as s"),
            format!("stateDiagram-v2\n state \"{text}{text}{text}\" as s {{\n a\n }}"),
            format!("mindmap\n root(({text}))"),
            format!("packet-beta\n0-15: \"{text}\""),
            // A mark without a base gets a no-break space
            format!("graph TD\n A[\"\u{301}{text}\"]"),
            format!("mindmap\n root((\u{301}{text}))"),
            format!("packet-beta\n0-15: \"\u{301}{text}\""),
        ] {
            let output = figurehead::render(&source).unwrap();
            let lines: Vec<&str> = output
                .lines()
                .filter(|line| line.contains(['│', '║', '┌', '╔', '└', '╚', '(', '╭', '╰', '├']))
                .collect();
            assert!(lines.len() >= 3, "{output}");
            assert_same_width(&lines, &output);
        }
    }
}

#[test]
fn flowchart_shapes_center_wide_labels() {
    // Each of these shapes used the number of bytes
    for (open, close) in [
        ("{", "}"),
        ("((", "))"),
        ("(((", ")))"),
        ("{{", "}}"),
        ("[(", ")]"),
        (">", "]"),
        ("[/", "/]"),
        ("[\\", "\\]"),
        ("[/", "\\]"),
        ("[\\", "/]"),
    ] {
        for text in ["日本語のラベル", "ที่นี่ที่นี่ที่นี่", "हिन्दी"]
        {
            let render = |label: &str| {
                figurehead::render(&format!("graph TD\n A{open}{label}{close}")).unwrap()
            };
            let ascii = "x".repeat(cells(text));
            let output = render(text);
            assert!(output.contains(text), "{open} {output}");
            assert_eq!(output.replace(text, &ascii), render(&ascii), "{open}");
        }
    }
}

#[test]
fn state_composite_keeps_wide_text_and_borders() {
    let note = "日本語のノート";
    for body in [
        format!("a --> b : {note}\n note right of a : {note}"),
        format!("a\n --\n b\n note right of b : {note}"),
        format!("state \"{note}\" as inner {{\n a\n note right of a : {note}\n }}"),
    ] {
        let source = format!("stateDiagram-v2\n state \"{note}\" as s {{\n {body}\n }}");
        let output = figurehead::render(&source).unwrap();
        assert_eq!(
            output.matches(note).count(),
            source.matches(note).count(),
            "{output}"
        );
        let lines: Vec<&str> = output.lines().collect();
        assert_same_width(&lines, &output);
    }
}

#[test]
fn cuts_keep_the_marks_with_their_base() {
    let cut = |source: &str| figurehead::render(source).unwrap();
    // Three cells hold two characters of Hindi text, because each has a vowel sign
    let output = cut("packet-beta\n0-1: \"दीदी\"\n2-15: \"x\"");
    assert!(output.contains("│दी │"), "{output}");
    // A joined emoji uses 2 cells (decision D2)
    let output =
        cut("packet-beta\n0-1: \"👨\u{200d}👩\u{200d}👧👨\u{200d}👩\u{200d}👧\"\n2-15: \"x\"");
    assert!(output.contains("│👨\u{200d}👩\u{200d}👧 │"), "{output}");
    let output = cut("packet-beta\n0-1: \"e\u{301}e\u{301}e\u{301}e\u{301}\"\n2-15: \"x\"");
    assert!(output.contains("│e\u{301}e\u{301}e\u{301}│"), "{output}");
}

/// Each diagram type, with `§` in the title and in the labels
const ALL_TYPES: [(&str, &str); 30] = [
    ("architecture", "architecture-beta\n group g(cloud)[§]\n service a(server)[§] in g\n service b(server)[§] in g\n a:R -- L:b"),
    ("block", "block-beta\n columns 2\n a[\"§\"] b((\"§\"))\n block:g[\"§\"]\n c{\"§\"}\n end\n a -- \"§\" --> b"),
    ("c4", "C4Context\n title §\n Boundary(b, \"§\") {\n Person(p, \"§\", \"§\")\n System(s, \"§\")\n }\n Rel(p, s, \"§\")"),
    ("class", "classDiagram\n class A[\"§\"]\n A \"1\" --> \"2\" B : §\n note for A \"§\""),
    (
        "er",
        "erDiagram\n A ||--o{ B : \"§\"\n A ||--o{ C : \"§\"\n B ||--o{ D : \"§\"\n A ||--o{ D : \"§\"\n A[\"§\"] {\n string name PK \"§\"\n }\n B[\"§\"]",
    ),
    (
        "er lr",
        "erDiagram\n direction LR\n A ||--o{ B : \"§\"\n B ||--o{ C : \"§\"\n A ||--o{ C : \"§\"\n A[\"§\"] {\n string name PK \"§\"\n }",
    ),
    ("flowchart", "graph TD\n subgraph s[\"§\"]\n A[\"§\"] -->|\"§\"| B{\"§\"}\n end"),
    ("gantt", "gantt\n title §\n dateFormat YYYY-MM-DD\n section §\n § :a, 2026-01-01, 9d"),
    ("gitgraph", "gitGraph\n commit id: \"§\" tag: \"§\"\n branch dev\n commit id: \"y§\""),
    (
        "gitgraph branches",
        "gitGraph\n commit\n branch \"§\"\n commit id: \"§\"\n branch \"§\"\n commit",
    ),
    (
        "gitgraph branches tb",
        "gitGraph TB:\n commit id: \"§\"\n branch \"§\"\n commit id: \"§\"\n branch \"§\"\n commit",
    ),
    ("info", "info"),
    ("journey", "journey\n title §\n section §\n §: 5: §"),
    ("kanban", "kanban\n a[\"§\"]\n  b[\"§\"]@{ assigned: \"§\" }\n c[Done]\n  d[\"§\"]"),
    ("mindmap", "mindmap\n root((\"§\"))\n  a[\"§\"]\n   §\n  b"),
    ("packet", "packet-beta\n title §\n 0-15: \"§\"\n 16-31: \"§\""),
    ("pie", "pie title §\n \"§\" : 40\n \"z\" : 60"),
    ("quadrant", "quadrantChart\n title §\n x-axis \"§\" --> \"§\"\n y-axis \"§\" --> \"§\"\n quadrant-1 \"§\"\n \"§\": [0.3, 0.6]"),
    ("radar", "radar-beta\n title §\n axis a[\"§\"], b[\"z\"], c[\"y\"]\n curve k[\"§\"]{1,2,3}\n curve l[\"w\"]{3,2,1}"),
    ("requirement", "requirementDiagram\n requirement r {\n id: 1\n text: \"§\"\n }\n element e {\n type: \"§\"\n }\n e - satisfies -> r"),
    ("sankey", "sankey-beta\n\"§\",\"B\",10\n\"B\",\"z§\",5\n\"q\",\"§y\",3"),
    ("sequence", "sequenceDiagram\n title §\n participant A as §\n actor B as §\n loop §\n A->>B: §\n end\n Note over A: §\n A->>A: §"),
    (
        "sequence block label",
        "sequenceDiagram\n loop § § §\n A->>B: x\n end",
    ),
    (
        "sequence divider label",
        "sequenceDiagram\n alt x\n A->>B: x\n else § § §\n B->>A: y\n end",
    ),
    (
        "sequence title",
        "sequenceDiagram\n title § § §\n A->>B: x",
    ),
    ("state", "stateDiagram-v2\n state \"§\" as s {\n state \"§\" as a\n a --> b : §\n note right of a : §\n }\n s --> t : §"),
    ("timeline", "timeline\n title §\n section §\n § : § : §\n 2003 : b"),
    ("treemap", "treemap-beta\ntitle §\n\"§\"\n    \"§\": 12\n    \"z\": 8"),
    ("xychart", "xychart-beta\n title \"§\"\n x-axis \"§\" [\"§\", \"b\"]\n y-axis \"§\" 0 --> 9\n bar \"§\" [1, 5]\n line \"§\" [2, 3]"),
    ("xychart horizontal", "xychart-beta horizontal\n title \"§\"\n x-axis \"§\" [\"§\", \"b\"]\n y-axis \"§\" 0 --> 9\n bar \"§\" [1, 5]"),
];

/// ER attribute types and names cannot have control characters, so only the
/// cell rule test uses this template
const ER_ATTRIBUTES: (&str, &str) = (
    "er attributes",
    "erDiagram\n A {\n § § PK \"x\"\n int id PK \"y\"\n }",
);

/// Stops the test when it gets a log line
struct PanicOnWrite;

impl std::io::Write for PanicOnWrite {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        panic!("unexpected warning: {}", String::from_utf8_lossy(line));
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Run `render`, and panic if it logs a warning. Parsers log a warning when
/// they skip a statement. Without this check, a skipped label can pass.
fn without_warnings<T>(render: impl FnOnce() -> T) -> T {
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .with_writer(|| PanicOnWrite)
        .finish();
    tracing::subscriber::with_default(subscriber, render)
}

/// Put `text` in each `§` of a template, and in the frontmatter title. Each one
/// ends with a different letter. Check that the output has each one as `drawn`,
/// because some parsers skip text and do not log a warning.
fn render_type(template: &str, text: &str, drawn: &str) -> String {
    let template = format!("---\ntitle: §\n---\n{template}");
    let mut parts = template.split('§');
    let mut source = parts.next().unwrap_or_default().to_string();
    let letters: Vec<char> = ('A'..='Z')
        .zip(parts)
        .map(|(letter, part)| {
            source.push_str(&format!("{text}{letter}{part}"));
            letter
        })
        .collect();
    assert_eq!(letters.len(), template.matches('§').count());
    let output = without_warnings(|| figurehead::render(&source))
        .unwrap_or_else(|error| panic!("{error}\n{source}"));
    for letter in letters {
        let label = format!("{drawn}{letter}");
        assert!(
            output.contains(&label),
            "{label:?} is not in the output:\n{source}\n{output}"
        );
    }
    output
}

#[test]
#[should_panic(expected = "not a valid er statement")]
fn table_tests_fail_if_a_parser_logs_skipped_input() {
    render_type("erDiagram\n A[\"§\"] ||--o{ B : \"§\"\n C[\"§\"]", "x", "x");
}

#[test]
#[should_panic(expected = "is not in the output")]
fn table_tests_fail_if_a_label_is_missing() {
    render_type("pie\n accTitle: §\n \"§\" : 1", "x", "x");
}

#[test]
fn no_raw_control_or_direction_character_reaches_the_output() {
    let text = "\u{301}a\u{1b}b\tc\u{202e}d\u{9b}e";
    let drawn = "\u{a0}\u{301}ab cde";
    let check = |name: &str, output: &str| {
        let raw = |c: char| {
            (c.is_control() && c != '\n')
                || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        };
        assert!(!output.contains(raw), "{name}: {output:?}");
        // Each mark has a base
        for (before, mark) in output.chars().zip(output.chars().skip(1)) {
            let has_base = !matches!(before, ' ' | '\n' | '─'..='◿');
            assert!(mark != '\u{301}' || has_base, "{name}: {output:?}");
        }
        assert!(!output.starts_with('\u{301}'), "{name}: {output:?}");
        assert!(output.contains(drawn), "{name}: {output:?}");
    };
    for (name, template) in ALL_TYPES {
        // A quote before a label is the base of its first mark.
        let label = drawn.trim_start_matches('\u{a0}');
        check(name, &render_type(template, text, label));
    }
    // Some types write only the title if there is nothing to draw. A treemap
    // writes a legend for the names that do not fit.
    for source in [
        "gantt\n title §",
        "journey\n title §",
        "pie title §",
        "packet-beta\n title §",
        "radar-beta\n title §",
        "---\ntitle: §\n---\nstateDiagram-v2",
        "treemap-beta\n\"z\": 900\n\"§\": 1",
    ] {
        check(
            source,
            &without_warnings(|| figurehead::render(&source.replace('§', text))).unwrap(),
        );
    }
    // `render` removes the frontmatter, so use the state pipeline directly
    for body in ["", "\n a --> b"] {
        let source = format!("---\ntitle: {text}\n---\nstateDiagram-v2{body}");
        let output = without_warnings(|| {
            StatePipeline.render(&source, &Default::default(), &mut Diagnostics::default())
        });
        check("state", &output.unwrap());
    }
}

#[test]
fn each_diagram_type_uses_the_cell_rule() {
    // Joined and VS16 emoji use 2 cells each (decision D2). For the Arabic
    // ligature, `str::width` gives a different number than the canvas.
    for text in [
        "❤️".repeat(4),
        "👨\u{200d}👩\u{200d}👧👨\u{200d}👩\u{200d}👧".to_string(),
        "لا".repeat(6),
    ] {
        let ascii = "x".repeat(cells(&text));
        for (name, template) in ALL_TYPES.into_iter().chain([ER_ATTRIBUTES]) {
            let output = render_type(template, &text, &text);
            let expected = render_type(template, &ascii, &ascii);
            assert_eq!(output.replace(&text, &ascii), expected, "{name}:\n{output}");
        }
    }
}

/// Decision D2: a joined emoji, a VS16 emoji, a flag, a skin tone, a keycap
/// and a tag sequence each use 2 cells, as
/// `UnicodeWidthStr::width` gives for the full unit. Thus each line of a box
/// has the same width as the lines of a box with one wide letter.
#[test]
fn emoji_sequences_use_the_width_of_the_full_unit() {
    let lines = |label: &str| -> Vec<usize> {
        figurehead::render(&format!("graph TD\n  A[\"{label}\"]\n"))
            .unwrap()
            .lines()
            .map(UnicodeWidthStr::width)
            .collect()
    };
    let expected = lines("日");
    let england = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
    for label in [
        "❤\u{fe0f}",
        "👨\u{200d}👩\u{200d}👧",
        "🇫🇷",
        "👍\u{1f3fd}",
        "1\u{fe0f}\u{20e3}",
        england,
    ] {
        assert_eq!(lines(label), expected, "{label}");
    }
}
