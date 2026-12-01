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

use super::BoxChars;
use unicode_width::UnicodeWidthChar;
use unicode_width::UnicodeWidthStr;

/// A rectangle of canvas cells
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    /// The first column after the right border
    pub fn right(&self) -> usize {
        self.x + self.w
    }

    /// The first row after the bottom border
    pub fn bottom(&self) -> usize {
        self.y + self.h
    }

    /// The center column
    pub fn cx(&self) -> usize {
        self.x + self.w / 2
    }

    /// The center row
    pub fn cy(&self) -> usize {
        self.y + self.h / 2
    }

    /// True if all of `other` is inside this rectangle
    pub fn contains(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    pub fn contains_point(&self, x: usize, y: usize) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
}

/// ASCII canvas representing a character grid for diagram rendering
#[derive(Debug, Clone)]
pub struct AsciiCanvas {
    width: usize,
    height: usize,
    /// The cells of each row, plus spare cells. The spare cells let the width
    /// grow many times before a copy is necessary.
    stride: usize,
    /// `height` rows of `stride` cells. A spare cell always holds a space.
    cells: Vec<char>,
}

impl AsciiCanvas {
    /// Sentinel stored in the cell after a double-width character.
    /// Never emitted by `to_string`; never equal to ' ' so occupancy
    /// checks (`get_char(..) == ' '`) treat the cell as taken.
    pub const WIDE_CONTINUATION: char = '\0';

    /// Display width of a char in canvas cells (1 or 2). Zero-width and
    /// control characters are reported as 0 and cannot occupy a cell.
    #[inline]
    fn char_cells(c: char) -> usize {
        // Most characters are ASCII or box characters, so do not use the table.
        if matches!(c, ' '..='~' | '─'..='◼') {
            return 1;
        }
        UnicodeWidthChar::width(c).unwrap_or(0)
    }

    /// The number of cells that [`Self::draw_text`] uses for `text`. It can be
    /// more than `str::width`, for example for joined emoji and Arabic text.
    pub(crate) fn text_cells(text: &str) -> usize {
        text.chars().map(Self::char_cells).sum()
    }

    /// Round a row length up to an odd number of 64-byte cache lines. With
    /// other lengths, many rows can use the same cache set. Then a vertical
    /// line on a large canvas takes 2 to 4 times as long.
    fn stride_for(width: usize) -> usize {
        (width.div_ceil(16) | 1).saturating_mul(16)
    }

    /// Create a new canvas with the specified dimensions
    pub fn new(width: usize, height: usize) -> Self {
        let stride = Self::stride_for(width);
        Self {
            width,
            height,
            stride,
            // A size that is too large causes an allocation error, not a wrong index.
            cells: vec![' '; stride.saturating_mul(height)],
        }
    }

    /// The number of columns
    pub fn width(&self) -> usize {
        self.width
    }

    /// The number of rows
    pub fn height(&self) -> usize {
        self.height
    }

    /// Ensure the canvas is at least the specified size, expanding if needed
    pub fn ensure_size(&mut self, min_width: usize, min_height: usize) {
        if min_width > self.stride {
            let stride = Self::stride_for(min_width.max(self.stride.saturating_mul(2)));
            let mut cells = vec![' '; stride.saturating_mul(self.height)];
            for y in 0..self.height {
                cells[y * stride..][..self.width].copy_from_slice(self.row(y));
            }
            self.stride = stride;
            self.cells = cells;
        }
        self.width = self.width.max(min_width);
        if min_height > self.height {
            self.cells
                .resize(self.stride.saturating_mul(min_height), ' ');
            self.height = min_height;
        }
    }

    fn row(&self, y: usize) -> &[char] {
        &self.cells[y * self.stride..][..self.width]
    }

    /// Put `c` in cell (x, y) and continuations in the `count - 1` cells after
    /// it. If this replaces part of other text, put spaces in the rest of that
    /// text, so that no head or continuation stays alone.
    fn set_cells(&mut self, x: usize, y: usize, c: char, count: usize) {
        let end = x + count;
        self.ensure_size(end, y + 1);
        let row = &mut self.cells[y * self.stride..][..self.width];
        if row[x] == Self::WIDE_CONTINUATION {
            let head = row[..x]
                .iter()
                .rposition(|&c| c != Self::WIDE_CONTINUATION)
                .unwrap_or(0);
            row[head..x].fill(' ');
        }
        for cell in &mut row[end..] {
            if *cell != Self::WIDE_CONTINUATION {
                break;
            }
            *cell = ' ';
        }
        row[x] = c;
        row[x + 1..end].fill(Self::WIDE_CONTINUATION);
    }

