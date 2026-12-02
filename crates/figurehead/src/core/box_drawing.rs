//! Shared box drawing characters for diagram rendering
//!
//! This module provides consistent box drawing characters across all renderers,
//! supporting both ASCII and Unicode modes.

use super::CharacterSet;

/// Box drawing characters for rendering rectangular shapes
#[derive(Debug, Clone, Copy)]
pub struct BoxChars {
    pub top_left: char,
    pub top_right: char,
    pub bottom_left: char,
    pub bottom_right: char,
    pub horizontal: char,
    pub vertical: char,
    /// T-junction pointing right (for left edge separators)
    pub t_right: char,
    /// T-junction pointing left (for right edge separators)
    pub t_left: char,
}

impl BoxChars {
    /// Standard rectangle box characters
    pub fn rectangle(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::ascii(),
            _ => Self::unicode(),
        }
    }

    /// Rounded rectangle box characters
    pub fn rounded(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::ascii(),
            _ => Self {
                top_left: '╭',
                top_right: '╮',
                bottom_left: '╰',
                bottom_right: '╯',
                horizontal: '─',
                vertical: '│',
                t_right: '├',
                t_left: '┤',
            },
        }
    }

    /// Double-line box for subgraphs/containers (visually distinct from nodes)
    pub fn double(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self {
                top_left: '#',
                top_right: '#',
                bottom_left: '#',
                bottom_right: '#',
                horizontal: '=',
                vertical: '#',
                t_right: '#',
                t_left: '#',
            },
            _ => Self {
                top_left: '╔',
                top_right: '╗',
                bottom_left: '╚',
                bottom_right: '╝',
                horizontal: '═',
                vertical: '║',
                t_right: '╠',
                t_left: '╣',
            },
        }
    }

    /// ASCII-only box characters
    pub fn ascii() -> Self {
        Self {
            top_left: '+',
            top_right: '+',
            bottom_left: '+',
            bottom_right: '+',
            horizontal: '-',
            vertical: '|',
            t_right: '+',
            t_left: '+',
        }
    }

    /// Unicode box-drawing characters
    pub fn unicode() -> Self {
        Self {
            top_left: '┌',
            top_right: '┐',
            bottom_left: '└',
            bottom_right: '┘',
            horizontal: '─',
            vertical: '│',
            t_right: '├',
            t_left: '┤',
        }
    }
}

impl Default for BoxChars {
    fn default() -> Self {
        Self::unicode()
    }
}

/// The direction bits of a line cell: the neighbours that the line joins
pub(crate) const LINE_UP: u8 = 1;
pub(crate) const LINE_RIGHT: u8 = 2;
pub(crate) const LINE_DOWN: u8 = 4;
pub(crate) const LINE_LEFT: u8 = 8;

/// The weight of a line
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineWeight {
    Light,
    Heavy,
    Double,
    Dotted,
}

/// The straight lines and the joins `[┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼]` of each weight
fn line_set(style: CharacterSet, weight: LineWeight) -> (char, char, [char; 9]) {
    let ascii = matches!(style, CharacterSet::Ascii | CharacterSet::Compact);
    let light = ['┌', '┐', '└', '┘', '├', '┤', '┬', '┴', '┼'];
    match (ascii, weight) {
        (true, LineWeight::Light) => ('-', '|', ['+'; 9]),
        (true, LineWeight::Heavy) => ('=', '|', ['+'; 9]),
        (true, LineWeight::Double) => ('=', '#', ['#'; 9]),
        (true, LineWeight::Dotted) => ('.', ':', ['+'; 9]),
        (false, LineWeight::Light) => ('─', '│', light),
        (false, LineWeight::Heavy) => ('━', '┃', ['┏', '┓', '┗', '┛', '┣', '┫', '┳', '┻', '╋']),
        (false, LineWeight::Double) => ('═', '║', ['╔', '╗', '╚', '╝', '╠', '╣', '╦', '╩', '╬']),
        (false, LineWeight::Dotted) => ('┄', '┆', light),
    }
}

/// The glyph of a line cell that joins the neighbours of `bits`
/// (`LINE_UP | LINE_RIGHT | LINE_DOWN | LINE_LEFT`).
///
/// A cell with one direction gets the straight line of its axis. A cell
/// with no direction gets a space.
pub(crate) fn line_glyph(style: CharacterSet, weight: LineWeight, bits: u8) -> char {
    let (across, down, [ul, ur, ll, lr, tr, tl, td, tu, cross]) = line_set(style, weight);
    let (u, r, d, l) = (LINE_UP, LINE_RIGHT, LINE_DOWN, LINE_LEFT);
    match bits & 15 {
        0 => ' ',
        b if b == u || b == d || b == u | d => down,
        b if b == r || b == l || b == r | l => across,
        b if b == r | d => ul,
        b if b == d | l => ur,
        b if b == u | r => ll,
        b if b == u | l => lr,
        b if b == u | r | d => tr,
        b if b == u | d | l => tl,
        b if b == r | d | l => td,
        b if b == u | r | l => tu,
        _ => cross,
    }
}

