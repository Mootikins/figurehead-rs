//! Left-to-right tree renderer for mindmap diagrams
//!
//! The root box sits on the left; children branch to the right connected by
//! box-drawing (or ASCII) tee/elbow characters, like a file tree with boxed
//! nodes. Node shapes map to border styles: `[ ]` square corners, `( )`
//! rounded, `(( ))` double border, `{{ }}` slanted hexagon corners, clouds
//! and bangs use `~` borders with paren sides.

use super::database::{MindmapDatabase, MindmapNode};
use super::parser::NodeShape;
use crate::core::{BoxChars, CharacterSet, RenderConfig};
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

/// Renderer for mindmap trees
#[derive(Debug)]
pub struct MindmapRenderer {
    style: CharacterSet,
}

/// Border characters for one node shape
struct ShapeChars {
    top_left: char,
    top_right: char,
    bottom_left: char,
    bottom_right: char,
    horizontal: char,
    left: char,
    right: char,
    /// Border char with a left-facing arm, used where a connector enters
    enter: Option<char>,
    /// Border char with a right-facing arm, used where a connector leaves
    exit: Option<char>,
}

/// A rendered subtree: rows of text plus the row where the node's
/// horizontal connector attaches.
struct Block {
    rows: Vec<String>,
    anchor: usize,
}

impl MindmapRenderer {
    /// Create a renderer for the given configuration
    pub fn new(config: &RenderConfig) -> Self {
        Self {
            style: config.style,
        }
    }

