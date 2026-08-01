//! Block diagram renderer
//!
//! Draws the positioned grid onto an [`AsciiCanvas`]: one box per block with
//! shape-specific borders, nested composites as double-line frames, block
//! arrows as fat line arrows, and edges overlaid between block borders with
//! simple straight/L-shaped routing.

use super::database::{ArrowDir, ArrowHead, BlockDiagram, BlockShape};
use super::layout::{BlockLayout, PlacedBlock};
use crate::core::{wrap_label, AsciiCanvas, BoxChars, CharacterSet, LineChars, RenderConfig};
use tracing::{debug, span, warn, Level};
use unicode_width::UnicodeWidthStr;

/// Maximum label width before wrapping (matches the layout module)
const MAX_LABEL_WIDTH: usize = 26;

/// Renderer for block diagrams
pub struct BlockRenderer {
    style: CharacterSet,
}

impl BlockRenderer {
    /// Create a renderer for the given configuration
    pub fn new(config: RenderConfig) -> Self {
        Self {
            style: config.style,
        }
    }

    /// Render the laid-out diagram to a string
    pub fn render(&self, diagram: &BlockDiagram, layout: &BlockLayout) -> String {
        let render_span = span!(
            Level::INFO,
            "render_block",
            width = layout.width,
            height = layout.height
        );
        let _enter = render_span.enter();

        let mut canvas = AsciiCanvas::new(layout.width, layout.height);
        for placed in &layout.placed {
            self.draw_block(&mut canvas, diagram, placed);
        }
        for edge in &diagram.edges {
            self.draw_edge(&mut canvas, layout, edge);
        }
        debug!("Block rendering completed");
        canvas.to_string()
    }

    fn draw_block(&self, canvas: &mut AsciiCanvas, diagram: &BlockDiagram, p: &PlacedBlock) {
        let block = &diagram.blocks[p.idx];
        if p.idx == diagram.root() {
            return; // invisible root
        }
        match &block.shape {
            BlockShape::Space => {}
            BlockShape::BlockArrow(dirs) => {
                self.draw_block_arrow(canvas, p, &block.label, dirs);
            }
            BlockShape::Composite => self.draw_composite(canvas, p, &block.label),
            shape => self.draw_leaf(canvas, p, &block.label, shape),
        }
    }

    /// Draw a composite frame (double-line box, optional embedded title)
    fn draw_composite(&self, canvas: &mut AsciiCanvas, p: &PlacedBlock, label: &str) {
        let chars = BoxChars::double(self.style);
        draw_frame(canvas, p.x, p.y, p.w, p.h, &FrameChars::from_box(&chars));
        let title = label.trim();
        if !title.is_empty() && p.w > UnicodeWidthStr::width(title) + 4 {
            let text = format!(" {title} ");
            let tx = p.x + (p.w - UnicodeWidthStr::width(text.as_str())) / 2;
            canvas.draw_text(tx, p.y, &text);
        }
    }

