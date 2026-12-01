//! C4 layout: row-flow block composition
//!
//! Mermaid's own C4 layout is statement-order row flow (default 4 shapes per
//! row, boundaries on their own rows), not graph layout. This module builds
//! rectangular text blocks for elements and boundaries, flows sibling blocks
//! into rows, and tracks the rectangle of every aliased element/boundary so
//! the renderer can route relationship arrows afterwards.

use crate::core::{AsciiCanvas, BoxChars};

/// Maximum elements per row inside a boundary (mermaid default is 4)
pub const SHAPES_PER_ROW: usize = 4;
/// Horizontal gap between blocks in a row
pub const H_GAP: usize = 4;
/// Vertical gap between rows (leaves room for arrows and labels)
pub const V_GAP: usize = 2;

/// A rectangle in canvas coordinates (top-left origin, inclusive width/height)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    /// Column just past the right border
    pub fn right(&self) -> usize {
        self.x + self.w
    }

    /// Row just past the bottom border
    pub fn bottom(&self) -> usize {
        self.y + self.h
    }

    /// Horizontal center column
    pub fn cx(&self) -> usize {
        self.x + self.w / 2
    }

    /// Vertical center row
    pub fn cy(&self) -> usize {
        self.y + self.h / 2
    }

    /// True if `other` is entirely inside this rect
    pub fn contains(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }
}

/// A rendered rectangular block of text plus the rects of aliased items
/// inside it (coordinates relative to the block's top-left corner).
#[derive(Debug, Clone, Default)]
pub struct Block {
    pub lines: Vec<String>,
    pub width: usize,
    pub rects: Vec<(String, Rect)>,
}

impl Block {
    pub fn height(&self) -> usize {
        self.lines.len()
    }

    /// Build a block from content lines (width = canvas cells of the widest line)
    pub fn from_lines(lines: Vec<String>) -> Self {
        let width = lines
            .iter()
            .map(|l| AsciiCanvas::text_cells(l))
            .max()
            .unwrap_or(0);
        Self {
            lines,
            width,
            rects: Vec::new(),
        }
    }
}

fn pad_to(s: &str, width: usize) -> String {
    let len = AsciiCanvas::text_cells(s);
    let mut out = s.to_string();
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(len)));
    out
}

/// Draw a plain box around content lines, one space of padding each side.
pub fn boxed(content: &[String], chars: &BoxChars, min_inner: usize) -> Vec<String> {
    let inner = content
        .iter()
        .map(|l| AsciiCanvas::text_cells(l))
        .max()
        .unwrap_or(0)
        .max(min_inner);
    let hbar: String = std::iter::repeat_n(chars.horizontal, inner + 2).collect();
    let mut lines = Vec::with_capacity(content.len() + 2);
    lines.push(format!("{}{}{}", chars.top_left, hbar, chars.top_right));
    for line in content {
        lines.push(format!(
            "{} {} {}",
            chars.vertical,
            pad_to(line, inner),
            chars.vertical
        ));
    }
    lines.push(format!(
        "{}{}{}",
        chars.bottom_left, hbar, chars.bottom_right
    ));
    lines
}

/// Wrap an inner block in a captioned frame:
///
/// ```text
/// ╔═ Caption ═══════╗
/// ║ <inner block>   ║
/// ╚═════════════════╝
/// ```
pub fn framed(inner: Block, caption: &str, chars: &BoxChars) -> Block {
    let caption_len = AsciiCanvas::text_cells(caption);
    // inner content width; must fit `═ caption ` in the top border
    let inner_w = inner.width.max(caption_len + 3);
    let total_w = inner_w + 4; // border + pad each side

    let mut lines = Vec::with_capacity(inner.height() + 2);
    let mut top = String::new();
    top.push(chars.top_left);
    top.push(chars.horizontal);
    top.push(' ');
    top.push_str(caption);
    top.push(' ');
    let used = 3 + caption_len + 1;
    top.extend(std::iter::repeat_n(chars.horizontal, total_w - 1 - used));
    top.push(chars.top_right);
    lines.push(top);

    for line in &inner.lines {
        lines.push(format!(
            "{} {} {}",
            chars.vertical,
            pad_to(line, inner_w),
            chars.vertical
        ));
    }

    let hbar: String = std::iter::repeat_n(chars.horizontal, total_w - 2).collect();
    lines.push(format!(
        "{}{}{}",
        chars.bottom_left, hbar, chars.bottom_right
    ));

    let rects = inner
        .rects
        .into_iter()
        .map(|(alias, r)| {
            (
                alias,
                Rect {
                    x: r.x + 2,
                    y: r.y + 1,
                    ..r
                },
            )
        })
        .collect();

    Block {
        lines,
        width: total_w,
        rects,
    }
}