    /// Render the mindmap tree to a string
    pub fn render(&self, database: &MindmapDatabase) -> String {
        let render_span = span!(
            Level::INFO,
            "render_mindmap",
            node_count = database.node_count()
        );
        let _enter = render_span.enter();

        let block = self.compose(database, 0);
        debug!(height = block.rows.len(), "Mindmap rendering completed");
        let mut out = String::new();
        for row in &block.rows {
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }

    /// Recursively render the subtree rooted at `index`
    fn compose(&self, database: &MindmapDatabase, index: usize) -> Block {
        let node = database.node(index);
        let (box_rows, box_anchor) = self.node_box(node);
        let box_h = box_rows.len();
        let box_w = box_rows
            .iter()
            .map(|r| UnicodeWidthStr::width(r.as_str()))
            .max()
            .unwrap_or(0);

        if node.children.is_empty() {
            return Block {
                rows: box_rows,
                anchor: box_anchor,
            };
        }

        let child_blocks: Vec<Block> = node
            .children
            .iter()
            .map(|&c| self.compose(database, c))
            .collect();

        // Stack children vertically: multi-row blocks get a blank separator
        // row, single-row (plain text) neighbours stay dense.
        let mut offsets = Vec::with_capacity(child_blocks.len());
        let mut y = 0usize;
        for (i, block) in child_blocks.iter().enumerate() {
            if i > 0 {
                let prev = &child_blocks[i - 1];
                if prev.rows.len() > 1 || block.rows.len() > 1 {
                    y += 1;
                }
            }
            offsets.push(y);
            y += block.rows.len();
        }
        let children_h = y;

        let mut anchors: Vec<usize> = offsets
            .iter()
            .zip(&child_blocks)
            .map(|(o, b)| o + b.anchor)
            .collect();

        // Centre the parent box against the span of its children's anchors.
        let mut parent_anchor = (anchors[0] + anchors[anchors.len() - 1]) / 2;
        let mut child_shift = 0usize;
        let parent_top = if parent_anchor >= box_anchor {
            parent_anchor - box_anchor
        } else {
            child_shift = box_anchor - parent_anchor;
            for a in &mut anchors {
                *a += child_shift;
            }
            parent_anchor = box_anchor;
            0
        };

        let height = (parent_top + box_h).max(child_shift + children_h);

        // Column layout: [parent box][arm][junction][arm arm arm?][children]
        let plain_parent = !is_boxed(node.shape);
        let junction_x = box_w + if plain_parent { 2 } else { 1 };
        let child_x = junction_x + 4;

        let vmin = parent_anchor.min(anchors[0]);
        let vmax = parent_anchor.max(anchors[anchors.len() - 1]);
        let line_h = self.h_char();

        let mut rows = Vec::with_capacity(height);
        for r in 0..height {
            let mut row = String::new();

            // Parent box
            if r >= parent_top && r < parent_top + box_h {
                let mut line = box_rows[r - parent_top].clone();
                if r == parent_anchor && !plain_parent {
                    if let Some(exit) = self.shape_chars(node.shape).exit {
                        replace_last_char(&mut line, exit);
                    }
                }
                row.push_str(&line);
            }

            // Arm from parent to junction
            if r == parent_anchor {
                pad_to(&mut row, box_w + if plain_parent { 1 } else { 0 });
                row.push(line_h);
            }

            // Junction column
            if (vmin..=vmax).contains(&r) {
                pad_to(&mut row, junction_x);
                let up = r > vmin;
                let down = r < vmax;
                let left = r == parent_anchor;
                let right = anchors.contains(&r);
                row.push(self.junction_char(up, down, left, right));
            }

            // Arms and child content
            for (ci, block) in child_blocks.iter().enumerate() {
                let top = offsets[ci] + child_shift;
                if r < top || r >= top + block.rows.len() {
                    continue;
                }
                let mut line = block.rows[r - top].clone();
                let child = database.node(node.children[ci]);
                if r == anchors[ci] {
                    // Draw the horizontal arm into this child.
                    pad_to(&mut row, junction_x + 1);
                    if is_boxed(child.shape) {
                        row.push(line_h);
                        row.push(line_h);
                        row.push(line_h);
                        if let Some(enter) = self.shape_chars(child.shape).enter {
                            replace_first_char(&mut line, enter);
                        }
                    } else {
                        row.push(line_h);
                        row.push(line_h);
                        row.push(' ');
                    }
                }
                pad_to(&mut row, child_x);
                row.push_str(&line);
                break;
            }

            rows.push(row);
        }

        Block {
            rows,
            anchor: parent_anchor,
        }
    }

    /// Render a single node as rows of text
    fn node_box(&self, node: &MindmapNode) -> (Vec<String>, usize) {
        let width = node
            .label
            .iter()
            .map(|l| UnicodeWidthStr::width(l.as_str()))
            .max()
            .unwrap_or(0);

        if !is_boxed(node.shape) {
            let rows: Vec<String> = node.label.clone();
            let anchor = (rows.len() - 1) / 2;
            return (rows, anchor);
        }

        let chars = self.shape_chars(node.shape);
        let mut rows = Vec::with_capacity(node.label.len() + 2);
        let bar: String = std::iter::repeat(chars.horizontal)
            .take(width + 2)
            .collect();
        rows.push(format!("{}{}{}", chars.top_left, bar, chars.top_right));
        for line in &node.label {
            let pad = width - UnicodeWidthStr::width(line.as_str());
            rows.push(format!(
                "{} {}{} {}",
                chars.left,
                line,
                " ".repeat(pad),
                chars.right
            ));
        }
        rows.push(format!(
            "{}{}{}",
            chars.bottom_left, bar, chars.bottom_right
        ));
        let anchor = (rows.len() - 1) / 2;
        (rows, anchor)
    }

    /// Border characters for a shape in the current character set
    fn shape_chars(&self, shape: NodeShape) -> ShapeChars {
        let from_box = |b: BoxChars| ShapeChars {
            top_left: b.top_left,
            top_right: b.top_right,
            bottom_left: b.bottom_left,
            bottom_right: b.bottom_right,
            horizontal: b.horizontal,
            left: b.vertical,
            right: b.vertical,
            enter: Some(b.t_left),
            exit: Some(b.t_right),
        };
        match shape {
            NodeShape::Square => from_box(BoxChars::rectangle(self.style)),
            NodeShape::Rounded => from_box(BoxChars::rounded(self.style)),
            NodeShape::Circle => from_box(BoxChars::double(self.style)),
            NodeShape::Bang => ShapeChars {
                top_left: ')',
                top_right: '(',
                bottom_left: ')',
                bottom_right: '(',
                horizontal: '~',
                left: ')',
                right: '(',
                enter: None,
                exit: None,
            },
            NodeShape::Cloud => ShapeChars {
                top_left: '(',
                top_right: ')',
                bottom_left: '(',
                bottom_right: ')',
                horizontal: '~',
                left: '(',
                right: ')',
                enter: None,
                exit: None,
            },
            NodeShape::Hexagon => {
                let base = BoxChars::rectangle(self.style);
                ShapeChars {
                    top_left: '/',
                    top_right: '\\',
                    bottom_left: '\\',
                    bottom_right: '/',
                    horizontal: base.horizontal,
                    left: base.vertical,
                    right: base.vertical,
                    enter: None,
                    exit: None,
                }
            }
            NodeShape::Default => from_box(BoxChars::rectangle(self.style)),
        }
    }

    /// Horizontal connector character
    fn h_char(&self) -> char {
        match self.style {
            CharacterSet::Ascii | CharacterSet::Compact => '-',
            _ => '─',
        }
    }

    /// Junction character for the vertical branch column
    fn junction_char(&self, up: bool, down: bool, left: bool, right: bool) -> char {
        if matches!(self.style, CharacterSet::Ascii | CharacterSet::Compact) {
            return match (up, down, left, right) {
                (true, true, false, false) => '|',
                (false, false, true, true) => '-',
                _ => '+',
            };
        }
        match (up, down, left, right) {
            (true, true, true, true) => '┼',
            (true, true, false, true) => '├',
            (true, true, true, false) => '┤',
            (true, true, false, false) => '│',
            (false, true, true, true) => '┬',
            (true, false, true, true) => '┴',
            (false, true, false, true) => '┌',
            (true, false, false, true) => '└',
            (false, true, true, false) => '┐',
            (true, false, true, false) => '┘',
            _ => '─',
        }
    }
}

/// Whether a shape renders with a border box
fn is_boxed(shape: NodeShape) -> bool {
    !matches!(shape, NodeShape::Default)
}

/// Pad a row with spaces so its display width reaches `col`
fn pad_to(row: &mut String, col: usize) {
    let width = UnicodeWidthStr::width(row.as_str());
    for _ in width..col {
        row.push(' ');
    }
}

/// Replace the first character of a string
fn replace_first_char(s: &mut String, c: char) {
    if let Some(first) = s.chars().next() {
        s.replace_range(..first.len_utf8(), &c.to_string());
    }
}

/// Replace the last character of a string
fn replace_last_char(s: &mut String, c: char) {
    if let Some((idx, _)) = s.char_indices().last() {
        s.replace_range(idx.., &c.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::RenderConfig;

    fn db(input: &str) -> MindmapDatabase {
        let parser = super::super::parser::MindmapParser::new();
        let mut database = MindmapDatabase::new();
        for stmt in parser.parse(input).unwrap() {
            database
                .add_node(stmt.indent, stmt.id, stmt.label, stmt.shape)
                .unwrap();
        }
        database
    }

    fn render(input: &str) -> String {
        MindmapRenderer::new(&RenderConfig::default()).render(&db(input))
    }

    #[test]
    fn renders_single_plain_root() {
        let out = render("mindmap\n  Root\n");
        assert_eq!(out.trim_end(), "Root");
    }

    #[test]
    fn renders_children_to_the_right() {
        let out = render("mindmap\n  Root\n    A\n    B\n");
        assert!(out.contains("Root"), "{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines.iter().any(|l| l.contains('A')));
        assert!(lines.iter().any(|l| l.contains('B')));
    }

    #[test]
    fn parent_centered_on_children() {
        let out = render("mindmap\n  Root\n    A\n    B\n    C\n");
        // Root should be on the middle child's row
        let root_row = out.lines().position(|l| l.contains("Root")).unwrap();
        let b_row = out.lines().position(|l| l.contains('B')).unwrap();
        assert_eq!(root_row, b_row, "{out}");
    }

    #[test]
    fn boxed_root_has_borders() {
        let out = render("mindmap\n  root((hello))\n");
        assert!(out.contains('╔'), "{out}");
        assert!(out.contains("hello"), "{out}");
    }

    #[test]
    fn pad_to_pads_display_width() {
        let mut s = String::from("ab");
        pad_to(&mut s, 5);
        assert_eq!(s, "ab   ");
    }

    #[test]
    fn replace_helpers_work_with_multibyte() {
        let mut s = String::from("│ x │");
        replace_first_char(&mut s, '┤');
        replace_last_char(&mut s, '├');
        assert_eq!(s, "┤ x ├");
    }
}