    /// Draw a leaf block with shape-specific border characters
    fn draw_leaf(
        &self,
        canvas: &mut AsciiCanvas,
        p: &PlacedBlock,
        label: &str,
        shape: &BlockShape,
    ) {
        if p.w < 2 || p.h < 2 {
            return;
        }
        let ascii = self.style.is_ascii() || self.style == CharacterSet::Compact;
        let rect = BoxChars::rectangle(self.style);
        let round = BoxChars::rounded(self.style);

        let frame = match shape {
            BlockShape::Round => FrameChars::from_box(&round),
            BlockShape::Stadium | BlockShape::Cylinder => FrameChars {
                left: '(',
                right: ')',
                ..FrameChars::from_box(&round)
            },
            BlockShape::Circle => FrameChars {
                tl: '(',
                tr: ')',
                bl: '(',
                br: ')',
                left: '(',
                right: ')',
                ..FrameChars::from_box(&round)
            },
            BlockShape::DoubleCircle => FrameChars {
                tl: '(',
                tr: ')',
                bl: '(',
                br: ')',
                left: '(',
                right: ')',
                ..FrameChars::from_box(&round)
            },
            BlockShape::Diamond => FrameChars {
                tl: '/',
                tr: '\\',
                bl: '\\',
                br: '/',
                left: '<',
                right: '>',
                ..FrameChars::from_box(&rect)
            },
            BlockShape::Hexagon => FrameChars {
                tl: '/',
                tr: '\\',
                bl: '\\',
                br: '/',
                ..FrameChars::from_box(&rect)
            },
            BlockShape::LeanRight => FrameChars {
                tl: '/',
                tr: '/',
                bl: '/',
                br: '/',
                left: '/',
                right: '/',
                ..FrameChars::from_box(&rect)
            },
            BlockShape::LeanLeft => FrameChars {
                tl: '\\',
                tr: '\\',
                bl: '\\',
                br: '\\',
                left: '\\',
                right: '\\',
                ..FrameChars::from_box(&rect)
            },
            BlockShape::Trapezoid => FrameChars {
                tl: '/',
                tr: '\\',
                left: '/',
                right: '\\',
                ..FrameChars::from_box(&rect)
            },
            BlockShape::InvTrapezoid => FrameChars {
                tl: '\\',
                tr: '/',
                left: '\\',
                right: '/',
                ..FrameChars::from_box(&rect)
            },
            BlockShape::Asymmetric => FrameChars {
                left: '>',
                ..FrameChars::from_box(&rect)
            },
            _ => FrameChars::from_box(&rect),
        };
        draw_frame(canvas, p.x, p.y, p.w, p.h, &frame);

        // Extra decorations
        match shape {
            BlockShape::DoubleCircle => {
                for row in 1..p.h.saturating_sub(1) {
                    canvas.set_char(p.x + 1, p.y + row, '(');
                    canvas.set_char(p.x + p.w - 2, p.y + row, ')');
                }
            }
            BlockShape::Subroutine => {
                let v = if ascii { '|' } else { '│' };
                for row in 1..p.h.saturating_sub(1) {
                    canvas.set_char(p.x + 1, p.y + row, v);
                    canvas.set_char(p.x + p.w - 2, p.y + row, v);
                }
            }
            BlockShape::Cylinder if p.h >= 4 => {
                // Divider under the top border suggests a database lid
                let (l, m, r) = if ascii {
                    ('+', '-', '+')
                } else {
                    ('├', '─', '┤')
                };
                canvas.set_char(p.x, p.y + 1, l);
                for i in 1..p.w - 1 {
                    canvas.set_char(p.x + i, p.y + 1, m);
                }
                canvas.set_char(p.x + p.w - 1, p.y + 1, r);
            }
            _ => {}
        }

        // Label: centered in the interior
        let top = p.y + 1 + usize::from(matches!(shape, BlockShape::Cylinder) && p.h >= 4);
        let interior_h = (p.y + p.h - 1).saturating_sub(top);
        let lines = wrap_label(label, MAX_LABEL_WIDTH);
        let start_y = top + interior_h.saturating_sub(lines.len()) / 2;
        for (i, line) in lines.iter().enumerate() {
            let ly = start_y + i;
            if ly <= p.y || ly >= p.y + p.h - 1 {
                continue;
            }
            let lw = UnicodeWidthStr::width(line.as_str());
            let lx = p.x + (p.w.saturating_sub(lw)) / 2;
            canvas.draw_text(lx.max(p.x + 1), ly, line);
        }
    }

