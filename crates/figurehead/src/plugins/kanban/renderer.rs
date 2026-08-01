//! Kanban renderer: draws the board as side-by-side bordered columns
//!
//! ```text
//! ┌──────────────┐  ┌──────────────┐
//! │     Todo     │  │  In progress │
//! ├──────────────┤  ├──────────────┤
//! │ ╭──────────╮ │  │ ╭──────────╮ │
//! │ │ Task one │ │  │ │ Task two │ │
//! │ ├──────────┤ │  │ ╰──────────╯ │
//! │ │ MC-1 · a │ │  │              │
//! │ ╰──────────╯ │  │              │
//! └──────────────┘  └──────────────┘
//! ```
//!
//! Cards use rounded boxes with an optional metadata footer separated by a
//! rule. The character set (ascii vs unicode) comes from [`RenderConfig`].

use super::layout::{KanbanColumnLayout, KanbanLayout};
use crate::core::{AsciiCanvas, BoxChars, RenderConfig};
use tracing::{debug, span, trace, Level};
use unicode_width::UnicodeWidthStr;

/// Renderer for kanban boards
#[derive(Debug, Default)]
pub struct KanbanRenderer {
    config: RenderConfig,
}

impl KanbanRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_config(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the layout to a string
    pub fn render(&self, layout: &KanbanLayout) -> String {
        let render_span = span!(Level::INFO, "render_kanban", rows = layout.rows.len());
        let _enter = render_span.enter();

        if layout.rows.is_empty() {
            return String::new();
        }

        let mut canvas = AsciiCanvas::new(1, 1);
        let mut y = 0;
        for row in &layout.rows {
            for column in &row.columns {
                self.render_column(&mut canvas, column, y, row.height, layout.column_width);
            }
            y += row.height + 1;
        }

        debug!(
            width = canvas.width,
            height = canvas.height,
            "Kanban rendering completed"
        );
        canvas.to_string()
    }

    /// Draw one column (outer box, title header, cards) at `(column.x, y)`
    fn render_column(
        &self,
        canvas: &mut AsciiCanvas,
        column: &KanbanColumnLayout,
        y: usize,
        height: usize,
        width: usize,
    ) {
        let outer = BoxChars::rectangle(self.config.style);
        let card_chars = BoxChars::rounded(self.config.style);
        let x = column.x;
        trace!(x, "Rendering kanban column");

        // Outer frame
        canvas.set_char(x, y, outer.top_left);
        canvas.draw_horizontal_line(x + 1, y, width - 2, outer.horizontal);
        canvas.set_char(x + width - 1, y, outer.top_right);
        for row in y + 1..y + height - 1 {
            canvas.set_char(x, row, outer.vertical);
            canvas.set_char(x + width - 1, row, outer.vertical);
        }
        canvas.set_char(x, y + height - 1, outer.bottom_left);
        canvas.draw_horizontal_line(x + 1, y + height - 1, width - 2, outer.horizontal);
        canvas.set_char(x + width - 1, y + height - 1, outer.bottom_right);

        // Title (centered)
        let mut cy = y + 1;
        for line in &column.title_lines {
            let line_width = UnicodeWidthStr::width(line.as_str());
            let offset = 1 + (width - 2).saturating_sub(line_width) / 2;
            canvas.draw_text(x + offset, cy, line);
            cy += 1;
        }

        // Header separator
        canvas.set_char(x, cy, outer.t_right);
        canvas.draw_horizontal_line(x + 1, cy, width - 2, outer.horizontal);
        canvas.set_char(x + width - 1, cy, outer.t_left);
        cy += 1;

        // Cards
        let card_x = x + 2;
        let card_width = width - 4;
        for card in &column.cards {
            // Card top border
            canvas.set_char(card_x, cy, card_chars.top_left);
            canvas.draw_horizontal_line(card_x + 1, cy, card_width - 2, card_chars.horizontal);
            canvas.set_char(card_x + card_width - 1, cy, card_chars.top_right);
            cy += 1;
            // Body text
            for line in &card.text_lines {
                canvas.set_char(card_x, cy, card_chars.vertical);
                canvas.set_char(card_x + card_width - 1, cy, card_chars.vertical);
                canvas.draw_text(card_x + 2, cy, line);
                cy += 1;
            }
            // Metadata footer
            if !card.meta_lines.is_empty() {
                canvas.set_char(card_x, cy, card_chars.t_right);
                canvas.draw_horizontal_line(card_x + 1, cy, card_width - 2, card_chars.horizontal);
                canvas.set_char(card_x + card_width - 1, cy, card_chars.t_left);
                cy += 1;
                for line in &card.meta_lines {
                    canvas.set_char(card_x, cy, card_chars.vertical);
                    canvas.set_char(card_x + card_width - 1, cy, card_chars.vertical);
                    canvas.draw_text(card_x + 2, cy, line);
                    cy += 1;
                }
            }
            // Card bottom border
            canvas.set_char(card_x, cy, card_chars.bottom_left);
            canvas.draw_horizontal_line(card_x + 1, cy, card_width - 2, card_chars.horizontal);
            canvas.set_char(card_x + card_width - 1, cy, card_chars.bottom_right);
            cy += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::KanbanLayoutAlgorithm;
    use super::super::parser::KanbanParser;
    use super::*;
    use crate::core::CharacterSet;

    fn render_with(input: &str, style: CharacterSet) -> String {
        let board = KanbanParser::new().parse(input).unwrap();
        let layout = KanbanLayoutAlgorithm::new(style.is_ascii()).layout(&board);
        KanbanRenderer::with_config(RenderConfig {
            style,
            ..RenderConfig::default()
        })
        .render(&layout)
    }

    #[test]
    fn test_render_unicode() {
        let out = render_with(
            "kanban\n  a[Todo]\n    t[Task one]\n",
            CharacterSet::Unicode,
        );
        assert!(out.contains("Todo"), "{out}");
        assert!(out.contains("Task one"), "{out}");
        assert!(out.contains('┌'), "{out}");
        assert!(out.contains('╭'), "{out}");
    }

    #[test]
    fn test_render_ascii() {
        let out = render_with("kanban\n  a[Todo]\n    t[Task one]\n", CharacterSet::Ascii);
        assert!(out.is_ascii(), "{out}");
        assert!(out.contains("Todo"), "{out}");
    }

    #[test]
    fn test_render_metadata_footer() {
        let out = render_with(
            "kanban\n  a[Todo]\n    t[Task]@{ ticket: MC-1, priority: High }\n",
            CharacterSet::Unicode,
        );
        assert!(out.contains("MC-1"), "{out}");
        assert!(out.contains("High"), "{out}");
        // Footer separated from body by a junction rule
        assert!(out.contains('├'), "{out}");
    }

    #[test]
    fn test_render_empty_board() {
        let out = render_with("kanban\n", CharacterSet::Unicode);
        assert!(out.is_empty(), "{out}");
    }
}
