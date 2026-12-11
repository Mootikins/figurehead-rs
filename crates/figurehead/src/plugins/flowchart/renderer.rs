//! ASCII rendering implementation for flowcharts
//!
//! Converts positioned nodes into ASCII diagrams using various character sets.

use anyhow::Result;
use tracing::{debug, info, span, trace, Level};

use super::layout::wrap_node_label;
use super::{FlowchartDatabase, FlowchartLayoutAlgorithm, PositionedNode, PositionedSubgraph};
use crate::core::graph::{draw_routes, with_footnotes, EdgeGlyphs, Lines, Mark, Route, Side};
use crate::core::{
    text_cells, AsciiCanvas, BoxChars, CharacterSet, Database, Diagnostics, DiamondStyle, EdgeType,
    LayoutAlgorithm, NodeShape, Rect, Renderer,
};

/// Flowchart ASCII renderer
pub struct FlowchartRenderer {
    style: CharacterSet,
    diamond_style: DiamondStyle,
    max_width: Option<usize>,
    compact: bool,
    label_width_override: Option<usize>,
}

impl FlowchartRenderer {
    /// Create a new renderer with default Unicode style and Box diamond
    pub fn new() -> Self {
        Self {
            style: CharacterSet::Unicode,
            diamond_style: DiamondStyle::Box,
            max_width: None,
            compact: false,
            label_width_override: None,
        }
    }

    /// Create a new renderer with a specific character set
    pub fn with_style(style: CharacterSet) -> Self {
        Self {
            style,
            diamond_style: DiamondStyle::Box,
            max_width: None,
            compact: false,
            label_width_override: None,
        }
    }

    /// Create a new renderer with specific character set and diamond style
    pub fn with_styles(style: CharacterSet, diamond_style: DiamondStyle) -> Self {
        Self {
            style,
            diamond_style,
            max_width: None,
            compact: false,
            label_width_override: None,
        }
    }

    /// Create a new renderer with a render config
    pub fn with_config(config: crate::core::RenderConfig) -> Self {
        Self {
            style: config.style,
            diamond_style: config.diamond_style,
            max_width: config.max_width,
            compact: config.compact,
            label_width_override: None,
        }
    }

    fn label_width(&self) -> usize {
        self.label_width_override
            .unwrap_or_else(|| super::effective_label_width(self.max_width))
    }

    /// Get the current character set
    pub fn style(&self) -> CharacterSet {
        self.style
    }

    /// Get the current diamond style
    pub fn diamond_style(&self) -> DiamondStyle {
        self.diamond_style
    }

    fn draw_node(
        &self,
        canvas: &mut AsciiCanvas,
        node: &PositionedNode,
        shape: NodeShape,
        label: &str,
    ) {
        // A tall or inline diamond has one row for its text: it shows the
        // lines of a `<br>` label joined (its size uses the joined text).
        let flat_label = label.replace('\n', " ");
        let diamond_label = match self.diamond_style {
            DiamondStyle::Box => label,
            DiamondStyle::Tall | DiamondStyle::Inline => flat_label.as_str(),
        };
        match shape {
            NodeShape::Rectangle => {
                self.draw_rectangle(canvas, node, label, BoxChars::rectangle(self.style))
            }
            NodeShape::Subroutine => self.draw_subroutine(canvas, node, label),
            NodeShape::RoundedRect => {
                self.draw_rectangle(canvas, node, label, BoxChars::rounded(self.style))
            }
            NodeShape::Stadium => self.draw_stadium(canvas, node, label),
            NodeShape::Diamond => self.draw_diamond(canvas, node, diamond_label),
            NodeShape::Circle | NodeShape::Terminal => self.draw_circle(canvas, node, label),
            NodeShape::DoubleCircle => self.draw_double_circle(canvas, node, label),
            NodeShape::Hexagon => self.draw_hexagon(canvas, node, label),
            NodeShape::Asymmetric => self.draw_asymmetric(canvas, node, label),
            NodeShape::Cylinder => self.draw_cylinder(canvas, node, label),
            NodeShape::Parallelogram => self.draw_parallelogram(canvas, node, label),
            NodeShape::ParallelogramAlt => self.draw_parallelogram_alt(canvas, node, label),
            NodeShape::Trapezoid => self.draw_trapezoid(canvas, node, label),
            NodeShape::TrapezoidAlt => self.draw_trapezoid_alt(canvas, node, label),
        }
    }

    /// Draw a subgraph boundary without its title
    fn draw_subgraph(&self, canvas: &mut AsciiCanvas, subgraph: &PositionedSubgraph) {
        let frame = Rect::new(subgraph.x, subgraph.y, subgraph.width, subgraph.height);
        canvas.draw_frame(frame, &BoxChars::double(self.style));
    }