    /// Draw a fat block arrow filling its cell
    fn draw_block_arrow(
        &self,
        canvas: &mut AsciiCanvas,
        p: &PlacedBlock,
        label: &str,
        dirs: &[ArrowDir],
    ) {
        if p.w < 3 || p.h < 1 {
            return;
        }
        let lines = LineChars::new(self.style);
        let mid_y = p.y + p.h / 2;
        let mid_x = p.x + p.w / 2;

        let mut left = false;
        let mut right = false;
        let mut up = false;
        let mut down = false;
        for d in dirs {
            match d {
                ArrowDir::Left => left = true,
                ArrowDir::Right => right = true,
                ArrowDir::Up => up = true,
                ArrowDir::Down => down = true,
                ArrowDir::X => {
                    left = true;
                    right = true;
                }
                ArrowDir::Y => {
                    up = true;
                    down = true;
                }
            }
        }

        if left || right {
            for i in 0..p.w {
                canvas.set_char(p.x + i, mid_y, lines.horizontal);
            }
            if left {
                canvas.set_char(p.x, mid_y, lines.arrow_left);
            }
            if right {
                canvas.set_char(p.x + p.w - 1, mid_y, lines.arrow_right);
            }
        }
        if up || down {
            for row in 0..p.h {
                canvas.set_char(mid_x, p.y + row, lines.vertical);
            }
            if up {
                canvas.set_char(mid_x, p.y, lines.arrow_up);
            }
            if down {
                canvas.set_char(mid_x, p.y + p.h - 1, lines.arrow_down);
            }
        }

        let label = label.trim();
        if !label.is_empty() {
            let text = format!(" {label} ");
            canvas.draw_text_centered(mid_x, mid_y, &text);
        }
    }

    /// Overlay an edge between two block rectangles
    fn draw_edge(
        &self,
        canvas: &mut AsciiCanvas,
        layout: &BlockLayout,
        edge: &super::database::BlockEdge,
    ) {
        let (Some(&from), Some(&to)) = (
            layout.rect_by_id.get(&edge.from),
            layout.rect_by_id.get(&edge.to),
        ) else {
            warn!(from = %edge.from, to = %edge.to, "Skipping edge with unknown endpoint");
            return;
        };
        let lines = LineChars::new(self.style);
        let (fx, fy, fw, fh) = from;
        let (tx, ty, tw, th) = to;

        let x_overlap = overlap((fx, fx + fw), (tx, tx + tw));
        let y_overlap = overlap((fy, fy + fh), (ty, ty + th));

        if let Some(cx) = x_overlap {
            if ty >= fy + fh {
                // Straight down
                let y0 = fy + fh;
                let y1 = ty.saturating_sub(1);
                for y in y0..y1 {
                    stamp(canvas, cx, y, lines.vertical);
                }
                let head = self.head_char(edge.head, lines.arrow_down);
                canvas.set_char(cx, y1, head);
                self.edge_label(canvas, edge, cx + 2, (y0 + y1) / 2);
                return;
            }
            if fy >= ty + th {
                // Straight up
                let y0 = ty + th;
                let y1 = fy.saturating_sub(1);
                for y in (y0 + 1)..=y1 {
                    stamp(canvas, cx, y, lines.vertical);
                }
                let head = self.head_char(edge.head, lines.arrow_up);
                canvas.set_char(cx, y0, head);
                self.edge_label(canvas, edge, cx + 2, y0 + (y1.saturating_sub(y0)) / 2);
                return;
            }
        }
        if let Some(cy) = y_overlap {
            if tx >= fx + fw {
                // Straight right
                let x0 = fx + fw;
                let x1 = tx.saturating_sub(1);
                for x in x0..x1 {
                    stamp(canvas, x, cy, lines.horizontal);
                }
                let head = self.head_char(edge.head, lines.arrow_right);
                canvas.set_char(x1, cy, head);
                self.edge_label(canvas, edge, (x0 + x1) / 2, cy.saturating_sub(1));
                return;
            }
            if fx >= tx + tw {
                // Straight left
                let x0 = tx + tw;
                let x1 = fx.saturating_sub(1);
                for x in (x0 + 1)..=x1 {
                    stamp(canvas, x, cy, lines.horizontal);
                }
                let head = self.head_char(edge.head, lines.arrow_left);
                canvas.set_char(x0, cy, head);
                self.edge_label(canvas, edge, x0 + (x1 - x0) / 2, cy.saturating_sub(1));
                return;
            }
        }

        // L-route: vertical from source, then horizontal into the target side
        let fcx = fx + fw / 2;
        let tcy = ty + th / 2;
        let going_down = tcy >= fy + fh;
        let (y0, y1) = if going_down {
            (fy + fh, tcy)
        } else {
            (tcy, fy.saturating_sub(1))
        };
        for y in y0..=y1 {
            if y != tcy {
                stamp(canvas, fcx, y, lines.vertical);
            }
        }
        let ascii = self.style.is_ascii() || self.style == CharacterSet::Compact;
        let to_right = tx + tw / 2 >= fcx;
        let corner = if ascii {
            '+'
        } else {
            match (going_down, to_right) {
                (true, true) => '╰',
                (true, false) => '╯',
                (false, true) => '╭',
                (false, false) => '╮',
            }
        };
        canvas.set_char(fcx, tcy, corner);
        if to_right {
            let end = tx.saturating_sub(1);
            for x in (fcx + 1)..end {
                stamp(canvas, x, tcy, lines.horizontal);
            }
            let head = self.head_char(edge.head, lines.arrow_right);
            canvas.set_char(end, tcy, head);
            self.edge_label(canvas, edge, (fcx + end) / 2, tcy.saturating_sub(1));
        } else {
            let end = tx + tw;
            for x in (end + 1)..fcx {
                stamp(canvas, x, tcy, lines.horizontal);
            }
            let head = self.head_char(edge.head, lines.arrow_left);
            canvas.set_char(end, tcy, head);
            self.edge_label(canvas, edge, (end + fcx) / 2, tcy.saturating_sub(1));
        }
    }

