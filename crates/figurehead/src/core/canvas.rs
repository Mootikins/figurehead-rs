//! Shared ASCII canvas for all diagram renderers
//!
//! Provides a common grid-based canvas that can be used by any plugin renderer.
//!
//! The canvas is display-column addressed: a double-width character (CJK,
//! emoji) occupies two cells. The head cell holds the character and the
//! following cell holds [`AsciiCanvas::WIDE_CONTINUATION`], which is skipped
//! when the canvas is converted to a string. This keeps cell coordinates in
//! sync with terminal columns, so layouts that size boxes by unicode display
//! width render aligned borders.

use unicode_width::UnicodeWidthChar;
use unicode_width::UnicodeWidthStr;

/// ASCII canvas representing a character grid for diagram rendering
#[derive(Debug, Clone)]
pub struct AsciiCanvas {
    pub width: usize,
    pub height: usize,
    pub grid: Vec<Vec<char>>,
}

impl AsciiCanvas {
    /// Sentinel stored in the cell after a double-width character.
    /// Never emitted by `to_string`; never equal to ' ' so occupancy
    /// checks (`get_char(..) == ' '`) treat the cell as taken.
    pub const WIDE_CONTINUATION: char = '\0';

    /// Display width of a char in canvas cells (1 or 2). Zero-width and
    /// control characters are reported as 0 and cannot occupy a cell.
    fn char_cells(c: char) -> usize {
        UnicodeWidthChar::width(c).unwrap_or(0)
    }

    /// The number of cells that [`Self::draw_text`] uses for `text`. It can be
    /// more than `str::width`, for example for joined emoji and Arabic text.
    pub(crate) fn text_cells(text: &str) -> usize {
        text.chars().map(Self::char_cells).sum()
    }

    /// Prepare cell (x, y) for overwriting: if it is half of a
    /// double-width character, blank the other half so no orphaned
    /// head or continuation remains. Assumes x < width and y < height.
    fn release_cell(&mut self, x: usize, y: usize) {
        if self.grid[y][x] == Self::WIDE_CONTINUATION {
            if x > 0 {
                self.grid[y][x - 1] = ' ';
            }
        } else if x + 1 < self.width && self.grid[y][x + 1] == Self::WIDE_CONTINUATION {
            self.grid[y][x + 1] = ' ';
        }
    }
    /// Create a new canvas with the specified dimensions
    pub fn new(width: usize, height: usize) -> Self {
        let grid = vec![vec![' '; width.max(1)]; height.max(1)];
        Self {
            width,
            height,
            grid,
        }
    }

    /// Ensure the canvas is at least the specified size, expanding if needed
    pub fn ensure_size(&mut self, min_width: usize, min_height: usize) {
        if min_width > self.width {
            for row in &mut self.grid {
                row.resize(min_width, ' ');
            }
            self.width = min_width;
        }
        if min_height > self.height {
            let extra_rows = min_height - self.height;
            self.grid
                .extend((0..extra_rows).map(|_| vec![' '; self.width]));
            self.height = min_height;
        }
    }

    /// Set a character at the specified position. A double-width character
    /// occupies cells x and x+1; any wide character it partially overwrites
    /// is blanked to keep the grid consistent.
    pub fn set_char(&mut self, x: usize, y: usize, c: char) {
        if Self::char_cells(c) == 2 {
            self.ensure_size(x + 2, y + 1);
            self.release_cell(x, y);
            self.release_cell(x + 1, y);
            self.grid[y][x] = c;
            self.grid[y][x + 1] = Self::WIDE_CONTINUATION;
        } else {
            self.ensure_size(x + 1, y + 1);
            self.release_cell(x, y);
            self.grid[y][x] = c;
        }
    }

    /// Get the character at the specified position
    pub fn get_char(&self, x: usize, y: usize) -> char {
        if y < self.height && x < self.width {
            self.grid[y][x]
        } else {
            ' '
        }
    }