    /// Write the title of a subgraph on its top border
    fn draw_subgraph_title(&self, canvas: &mut AsciiCanvas, subgraph: &PositionedSubgraph) {
        if !subgraph.title.is_empty() {
            let title = format!(" {} ", subgraph.title);
            canvas.draw_text(subgraph.title_x, subgraph.y, &title);
        }
    }

    fn draw_rectangle(
        &self,
        canvas: &mut AsciiCanvas,
        node: &PositionedNode,
        label: &str,
        chars: BoxChars,
    ) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        // Top border
        canvas.set_char(x, y, chars.top_left);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y, chars.horizontal);
        }
        canvas.set_char(x + w - 1, y, chars.top_right);

        // Sides and content
        for row in 1..h - 1 {
            canvas.set_char(x, y + row, chars.vertical);
            canvas.set_char(x + w - 1, y + row, chars.vertical);
        }

        // Wrap and draw label(s) centered vertically and horizontally
        let lines = wrap_node_label(label, self.label_width());
        let total_lines = lines.len();
        let start_y = y + (h.saturating_sub(total_lines)) / 2;

        for (i, line) in lines.iter().enumerate() {
            let line_width = text_cells(line.as_str());
            let label_x = x + (w.saturating_sub(line_width)) / 2;
            let label_y = start_y + i;
            if label_y > y && label_y < y + h - 1 {
                canvas.draw_text(label_x.max(x + 1), label_y, line);
            }
        }

        // Bottom border
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y + h - 1, chars.horizontal);
        }
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);
    }

    fn draw_subroutine(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        self.draw_rectangle(canvas, node, label, BoxChars::rectangle(self.style));

        // Add the inner vertical lines that characterize subroutines
        if node.width > 4 && node.height > 2 {
            let left = node.x + 1;
            let right = node.x + node.width - 2;
            for row in node.y + 1..node.y + node.height - 1 {
                let pipe = if self.style.is_ascii() { '|' } else { '│' };
                canvas.set_char(left, row, pipe);
                canvas.set_char(right, row, pipe);
            }
        }
    }

    fn draw_hexagon(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        // Top slant
        if w > 2 {
            canvas.set_char(x + 1, y, '/');
            for i in x + 2..x + w - 2 {
                canvas.set_char(i, y, '-');
            }
            canvas.set_char(x + w - 2, y, '\\');
        }

        // Middle
        let mid_y = y + h / 2;
        canvas.set_char(x, mid_y, '<');
        canvas.set_char(x + w - 1, mid_y, '>');
        self.draw_lines(canvas, node, label, 1);

        // Upper and lower slants
        for row in 1..h - 1 {
            let current_y = y + row;
            if current_y == mid_y {
                continue;
            }
            canvas.set_char(x, current_y, '/');
            canvas.set_char(x + w - 1, current_y, '\\');
        }

        // Bottom slant
        if w > 2 {
            canvas.set_char(x + 1, y + h - 1, '\\');
            for i in x + 2..x + w - 2 {
                canvas.set_char(i, y + h - 1, '-');
            }
            canvas.set_char(x + w - 2, y + h - 1, '/');
        }
    }

    fn draw_asymmetric(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        // Start with a rectangle base; it already draws the
        // CharacterSet-appropriate corners on the right edge.
        let chars = BoxChars::rectangle(self.style);
        self.draw_rectangle(canvas, node, label, chars);

        // Replace the right edge with an angled flag tip
        let mid_y = node.y + node.height / 2;
        let tip_x = node.x + node.width - 1;
        canvas.set_char(tip_x, mid_y, '>');
        if node.height > 2 {
            canvas.set_char(tip_x, node.y, chars.top_right);
            canvas.set_char(tip_x, node.y + node.height - 1, chars.bottom_right);
        }
    }

    fn draw_cylinder(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        // Top rim using braille dots for a softer curve
        let rim = if self.style.is_ascii() { '=' } else { '⠒' };
        let top_left = if self.style.is_ascii() { '+' } else { '╭' };
        let top_right = if self.style.is_ascii() { '+' } else { '╮' };
        canvas.set_char(x, y, top_left);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y, rim);
        }
        canvas.set_char(x + w - 1, y, top_right);

        // Middle walls and label
        for row in 1..h - 1 {
            let wall = if self.style.is_ascii() { '|' } else { '│' };
            canvas.set_char(x, y + row, wall);
            canvas.set_char(x + w - 1, y + row, wall);
        }
        self.draw_lines(canvas, node, label, 1);

        // Bottom rim mirrors top
        let bottom_left = if self.style.is_ascii() { '+' } else { '╰' };
        let bottom_right = if self.style.is_ascii() { '+' } else { '╯' };
        canvas.set_char(x, y + h - 1, bottom_left);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y + h - 1, rim);
        }
        canvas.set_char(x + w - 1, y + h - 1, bottom_right);
    }

    fn draw_parallelogram(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        for row in 0..h {
            let row_y = y + row;
            let offset = row % 2; // small zig to hint slant without exceeding width
            let left_x = x + offset;
            let right_x = x + w - 1 - offset;

            // Fill top/bottom with angled ends
            if row == 0 {
                canvas.set_char(left_x, row_y, '/');
                for i in left_x + 1..right_x {
                    let line = if self.style.is_ascii() { '-' } else { '─' };
                    canvas.set_char(i, row_y, line);
                }
                canvas.set_char(right_x, row_y, '/');
            } else if row == h - 1 {
                canvas.set_char(left_x, row_y, '\\');
                for i in left_x + 1..right_x {
                    let line = if self.style.is_ascii() { '-' } else { '─' };
                    canvas.set_char(i, row_y, line);
                }
                canvas.set_char(right_x, row_y, '\\');
            } else {
                canvas.set_char(left_x, row_y, '/');
                canvas.set_char(right_x, row_y, '/');
            }
        }
        self.draw_lines(canvas, node, label, 2);
    }

    fn draw_trapezoid(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        let top_padding = w.min(4) / 2;
        let span_char = if self.style.is_ascii() { '-' } else { '⠒' };

        // Top edge narrower
        let top_left = x + top_padding;
        let top_right = x + w - 1 - top_padding;
        canvas.set_char(top_left, y, '/');
        for i in top_left + 1..top_right {
            canvas.set_char(i, y, span_char);
        }
        canvas.set_char(top_right, y, '\\');

        // Sides: from the narrow top to the full base, in even steps
        let slant = |row: usize| top_padding * (h - 1 - row) / (h - 1).max(1);
        for row in 1..h - 1 {
            canvas.set_char(x + slant(row), y + row, '/');
            canvas.set_char(x + w - 1 - slant(row), y + row, '\\');
        }
        // Each row of text one cell inside the sides of that row
        self.draw_lines_in(canvas, node, label, |row| slant(row) + 2);

        // Base
        let base_left = if self.style.is_ascii() { '+' } else { '└' };
        let base_right = if self.style.is_ascii() { '+' } else { '┘' };
        canvas.set_char(x, y + h - 1, base_left);
        for i in x + 1..x + w - 1 {
            let line = if self.style.is_ascii() { '-' } else { '─' };
            canvas.set_char(i, y + h - 1, line);
        }
        canvas.set_char(x + w - 1, y + h - 1, base_right);
    }

    fn draw_diamond(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        // First check diamond_style for Box and Inline
        match self.diamond_style {
            DiamondStyle::Box => {
                // Compact 3-line box with diamond corners:
                // ◆─────────◆
                // │ decide  │
                // ◆─────────◆
                let corner = if self.style.is_ascii() { '+' } else { '◆' };
                let horiz = if self.style.is_ascii() { '-' } else { '─' };
                let vert = if self.style.is_ascii() { '|' } else { '│' };

                // Top row
                canvas.set_char(x, y, corner);
                for i in x + 1..x + w - 1 {
                    canvas.set_char(i, y, horiz);
                }
                canvas.set_char(x + w - 1, y, corner);

                // Middle rows with the lines of the label
                for row in y + 1..y + h - 1 {
                    canvas.set_char(x, row, vert);
                    canvas.set_char(x + w - 1, row, vert);
                }
                self.draw_lines(canvas, node, label, 1);

                // Bottom row
                canvas.set_char(x, y + h - 1, corner);
                for i in x + 1..x + w - 1 {
                    canvas.set_char(i, y + h - 1, horiz);
                }
                canvas.set_char(x + w - 1, y + h - 1, corner);
                return;
            }
            DiamondStyle::Inline => {
                // Minimal single-line inline style:
                // ◆ decide ◆
                let diamond = if self.style.is_ascii() { '<' } else { '◆' };
                let mid_y = y + h / 2;

                canvas.set_char(x, mid_y, diamond);
                let label_x = x + 2;
                canvas.draw_text(label_x, mid_y, label);
                canvas.set_char(x + w - 1, mid_y, diamond);
                return;
            }
            DiamondStyle::Tall => {
                // Fall through to CharacterSet-based rendering below
            }
        }

        // Tall diamond style - use CharacterSet-based rendering
        match self.style {
            CharacterSet::Compact => {
                // Compact diamond using box drawing diagonals ╱╲ (U+2571-2572):
                //   _╱╲_
                //   ◁ X ▷
                //   ‾╲╱‾
                let mid_y = y + h / 2;
                let center_x = x + w / 2;

                // Top row: underscores with ╱╲ cap
                for i in (x + 1)..center_x {
                    canvas.set_char(i, y, '_');
                }
                canvas.set_char(center_x, y, '╱');
                canvas.set_char(center_x + 1, y, '╲');
                for i in (center_x + 2)..(x + w - 1) {
                    canvas.set_char(i, y, '_');
                }

                // Middle row: triangle points and label
                canvas.set_char(x, mid_y, '◁');
                canvas.set_char(x + w - 1, mid_y, '▷');
                let label_x = x + (w.saturating_sub(text_cells(label))) / 2;
                canvas.draw_text(label_x.max(x + 1), mid_y, label);

                // Bottom row: overlines with ╲╱ cap
                let bot_y = y + h - 1;
                for i in (x + 1)..center_x {
                    canvas.set_char(i, bot_y, '‾');
                }
                canvas.set_char(center_x, bot_y, '╲');
                canvas.set_char(center_x + 1, bot_y, '╱');
                for i in (center_x + 2)..(x + w - 1) {
                    canvas.set_char(i, bot_y, '‾');
                }
            }
            CharacterSet::UnicodeMath => {
                // UnicodeMath diamond with staggered ⟋⟍ diagonals and ⧼⧽ points
                //
                // Short (h <= 3): Compact bar style
                //   __⟋⟍__
                //   ⧼ X  ⧽
                //   ‾‾⟍⟋‾‾
                //
                // Tall (h > 3): Full staggered diagonals
                //       ⟋⟍
                //     ⟋    ⟍
                //    ⧼  X   ⧽
                //     ⟍    ⟋
                //       ⟍⟋
                let mid_y = y + h / 2;
                let center_x = x + w / 2;

                if h <= 3 {
                    // Compact: 3-row bar style with center cap
                    // Top bar: underscores with ⟋⟍ cap
                    for i in (x + 1)..center_x {
                        canvas.set_char(i, y, '_');
                    }
                    canvas.set_char(center_x, y, '⟋');
                    canvas.set_char(center_x + 1, y, '⟍');
                    for i in (center_x + 2)..(x + w - 1) {
                        canvas.set_char(i, y, '_');
                    }

                    // Middle row: brackets and label
                    canvas.set_char(x, mid_y, '⧼');
                    canvas.set_char(x + w - 1, mid_y, '⧽');
                    let label_x = x + (w.saturating_sub(text_cells(label))) / 2;
                    canvas.draw_text(label_x.max(x + 1), mid_y, label);

                    // Bottom bar: overlines with ⟍⟋ cap
                    let bot_y = y + h - 1;
                    for i in (x + 1)..center_x {
                        canvas.set_char(i, bot_y, '‾');
                    }
                    canvas.set_char(center_x, bot_y, '⟍');
                    canvas.set_char(center_x + 1, bot_y, '⟋');
                    for i in (center_x + 2)..(x + w - 1) {
                        canvas.set_char(i, bot_y, '‾');
                    }
                } else {
                    // Tall: full staggered diagonals
                    let half_h = h / 2;

                    // Top point
                    canvas.set_char(center_x, y, '⟋');
                    canvas.set_char(center_x + 1, y, '⟍');

                    // Upper expanding rows - stagger 2 chars per row for shallower angle
                    for row in 1..half_h {
                        let offset = row * 2;
                        let left_x = center_x.saturating_sub(offset);
                        let right_x = center_x + 1 + offset;
                        canvas.set_char(left_x, y + row, '⟋');
                        canvas.set_char(right_x, y + row, '⟍');
                    }

                    // Middle row with brackets and label
                    canvas.set_char(x, mid_y, '⧼');
                    canvas.set_char(x + w - 1, mid_y, '⧽');
                    let label_x = x + (w.saturating_sub(text_cells(label))) / 2;
                    canvas.draw_text(label_x.max(x + 1), mid_y, label);

                    // Lower contracting rows - staggered
                    for row in 1..half_h {
                        let offset = (half_h - row) * 2;
                        let left_x = center_x.saturating_sub(offset);
                        let right_x = center_x + 1 + offset;
                        canvas.set_char(left_x, mid_y + row, '⟍');
                        canvas.set_char(right_x, mid_y + row, '⟋');
                    }

                    // Bottom point
                    canvas.set_char(center_x, y + h - 1, '⟍');
                    canvas.set_char(center_x + 1, y + h - 1, '⟋');
                }
            }
            _ => {
                // Default ASCII/Unicode: steep /\ diagonals
                //     /\        row 0: top point
                //    /  \       row 1: expanding
                //   <text>      row 2: middle (widest, with label)
                //    \  /       row 3: contracting
                //     \/        row 4: bottom point
                let mid_y = y + h / 2;
                let half_h = h / 2;
                let center_x = x + w / 2;

                // Top point
                canvas.set_char(center_x, y, '/');
                canvas.set_char(center_x + 1, y, '\\');

                // Upper expanding rows (between top point and middle)
                for row in 1..half_h {
                    let left_x = center_x.saturating_sub(row);
                    let right_x = center_x + 1 + row;
                    canvas.set_char(left_x, y + row, '/');
                    canvas.set_char(right_x, y + row, '\\');
                }

                // Middle row with label
                canvas.set_char(x, mid_y, '<');
                canvas.set_char(x + w - 1, mid_y, '>');
                let label_x = x + (w.saturating_sub(text_cells(label))) / 2;
                canvas.draw_text(label_x.max(x + 1), mid_y, label);

                // Lower contracting rows (between middle and bottom point)
                for row in 1..half_h {
                    let left_x = center_x.saturating_sub(half_h - row);
                    let right_x = center_x + 1 + (half_h - row);
                    canvas.set_char(left_x, mid_y + row, '\\');
                    canvas.set_char(right_x, mid_y + row, '/');
                }

                // Bottom point
                canvas.set_char(center_x, y + h - 1, '\\');
                canvas.set_char(center_x + 1, y + h - 1, '/');
            }
        }
    }

    fn draw_circle(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        // Top - use parentheses for both ASCII and Unicode
        for i in 0..w {
            let ch = if i == 0 {
                '('
            } else if i == w - 1 {
                ')'
            } else {
                '-'
            };
            canvas.set_char(x + i, y, ch);
        }

        // Middle
        for row in 1..h - 1 {
            canvas.set_char(x, y + row, '(');
            canvas.set_char(x + w - 1, y + row, ')');
        }

        self.draw_lines(canvas, node, label, 1);

        // Bottom
        for i in 0..w {
            let ch = if i == 0 {
                '('
            } else if i == w - 1 {
                ')'
            } else {
                '-'
            };
            canvas.set_char(x + i, y + h - 1, ch);
        }
    }

    /// Stadium (pill) shape: rounded corners with parenthesis sides
    fn draw_stadium(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        let horiz = if self.style.is_ascii() { '-' } else { '─' };
        let top_left = if self.style.is_ascii() { '/' } else { '╭' };
        let top_right = if self.style.is_ascii() { '\\' } else { '╮' };
        let bottom_left = if self.style.is_ascii() { '\\' } else { '╰' };
        let bottom_right = if self.style.is_ascii() { '/' } else { '╯' };

        // Top border
        canvas.set_char(x, y, top_left);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y, horiz);
        }
        canvas.set_char(x + w - 1, y, top_right);

        // Parenthesis sides
        for row in 1..h - 1 {
            canvas.set_char(x, y + row, '(');
            canvas.set_char(x + w - 1, y + row, ')');
        }

        // Label lines centered
        let lines = wrap_node_label(label, self.label_width());
        let start_y = y + (h.saturating_sub(lines.len())) / 2;
        for (i, line) in lines.iter().enumerate() {
            let line_width = text_cells(line.as_str());
            let label_x = x + (w.saturating_sub(line_width)) / 2;
            let label_y = start_y + i;
            if label_y > y && label_y < y + h - 1 {
                canvas.draw_text(label_x.max(x + 1), label_y, line);
            }
        }

        // Bottom border
        canvas.set_char(x, y + h - 1, bottom_left);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y + h - 1, horiz);
        }
        canvas.set_char(x + w - 1, y + h - 1, bottom_right);
    }

    /// Double circle: like circle but with doubled parenthesis walls
    fn draw_double_circle(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        // Top
        for i in 0..w {
            let ch = match i {
                0 => '(',
                1 => '(',
                _ if i == w - 1 => ')',
                _ if i == w - 2 => ')',
                _ => '-',
            };
            canvas.set_char(x + i, y, ch);
        }

        // Middle rows: double walls
        for row in 1..h - 1 {
            canvas.set_char(x, y + row, '(');
            canvas.set_char(x + 1, y + row, '(');
            canvas.set_char(x + w - 2, y + row, ')');
            canvas.set_char(x + w - 1, y + row, ')');
        }

        self.draw_lines(canvas, node, label, 2);

        // Bottom
        for i in 0..w {
            let ch = match i {
                0 => '(',
                1 => '(',
                _ if i == w - 1 => ')',
                _ if i == w - 2 => ')',
                _ => '-',
            };
            canvas.set_char(x + i, y + h - 1, ch);
        }
    }

    /// Parallelogram-alt (lean-left): mirrored slant using backslashes
    fn draw_parallelogram_alt(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        for row in 0..h {
            let row_y = y + row;
            let offset = row % 2; // small zig to hint slant without exceeding width
            let left_x = x + offset;
            let right_x = x + w - 1 - offset;

            if row == 0 || row == h - 1 {
                canvas.set_char(left_x, row_y, '\\');
                for i in left_x + 1..right_x {
                    let line = if self.style.is_ascii() { '-' } else { '─' };
                    canvas.set_char(i, row_y, line);
                }
                canvas.set_char(right_x, row_y, '\\');
            } else {
                canvas.set_char(left_x, row_y, '\\');
                canvas.set_char(right_x, row_y, '\\');
            }
        }
        self.draw_lines(canvas, node, label, 2);
    }

    /// Trapezoid-alt (inverted): wide top, narrow base
    fn draw_trapezoid_alt(&self, canvas: &mut AsciiCanvas, node: &PositionedNode, label: &str) {
        let x = node.x;
        let y = node.y;
        let w = node.width;
        let h = node.height;

        let bottom_padding = w.min(4) / 2;
        let span_char = if self.style.is_ascii() { '-' } else { '⠒' };

        // Top edge full width
        let top_left = if self.style.is_ascii() { '+' } else { '┌' };
        let top_right = if self.style.is_ascii() { '+' } else { '┐' };
        canvas.set_char(x, y, top_left);
        for i in x + 1..x + w - 1 {
            let line = if self.style.is_ascii() { '-' } else { '─' };
            canvas.set_char(i, y, line);
        }
        canvas.set_char(x + w - 1, y, top_right);

        // Sides converging inward, in even steps to the narrow base
        let slant = |row: usize| bottom_padding * row / (h - 1).max(1);
        for row in 1..h - 1 {
            canvas.set_char(x + slant(row), y + row, '\\');
            canvas.set_char(x + w - 1 - slant(row), y + row, '/');
        }
        self.draw_lines_in(canvas, node, label, |row| slant(row) + 2);

        // Narrow base
        let base_left = x + bottom_padding;
        let base_right = x + w - 1 - bottom_padding;
        canvas.set_char(base_left, y + h - 1, '\\');
        for i in base_left + 1..base_right {
            canvas.set_char(i, y + h - 1, span_char);
        }
        canvas.set_char(base_right, y + h - 1, '/');
    }
    /// The lines of `label`, each centered between the columns `inset` cells
    /// inside the left and the right side of the node, and the lines together
    /// centered in the rows between its top and its bottom row
    fn draw_lines(
        &self,
        canvas: &mut AsciiCanvas,
        node: &PositionedNode,
        label: &str,
        inset: usize,
    ) {
        self.draw_lines_in(canvas, node, label, |_| inset);
    }

    /// As `draw_lines`, with the inset of each row (from the top of the node)
    fn draw_lines_in(
        &self,
        canvas: &mut AsciiCanvas,
        node: &PositionedNode,
        label: &str,
        inset: impl Fn(usize) -> usize,
    ) {
        let (x, y, w, h) = (node.x, node.y, node.width, node.height);
        let lines = wrap_node_label(label, self.label_width());
        let start_y = y + h.saturating_sub(lines.len()) / 2;
        for (i, line) in lines.iter().enumerate() {
            let row = start_y + i;
            if row > y && row + 1 < y + h {
                let width = text_cells(line.as_str());
                let (left, right) = (x + inset(row - y), (x + w).saturating_sub(inset(row - y)));
                let at = left + right.saturating_sub(left + width) / 2;
                canvas.draw_text(at, row, line);
            }
        }
    }
}