/// Flow child blocks into rows: element blocks fill up to
/// [`SHAPES_PER_ROW`] per row, blocks flagged `own_row` (boundaries) are
/// placed on a row of their own. Blocks are top-aligned within a row.
pub fn flow(children: Vec<(Block, bool)>) -> Block {
    let mut rows: Vec<Vec<Block>> = Vec::new();
    let mut current: Vec<Block> = Vec::new();

    for (block, own_row) in children {
        if own_row {
            if !current.is_empty() {
                rows.push(std::mem::take(&mut current));
            }
            rows.push(vec![block]);
        } else {
            if current.len() >= SHAPES_PER_ROW {
                rows.push(std::mem::take(&mut current));
            }
            current.push(block);
        }
    }
    if !current.is_empty() {
        rows.push(current);
    }

    let mut lines: Vec<String> = Vec::new();
    let mut rects: Vec<(String, Rect)> = Vec::new();
    let mut width = 0usize;
    let mut y = 0usize;

    for (row_idx, row) in rows.iter().enumerate() {
        if row_idx > 0 {
            for _ in 0..V_GAP {
                lines.push(String::new());
            }
            y += V_GAP;
        }
        let row_h = row.iter().map(Block::height).max().unwrap_or(0);
        let mut row_lines: Vec<String> = vec![String::new(); row_h];
        let mut x = 0usize;
        for (i, block) in row.iter().enumerate() {
            if i > 0 {
                x += H_GAP;
            }
            for (li, row_line) in row_lines.iter_mut().enumerate() {
                let cell = block.lines.get(li).map(String::as_str).unwrap_or("");
                let cur_len = AsciiCanvas::text_cells(row_line);
                row_line.extend(std::iter::repeat_n(' ', x.saturating_sub(cur_len)));
                row_line.push_str(&pad_to(cell, block.width));
            }
            for (alias, r) in &block.rects {
                rects.push((
                    alias.clone(),
                    Rect {
                        x: r.x + x,
                        y: r.y + y,
                        ..*r
                    },
                ));
            }
            x += block.width;
        }
        width = width.max(x);
        for line in &mut row_lines {
            while line.ends_with(' ') {
                line.pop();
            }
        }
        lines.extend(row_lines);
        y += row_h;
    }

    Block {
        lines,
        width,
        rects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::CharacterSet;

    fn simple_block(w: usize, h: usize, alias: &str) -> Block {
        let lines = vec!["x".repeat(w); h];
        let mut b = Block::from_lines(lines);
        b.rects.push((alias.to_string(), Rect { x: 0, y: 0, w, h }));
        b
    }

    #[test]
    fn rect_geometry() {
        let r = Rect {
            x: 2,
            y: 3,
            w: 10,
            h: 4,
        };
        assert_eq!(r.right(), 12);
        assert_eq!(r.bottom(), 7);
        assert_eq!(r.cx(), 7);
        assert_eq!(r.cy(), 5);
        let inner = Rect {
            x: 3,
            y: 4,
            w: 2,
            h: 2,
        };
        assert!(r.contains(&inner));
        assert!(!inner.contains(&r));
    }

    #[test]
    fn boxed_pads_content() {
        let chars = BoxChars::rectangle(CharacterSet::Ascii);
        let lines = boxed(&["hi".to_string(), "there".to_string()], &chars, 0);
        assert_eq!(lines[0], "+-------+");
        assert_eq!(lines[1], "| hi    |");
        assert_eq!(lines[2], "| there |");
        assert_eq!(lines[3], "+-------+");
    }

    #[test]
    fn framed_embeds_caption() {
        let chars = BoxChars::double(CharacterSet::Ascii);
        let inner = simple_block(10, 2, "a");
        let block = framed(inner, "Cap", &chars);
        assert!(block.lines[0].starts_with("#= Cap ="));
        assert_eq!(block.lines[0].chars().count(), block.width);
        // inner rect shifted by frame border + padding
        assert_eq!(
            block.rects[0].1,
            Rect {
                x: 2,
                y: 1,
                w: 10,
                h: 2
            }
        );
    }

    #[test]
    fn flow_places_blocks_in_rows() {
        let children = vec![
            (simple_block(4, 2, "a"), false),
            (simple_block(4, 2, "b"), false),
        ];
        let block = flow(children);
        // Same row: b to the right of a with H_GAP between
        let a = block.rects[0].1;
        let b = block.rects[1].1;
        assert_eq!(a.y, b.y);
        assert_eq!(b.x, a.right() + H_GAP);
    }

    #[test]
    fn flow_wraps_after_shapes_per_row() {
        let children: Vec<_> = (0..5)
            .map(|i| (simple_block(3, 1, &format!("e{}", i)), false))
            .collect();
        let block = flow(children);
        let last = block.rects[4].1;
        assert_eq!(last.x, 0);
        assert!(last.y > 0);
    }

    #[test]
    fn flow_gives_boundaries_their_own_row() {
        let children = vec![
            (simple_block(4, 1, "a"), false),
            (simple_block(6, 3, "bound"), true),
            (simple_block(4, 1, "b"), false),
        ];
        let block = flow(children);
        let a = block.rects[0].1;
        let bound = block.rects[1].1;
        let b = block.rects[2].1;
        assert_eq!(bound.x, 0);
        assert!(bound.y > a.y);
        assert!(b.y > bound.y);
    }
}