    /// Set a character at the specified position. A double-width character
    /// occupies cells x and x+1; any wide character it partially overwrites
    /// is blanked to keep the grid consistent.
    pub fn set_char(&mut self, x: usize, y: usize, c: char) {
        let count = if Self::char_cells(c) == 2 { 2 } else { 1 };
        self.set_cells(x, y, c, count);
    }

    /// Get the character at the specified position
    pub fn get_char(&self, x: usize, y: usize) -> char {
        if y < self.height && x < self.width {
            self.cells[y * self.stride + x]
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

    /// Draw only the border of `r`. If the width or the height is less than 2,
    /// draw nothing.
    pub(crate) fn draw_frame(&mut self, r: Rect, chars: &BoxChars) {
        if r.w < 2 || r.h < 2 {
            return;
        }
        let (right, bottom) = (r.right() - 1, r.bottom() - 1);
        self.draw_horizontal_line(r.x + 1, r.y, r.w - 2, chars.horizontal);
        self.draw_horizontal_line(r.x + 1, bottom, r.w - 2, chars.horizontal);
        self.draw_vertical_line(r.x, r.y + 1, r.h - 2, chars.vertical);
        self.draw_vertical_line(right, r.y + 1, r.h - 2, chars.vertical);
        self.set_char(r.x, r.y, chars.top_left);
        self.set_char(right, r.y, chars.top_right);
        self.set_char(r.x, bottom, chars.bottom_left);
        self.set_char(right, bottom, chars.bottom_right);
    }

    /// Draw a line that joins the left and right borders of `r` at row `y` of
    /// the canvas. If the width is less than 2, draw nothing.
    pub(crate) fn draw_divider(&mut self, r: Rect, y: usize, chars: &BoxChars) {
        if r.w < 2 {
            return;
        }
        self.set_char(r.x, y, chars.t_right);
        self.draw_horizontal_line(r.x + 1, y, r.w - 2, chars.horizontal);
        self.set_char(r.right() - 1, y, chars.t_left);
    }

    /// Put a space in each cell of `r` that is not on the border.
    pub(crate) fn clear_inside(&mut self, r: Rect) {
        for y in r.y + 1..r.bottom().saturating_sub(1) {
            self.draw_horizontal_line(r.x + 1, y, r.w.saturating_sub(2), ' ');
        }
    }
}

impl std::fmt::Display for AsciiCanvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The cells of each row, without the spaces at the end
        let rows: Vec<&[char]> = (0..self.height)
            .map(|y| {
                let row = self.row(y);
                let end = row
                    .iter()
                    .rposition(|&c| c != AsciiCanvas::WIDE_CONTINUATION && !c.is_whitespace());
                &row[..end.map_or(0, |end| end + 1)]
            })
            .collect();

        // Do not write the empty rows at the top and the bottom
        let Some(first) = rows.iter().position(|row| !row.is_empty()) else {
            return Ok(());
        };
        let last = rows
            .iter()
            .rposition(|row| !row.is_empty())
            .unwrap_or(first);
        let rows = &rows[first..=last];

        // Do not write the spaces that all the rows have at the start
        let indent = rows
            .iter()
            .filter_map(|row| row.iter().position(|&c| c != ' '))
            .min()
            .unwrap_or(0);

        let mut out = String::with_capacity(
            rows.iter()
                .map(|row| row.iter().map(|c| c.len_utf8()).sum::<usize>() + 1)
                .sum(),
        );
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            // Write a wide character one time, without its continuation.
            let row = row.get(indent..).unwrap_or_default();
            out.extend(row.iter().filter(|&&c| c != AsciiCanvas::WIDE_CONTINUATION));
        }
        f.write_str(&out)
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
    fn growth_keeps_the_cells_and_makes_few_copies() {
        let mut canvas = AsciiCanvas::new(0, 0);
        let mut copies = 0;
        for i in 0..1000 {
            let stride = canvas.stride;
            canvas.set_char(i, i % 7, if i % 2 == 0 { 'x' } else { 'y' });
            copies += usize::from(canvas.stride != stride);
            assert_eq!((canvas.width(), canvas.height()), (i + 1, (i + 1).min(7)));
            assert_eq!(canvas.cells.len(), canvas.stride * canvas.height);
        }
        assert!(copies <= 11, "{copies} copies");
        for x in 0..1000 {
            for y in 0..7 {
                let expected = match (x % 7 == y, x % 2) {
                    (false, _) => ' ',
                    (true, 0) => 'x',
                    (true, _) => 'y',
                };
                assert_eq!(canvas.get_char(x, y), expected);
            }
        }
        // A row does not show the spare cells or the next row.
        assert_eq!(canvas.get_char(1000, 0), ' ');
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

    /// Show each cell, because `to_string` removes empty rows and columns.
    fn cells(canvas: &AsciiCanvas) -> Vec<String> {
        (0..canvas.height)
            .map(|y| canvas.row(y).iter().collect())
            .collect()
    }

    #[test]
    fn frame_functions_accept_small_sizes() {
        let chars = BoxChars::ascii();
        for w in 0..=3 {
            for h in 0..=3 {
                // The canvas starts with dots, so that each changed cell shows.
                let mut dots = AsciiCanvas::new(5, 5);
                dots.cells.fill('.');
                let r = Rect::new(1, 1, w, h);

                let mut canvas = dots.clone();
                canvas.draw_frame(r, &chars);
                let frame: &[&str] = match (w, h) {
                    (0 | 1, _) | (_, 0 | 1) => &[],
                    (2, 2) => &["++", "++"],
                    (2, _) => &["++", "||", "++"],
                    (_, 2) => &["+-+", "+-+"],
                    _ => &["+-+", "|.|", "+-+"],
                };
                let mut expected = dots.clone();
                for (i, row) in frame.iter().enumerate() {
                    expected.draw_text(1, 1 + i, row);
                }
                assert_eq!(cells(&canvas), cells(&expected), "frame {w}x{h}");

                let mut canvas = dots.clone();
                canvas.draw_divider(r, 2, &chars);
                let divider = ["", "", "++", "+-+"][w];
                let mut expected = dots.clone();
                expected.draw_text(1, 2, divider);
                assert_eq!(cells(&canvas), cells(&expected), "divider {w}x{h}");

                let mut canvas = dots.clone();
                canvas.clear_inside(r);
                let mut expected = dots.clone();
                if (w, h) == (3, 3) {
                    expected.set_char(2, 2, ' ');
                }
                assert_eq!(cells(&canvas), cells(&expected), "clear {w}x{h}");

                // At the origin, the end of an empty rectangle is 0.
                canvas.draw_frame(Rect::new(0, 0, w, h), &chars);
                canvas.draw_divider(Rect::new(0, 0, w, h), 0, &chars);
                canvas.clear_inside(Rect::new(0, 0, w, h));
            }
        }
    }

    #[test]
    fn frame_replaces_both_cells_of_a_wide_character() {
        let mut canvas = AsciiCanvas::new(6, 3);
        canvas.draw_text(0, 1, "日日日");
        canvas.draw_frame(Rect::new(1, 0, 4, 3), &BoxChars::ascii());
        assert_eq!(cells(&canvas), [" +--+ ", " |日\0| ", " +--+ "]);
    }

    #[test]
    fn rect_contains_only_its_cells() {
        let r = Rect::new(2, 3, 10, 4);
        assert_eq!((r.right(), r.bottom()), (12, 7));
        assert_eq!((r.cx(), r.cy()), (7, 5));
        let inner = Rect::new(3, 4, 2, 2);
        assert!(r.contains(&inner) && !inner.contains(&r));
        assert!(r.contains_point(2, 3) && r.contains_point(11, 6));
        assert!(!r.contains_point(1, 3) && !r.contains_point(12, 6));
        assert!(!r.contains_point(2, 2) && !r.contains_point(11, 7));
        assert!(!Rect::new(2, 3, 0, 4).contains_point(2, 3));
    }
}