impl FlowchartRenderer {
    /// The glyphs of an edge type
    fn glyphs(&self, edge_type: EdgeType) -> EdgeGlyphs {
        let style = self.style;
        let lines = match edge_type {
            EdgeType::DottedArrow | EdgeType::DottedLine | EdgeType::BiDottedArrow => {
                Lines::dotted(style)
            }
            EdgeType::ThickArrow | EdgeType::ThickLine | EdgeType::BiThickArrow => {
                Lines::thick(style)
            }
            _ => Lines::solid(style),
        };
        let marks = super::layout::marks(edge_type);
        let head = |kind: Option<crate::core::graph::MarkKind>| {
            kind.map(|_| match edge_type {
                EdgeType::OpenArrow | EdgeType::BiOpenArrow => Mark::same('o'),
                EdgeType::CrossArrow | EdgeType::BiCrossArrow => Mark::same('x'),
                EdgeType::DottedArrow | EdgeType::BiDottedArrow => Mark::hollow(style),
                _ => Mark::arrow(style),
            })
        };
        EdgeGlyphs {
            lines,
            start: head(marks.start),
            end: head(marks.end),
        }
    }

    /// A slanted or round shape has a blank cell inside its box next to a
    /// port (`/  red text/`). The line then stops one cell before the
    /// shape; this fills that cell, and moves the mark into it.
    fn close_insets(&self, canvas: &mut AsciiCanvas, routes: &[Option<Route>]) {
        let line = crate::core::LineChars::new(self.style);
        for route in routes.iter().flatten() {
            let ends = [route.cells.first(), route.cells.last()];
            for (end, side) in ends.into_iter().zip([route.toward.0, route.toward.1]) {
                let Some((x, y)) = end else { continue };
                let inset = match side {
                    Side::Top => y.checked_sub(1).map(|y| (x, y)),
                    Side::Bottom => Some((x, y + 1)),
                    Side::Left => x.checked_sub(1).map(|x| (x, y)),
                    Side::Right => Some((x + 1, y)),
                };
                let Some((ix, iy)) = inset else { continue };
                if ix >= canvas.width() || iy >= canvas.height() || canvas.get_char(ix, iy) != ' ' {
                    continue;
                }
                let run = match side {
                    Side::Left | Side::Right => line.horizontal,
                    Side::Top | Side::Bottom => line.vertical,
                };
                let here = canvas.get_char(x, y);
                let is_line = crate::core::line_bits(here).is_some();
                canvas.set_char(ix, iy, if is_line { run } else { here });
                if !is_line {
                    canvas.set_char(x, y, run);
                }
            }
        }
    }