    /// Character for the arrowhead at the target end
    fn head_char(&self, head: ArrowHead, point: char) -> char {
        match head {
            ArrowHead::Point => point,
            ArrowHead::Cross => 'x',
            ArrowHead::Circle => 'o',
            ArrowHead::None => {
                if self.style.is_ascii() || self.style == CharacterSet::Compact {
                    '-'
                } else {
                    '─'
                }
            }
        }
    }

    /// Draw an edge label near the given point
    fn edge_label(
        &self,
        canvas: &mut AsciiCanvas,
        edge: &super::database::BlockEdge,
        x: usize,
        y: usize,
    ) {
        if let Some(label) = &edge.label {
            canvas.draw_text_centered(x, y, label);
        }
    }
}

/// Write a character only onto blank canvas cells (edges must not corrupt
/// boxes they cross)
fn stamp(canvas: &mut AsciiCanvas, x: usize, y: usize, c: char) {
    if canvas.get_char(x, y) == ' ' {
        canvas.set_char(x, y, c);
    }
}

/// Border characters for one rectangular frame
struct FrameChars {
    tl: char,
    tr: char,
    bl: char,
    br: char,
    top: char,
    bottom: char,
    left: char,
    right: char,
}

impl FrameChars {
    fn from_box(b: &BoxChars) -> Self {
        Self {
            tl: b.top_left,
            tr: b.top_right,
            bl: b.bottom_left,
            br: b.bottom_right,
            top: b.horizontal,
            bottom: b.horizontal,
            left: b.vertical,
            right: b.vertical,
        }
    }
}

/// Draw a rectangular frame with the given characters
fn draw_frame(canvas: &mut AsciiCanvas, x: usize, y: usize, w: usize, h: usize, f: &FrameChars) {
    if w < 2 || h < 2 {
        return;
    }
    canvas.set_char(x, y, f.tl);
    canvas.set_char(x + w - 1, y, f.tr);
    canvas.set_char(x, y + h - 1, f.bl);
    canvas.set_char(x + w - 1, y + h - 1, f.br);
    for i in 1..w - 1 {
        canvas.set_char(x + i, y, f.top);
        canvas.set_char(x + i, y + h - 1, f.bottom);
    }
    for row in 1..h - 1 {
        canvas.set_char(x, y + row, f.left);
        canvas.set_char(x + w - 1, y + row, f.right);
    }
}