/// The direction bits and the weight of a line glyph, such as a box
/// border: the reverse of `line_glyph`. `None` for a glyph that is not a
/// line, and for the ASCII joins (`+`, `#`), which do not tell their
/// directions.
pub(crate) fn line_bits(c: char) -> Option<(u8, LineWeight)> {
    let weights = [
        LineWeight::Light,
        LineWeight::Heavy,
        LineWeight::Double,
        LineWeight::Dotted,
    ];
    for style in [CharacterSet::Unicode, CharacterSet::Ascii] {
        for weight in weights {
            for bits in 1..16u8 {
                let g = line_glyph(style, weight, bits);
                if g == c && !matches!(g, '+' | '#') {
                    // The first match is the full set of directions of the
                    // straight line (both neighbours).
                    let full = match bits {
                        b if b == LINE_UP || b == LINE_DOWN => LINE_UP | LINE_DOWN,
                        b if b == LINE_RIGHT || b == LINE_LEFT => LINE_RIGHT | LINE_LEFT,
                        b => b,
                    };
                    return Some((full, weight));
                }
            }
        }
    }
    None
}

/// Line drawing characters for edges and connections
#[derive(Debug, Clone, Copy)]
pub struct LineChars {
    pub horizontal: char,
    pub vertical: char,
    pub arrow_up: char,
    pub arrow_down: char,
    pub arrow_left: char,
    pub arrow_right: char,
}

impl LineChars {
    /// Get line characters for the given style
    pub fn new(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::ascii(),
            _ => Self::unicode(),
        }
    }

    /// ASCII line characters
    pub fn ascii() -> Self {
        Self {
            horizontal: '-',
            vertical: '|',
            arrow_up: '^',
            arrow_down: 'v',
            arrow_left: '<',
            arrow_right: '>',
        }
    }

    /// Unicode line characters
    pub fn unicode() -> Self {
        Self {
            horizontal: '─',
            vertical: '│',
            arrow_up: '▲',
            arrow_down: '▼',
            arrow_left: '◀',
            arrow_right: '▶',
        }
    }
}

impl Default for LineChars {
    fn default() -> Self {
        Self::unicode()
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;

    #[test]
    fn line_bits_reverse_line_glyph() {
        assert_eq!(
            line_bits('┬'),
            Some((LINE_RIGHT | LINE_DOWN | LINE_LEFT, LineWeight::Light))
        );
        assert_eq!(
            line_bits('║'),
            Some((LINE_UP | LINE_DOWN, LineWeight::Double))
        );
        assert_eq!(
            line_bits('-'),
            Some((LINE_RIGHT | LINE_LEFT, LineWeight::Light))
        );
        assert_eq!(
            line_bits('┃'),
            Some((LINE_UP | LINE_DOWN, LineWeight::Heavy))
        );
        assert_eq!(line_bits('+'), None);
        assert_eq!(line_bits('A'), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_box_chars_ascii() {
        let chars = BoxChars::rectangle(CharacterSet::Ascii);
        assert_eq!(chars.top_left, '+');
        assert_eq!(chars.horizontal, '-');
    }

    #[test]
    fn test_box_chars_unicode() {
        let chars = BoxChars::rectangle(CharacterSet::Unicode);
        assert_eq!(chars.top_left, '┌');
        assert_eq!(chars.horizontal, '─');
    }

    #[test]
    fn test_box_chars_rounded() {
        let chars = BoxChars::rounded(CharacterSet::Unicode);
        assert_eq!(chars.top_left, '╭');
        assert_eq!(chars.bottom_right, '╯');
    }

    #[test]
    fn test_box_chars_double() {
        let chars = BoxChars::double(CharacterSet::Unicode);
        assert_eq!(chars.top_left, '╔');
        assert_eq!(chars.horizontal, '═');
    }

    #[test]
    fn test_line_chars_ascii() {
        let chars = LineChars::new(CharacterSet::Ascii);
        assert_eq!(chars.horizontal, '-');
        assert_eq!(chars.arrow_right, '>');
    }

    #[test]
    fn test_line_chars_unicode() {
        let chars = LineChars::new(CharacterSet::Unicode);
        assert_eq!(chars.horizontal, '─');
        assert_eq!(chars.arrow_right, '▶');
    }
}