    /// Render the database, and record each layout failure in
    /// `diagnostics`
    pub fn render_with(
        &self,
        database: &FlowchartDatabase,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let render_span = span!(
            Level::INFO,
            "render_flowchart",
            style = ?self.style,
            node_count = database.node_count(),
            edge_count = database.edge_count()
        );
        let _enter = render_span.enter();
        trace!("Starting flowchart rendering");

        let mut algorithm = FlowchartLayoutAlgorithm::new();
        algorithm.config_mut().diamond_style = self.diamond_style;
        algorithm.config_mut().max_width = self.max_width;
        algorithm.config_mut().compact = self.compact;
        algorithm.config_mut().max_label_width = self.label_width();
        let layout = algorithm.layout(database)?;
        if layout.nodes.is_empty() {
            debug!("Empty layout, returning empty string");
            return Ok(String::new());
        }
        diagnostics.layout(layout.problems.iter().cloned());

        let mut canvas = AsciiCanvas::new(layout.width.max(1), layout.height.max(1));
        // Outer frames first, so that nested frames draw on top
        let mut subgraphs: Vec<&PositionedSubgraph> = layout.subgraphs.iter().collect();
        subgraphs.sort_by_key(|s| s.depth);
        for subgraph in &subgraphs {
            self.draw_subgraph(&mut canvas, subgraph);
            self.draw_subgraph_title(&mut canvas, subgraph);
        }
        let drawer = Self {
            style: self.style,
            diamond_style: self.diamond_style,
            max_width: self.max_width,
            compact: self.compact,
            label_width_override: Some(layout.label_width),
        };
        for node in &layout.nodes {
            if let Some(data) = database.get_node(&node.id) {
                drawer.draw_node(&mut canvas, node, data.shape, &data.label);
            }
        }
        let routes: Vec<_> = layout.routes.iter().map(|(r, _)| r.clone()).collect();
        draw_routes(&mut canvas, &routes, |e| self.glyphs(layout.routes[e].1));
        self.close_insets(&mut canvas, &routes);
        for (text, x, y) in &layout.texts {
            canvas.draw_text(*x, *y, text);
        }
        let output = with_footnotes(canvas.to_string(), &layout.footnotes);
        info!(output_len = output.len(), "Rendering completed");
        Ok(output)
    }
}