/// Midpoint of the overlap of two half-open ranges, if any
fn overlap(a: (usize, usize), b: (usize, usize)) -> Option<usize> {
    let lo = a.0.max(b.0);
    let hi = a.1.min(b.1);
    (lo < hi).then(|| lo + (hi - lo) / 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::block::layout::BlockLayoutEngine;
    use crate::plugins::block::parser::BlockParser;

    fn render(input: &str, style: CharacterSet) -> String {
        let d = BlockParser::new().parse(input).unwrap();
        let l = BlockLayoutEngine::new().layout(&d);
        BlockRenderer::new(RenderConfig {
            style,
            ..Default::default()
        })
        .render(&d, &l)
    }

    #[test]
    fn renders_simple_boxes_unicode() {
        let out = render("block\n  a b c\n", CharacterSet::Unicode);
        assert!(out.contains('┌'), "unicode corners:\n{out}");
        assert!(out.contains(" a "), "label a:\n{out}");
        assert!(out.contains(" c "), "label c:\n{out}");
    }

    #[test]
    fn renders_simple_boxes_ascii() {
        let out = render("block\n  a b\n", CharacterSet::Ascii);
        assert!(out.contains('+'), "ascii corners:\n{out}");
        assert!(!out.chars().any(|c| !c.is_ascii()), "pure ascii:\n{out}");
    }

    #[test]
    fn renders_wrapped_grid() {
        let out = render("block\n  columns 2\n  a b c\n", CharacterSet::Unicode);
        let a_line = out.lines().position(|l| l.contains(" a ")).unwrap();
        let c_line = out.lines().position(|l| l.contains(" c ")).unwrap();
        assert!(c_line > a_line, "c below a:\n{out}");
    }

    #[test]
    fn renders_composite_frame() {
        let out = render("block\n  block:ID\n    A\n  end\n", CharacterSet::Unicode);
        assert!(out.contains('╔'), "double frame:\n{out}");
        assert!(out.contains(" A "), "child label:\n{out}");
    }

    #[test]
    fn renders_horizontal_edge_through_space() {
        let out = render("block\n  A space B\n  A-->B\n", CharacterSet::Unicode);
        assert!(out.contains('▶'), "arrowhead:\n{out}");
        assert!(out.contains('─'), "edge line:\n{out}");
    }

    #[test]
    fn renders_vertical_edge() {
        let out = render(
            "block\n  columns 1\n  A\n  space\n  B\n  A --> B\n",
            CharacterSet::Unicode,
        );
        assert!(out.contains('▼'), "down arrowhead:\n{out}");
    }

    #[test]
    fn renders_edge_label() {
        let out = render(
            "block\n  A space:2 B\n  A-- \"X\" -->B\n",
            CharacterSet::Unicode,
        );
        assert!(out.contains('X'), "edge label:\n{out}");
    }

    #[test]
    fn renders_block_arrow() {
        let out = render("block\n  ar<[\"go\"]>(right)\n", CharacterSet::Unicode);
        assert!(out.contains('▶'), "fat arrow:\n{out}");
        assert!(out.contains("go"), "arrow label:\n{out}");
    }

    #[test]
    fn renders_cylinder_divider() {
        let out = render("block\n  db[(\"DB\")]\n", CharacterSet::Unicode);
        assert!(out.contains('├'), "cylinder divider:\n{out}");
        assert!(out.contains("DB"), "cylinder label:\n{out}");
    }

    #[test]
    fn ascii_mode_has_no_unicode_anywhere() {
        let out = render(
            "block\n  columns 2\n  db[(\"DB\")] c((\"c\"))\n  block:ID\n    A\n  end\n  ar<[\"x\"]>(down)\n  A --> db\n",
            CharacterSet::Ascii,
        );
        assert!(
            !out.chars().any(|c| !c.is_ascii()),
            "pure ascii output:\n{out}"
        );
    }
}