    /// Draw text at the specified position (left-aligned). Each character
    /// advances the cursor by its display width, so double-width characters
    /// occupy two cells; zero-width characters are skipped.
    pub fn draw_text(&mut self, x: usize, y: usize, text: &str) {
        let mut cursor = x;
        for c in text.chars() {
            let cells = Self::char_cells(c);
            if cells == 0 {
                continue;
            }
            self.set_char(cursor, y, c);
            cursor += cells;
        }
    }

    /// Draw text centered at the specified x position (by display width)
    pub fn draw_text_centered(&mut self, center_x: usize, y: usize, text: &str) {
        let width = UnicodeWidthStr::width(text);
        let start_x = center_x.saturating_sub(width / 2);
        self.draw_text(start_x, y, text);
    }

    /// Draw a horizontal line
    pub fn draw_horizontal_line(&mut self, x: usize, y: usize, length: usize, c: char) {
        for i in 0..length {
            self.set_char(x + i, y, c);
        }
    }

    /// Draw a vertical line
    pub fn draw_vertical_line(&mut self, x: usize, y: usize, length: usize, c: char) {
        for i in 0..length {
            self.set_char(x, y + i, c);
        }
    }
}

impl std::fmt::Display for AsciiCanvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut rows: Vec<String> = self
            .grid
            .iter()
            .map(|row| {
                // Continuation cells are placeholders for the second column
                // of a double-width character: emit the character once.
                let s: String = row
                    .iter()
                    .filter(|&&c| c != AsciiCanvas::WIDE_CONTINUATION)
                    .collect();
                s.trim_end().to_string()
            })
            .collect();

        // Trim empty rows from top and bottom
        while rows.first().is_some_and(|row| row.is_empty()) {
            rows.remove(0);
        }
        while rows.last().is_some_and(|row| row.is_empty()) {
            rows.pop();
        }

        if rows.is_empty() {
            return Ok(());
        }

        // Remove common leading whitespace
        let min_indent = rows
            .iter()
            .filter(|row| !row.is_empty())
            .map(|row| row.chars().take_while(|c| *c == ' ').count())
            .min()
            .unwrap_or(0);

        if min_indent > 0 {
            for row in &mut rows {
                *row = row.chars().skip(min_indent).collect();
            }
        }

        write!(f, "{}", rows.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_canvas() {
        let canvas = AsciiCanvas::new(10, 5);
        assert_eq!(canvas.width, 10);
        assert_eq!(canvas.height, 5);
    }

    #[test]
    fn test_set_and_get_char() {
        let mut canvas = AsciiCanvas::new(10, 10);
        canvas.set_char(5, 3, 'X');
        assert_eq!(canvas.get_char(5, 3), 'X');
        assert_eq!(canvas.get_char(0, 0), ' ');
    }

    #[test]
    fn test_auto_expand() {
        let mut canvas = AsciiCanvas::new(5, 5);
        canvas.set_char(10, 10, 'X');
        assert!(canvas.width >= 11);
        assert!(canvas.height >= 11);
        assert_eq!(canvas.get_char(10, 10), 'X');
    }

    #[test]
    fn test_draw_text() {
        let mut canvas = AsciiCanvas::new(20, 5);
        canvas.draw_text(2, 1, "Hello");
        assert_eq!(canvas.get_char(2, 1), 'H');
        assert_eq!(canvas.get_char(6, 1), 'o');
    }

    #[test]
    fn test_draw_text_centered() {
        let mut canvas = AsciiCanvas::new(20, 5);
        canvas.draw_text_centered(10, 1, "Hi");
        // "Hi" has 2 chars, center at 10 means starts at 9
        assert_eq!(canvas.get_char(9, 1), 'H');
        assert_eq!(canvas.get_char(10, 1), 'i');
    }

    #[test]
    fn test_draw_lines() {
        let mut canvas = AsciiCanvas::new(10, 10);
        canvas.draw_horizontal_line(2, 3, 5, '-');
        canvas.draw_vertical_line(4, 1, 4, '|');

        assert_eq!(canvas.get_char(2, 3), '-');
        assert_eq!(canvas.get_char(6, 3), '-');
        assert_eq!(canvas.get_char(4, 1), '|');
        assert_eq!(canvas.get_char(4, 4), '|');
    }

    #[test]
    fn test_wide_chars_occupy_two_cells() {
        // A box sized by display width must line up: "数据库" is 6 columns,
        // so side borders drawn at columns 0 and 7 enclose it exactly.
        let mut canvas = AsciiCanvas::new(10, 1);
        canvas.set_char(0, 0, '│');
        canvas.draw_text(1, 0, "数据库");
        canvas.set_char(7, 0, '│');
        assert_eq!(canvas.to_string(), "│数据库│");
    }

    #[test]
    fn test_wide_char_emitted_once() {
        let mut canvas = AsciiCanvas::new(10, 1);
        canvas.draw_text(0, 0, "日本");
        assert_eq!(canvas.to_string(), "日本");
    }

    #[test]
    fn test_mixed_width_text_layout() {
        let mut canvas = AsciiCanvas::new(20, 1);
        canvas.draw_text(0, 0, "a数b");
        // 'a' at 0, '数' spans 1-2, 'b' at 3
        assert_eq!(canvas.get_char(0, 0), 'a');
        assert_eq!(canvas.get_char(1, 0), '数');
        assert_eq!(canvas.get_char(3, 0), 'b');
        assert_eq!(canvas.to_string(), "a数b");
    }

    #[test]
    fn test_overwrite_wide_char_head_clears_continuation() {
        let mut canvas = AsciiCanvas::new(10, 1);
        canvas.draw_text(0, 0, "数");
        canvas.set_char(0, 0, 'X');
        assert_eq!(canvas.get_char(1, 0), ' ');
        assert_eq!(canvas.to_string(), "X");
    }

    #[test]
    fn test_overwrite_wide_char_continuation_clears_head() {
        let mut canvas = AsciiCanvas::new(10, 1);
        canvas.draw_text(0, 0, "数");
        canvas.set_char(1, 0, 'Y');
        assert_eq!(canvas.get_char(0, 0), ' ');
        assert_eq!(canvas.get_char(1, 0), 'Y');
    }

    #[test]
    fn test_draw_wide_over_wide_neighbor_repairs_cells() {
        let mut canvas = AsciiCanvas::new(10, 1);
        canvas.draw_text(0, 0, "日本");
        // Overwrite starting at the second cell: stomps both wide chars
        canvas.set_char(1, 0, '中');
        assert_eq!(canvas.get_char(0, 0), ' ');
        assert_eq!(canvas.get_char(1, 0), '中');
        assert_eq!(canvas.get_char(3, 0), ' ');
    }

    #[test]
    fn test_draw_text_centered_uses_display_width() {
        let mut canvas = AsciiCanvas::new(20, 1);
        // "日本" is 4 columns wide: centered on 10 -> starts at cell 8
        canvas.draw_text_centered(10, 0, "日本");
        assert_eq!(canvas.get_char(8, 0), '日');
        assert_eq!(canvas.get_char(10, 0), '本');
    }

    #[test]
    fn test_zero_width_chars_skipped() {
        let mut canvas = AsciiCanvas::new(10, 1);
        // U+0301 combining acute: display width 0, cannot occupy a cell
        canvas.draw_text(0, 0, "e\u{301}x");
        assert_eq!(canvas.get_char(0, 0), 'e');
        assert_eq!(canvas.get_char(1, 0), 'x');
    }

    #[test]
    fn test_display_trims_whitespace() {
        let mut canvas = AsciiCanvas::new(20, 10);
        canvas.draw_text(5, 3, "Test");
        let output = canvas.to_string();
        assert_eq!(output, "Test");
    }
}