impl Default for FlowchartRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer<FlowchartDatabase> for FlowchartRenderer {
    type Output = String;

    fn render(&self, database: &FlowchartDatabase) -> Result<Self::Output> {
        self.render_with(database, &mut Diagnostics::default())
    }

    fn name(&self) -> &'static str {
        "ascii"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{CharacterSet, Direction};

    #[test]
    fn test_basic_rendering() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(!output.is_empty());
        assert!(output.contains("Start"));
        assert!(output.contains("End"));
    }

    #[test]
    fn test_empty_database() {
        let db = FlowchartDatabase::new();
        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.is_empty());
    }

    #[test]
    fn test_diamond_shape() {
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);
        db.add_shaped_node("A", "Yes?", crate::core::NodeShape::Diamond)
            .unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.contains("Yes?"));
        // Diamond should have corner characters (◆ for Box style, < > for Tall)
        assert!(
            output.contains('◆') || output.contains('<') || output.contains('>'),
            "Expected diamond corner chars in: {}",
            output
        );
    }

    #[test]
    fn test_renderer_properties() {
        let renderer = FlowchartRenderer::new();
        assert_eq!(renderer.name(), "ascii");
    }

    #[test]
    fn test_edge_labels_are_drawn() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "End").unwrap();
        db.add_labeled_edge("A", "B", EdgeType::Arrow, "yes")
            .unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.contains("yes"));
    }

    #[test]
    fn test_ascii_style_uses_ascii_chars() {
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("A", "Start").unwrap();
        db.add_simple_node("B", "End").unwrap();
        db.add_simple_edge("A", "B").unwrap();

        let renderer = FlowchartRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();

        assert!(output.contains('+'));
        assert!(!output.contains('┌'));
        assert!(output.contains('>') || output.contains('-'));
    }

    #[test]
    fn test_split_junction_lr() {
        // A -> B, A -> C (split from A)
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("A", "C").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        // The three edges share a trunk with a junction
        assert!(
            output.contains('┼') || output.contains('┤') || output.contains('├'),
            "Expected a split junction in output:\n{}",
            output
        );
    }

    #[test]
    fn test_merge_junction_lr() {
        // B -> D, C -> D (merge into D)
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("D", "D").unwrap();
        db.add_simple_edge("B", "D").unwrap();
        db.add_simple_edge("C", "D").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Should have merge junction character ├
        assert!(
            output.contains('├'),
            "Expected merge junction ├ in output:\n{}",
            output
        );
    }

    #[test]
    fn test_diamond_pattern_lr() {
        // Diamond: A -> B, A -> C, B -> D, C -> D
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("D", "D").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("A", "C").unwrap();
        db.add_simple_edge("B", "D").unwrap();
        db.add_simple_edge("C", "D").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Each edge ends in an arrow; edges into D can share one.
        assert!(output.matches('▶').count() >= 3, "{output}");
        for node in ["A", "B", "C", "D"] {
            assert!(output.contains(node), "{output}");
        }
    }

    #[test]
    fn test_merge_junction_td() {
        // B -> D, C -> D (merge into D) in top-down direction
        let mut db = FlowchartDatabase::with_direction(Direction::TopDown);
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("D", "D").unwrap();
        db.add_simple_edge("B", "D").unwrap();
        db.add_simple_edge("C", "D").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Should have merge junction character ┬ (for TD)
        assert!(
            output.contains('┬'),
            "Expected merge junction ┬ in output:\n{}",
            output
        );
    }

    #[test]
    fn test_three_way_merge_lr() {
        // B -> E, C -> E, D -> E (three edges merging)
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("D", "D").unwrap();
        db.add_simple_node("E", "E").unwrap();
        db.add_simple_edge("B", "E").unwrap();
        db.add_simple_edge("C", "E").unwrap();
        db.add_simple_edge("D", "E").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Should have merge junction character ├
        assert!(
            output.contains('├'),
            "Expected merge junction ├ in output:\n{}",
            output
        );
        // All three sources should be present
        assert!(output.contains("B"));
        assert!(output.contains("C"));
        assert!(output.contains("D"));
        assert!(output.contains("E"));
    }

    #[test]
    fn test_three_way_split_lr() {
        // A -> B, A -> C, A -> D (three edges splitting)
        let mut db = FlowchartDatabase::with_direction(Direction::LeftRight);
        db.add_simple_node("A", "A").unwrap();
        db.add_simple_node("B", "B").unwrap();
        db.add_simple_node("C", "C").unwrap();
        db.add_simple_node("D", "D").unwrap();
        db.add_simple_edge("A", "B").unwrap();
        db.add_simple_edge("A", "C").unwrap();
        db.add_simple_edge("A", "D").unwrap();

        let renderer = FlowchartRenderer::new();
        let output = renderer.render(&db).unwrap();

        // The three edges share a trunk with a junction
        assert!(
            output.contains('┼') || output.contains('┤') || output.contains('├'),
            "Expected a split junction in output:\n{}",
            output
        );
        // All nodes should be present
        assert!(output.contains("A"));
        assert!(output.contains("B"));
        assert!(output.contains("C"));
        assert!(output.contains("D"));
    }
}
