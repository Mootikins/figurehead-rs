//! The drawing of routes on a canvas: lines, corners, junctions where
//! routes share cells, and the marks at the ends.
//!
//! The plugin draws its boxes first, then calls [`draw_routes`]. Each
//! route cell gets one glyph: the stage collects the directions of all
//! routes in a cell (up, right, down, left), so a shared trunk, a fork and
//! a crossing get the right junction. A mark wins over a line. An end
//! without a mark puts a junction on the border of its box, if the border
//! there is a straight line.

use std::collections::BTreeMap;

use super::{Route, Side};
use crate::core::{AsciiCanvas, CharacterSet};

/// The direction bits of a cell: the neighbours that a line joins
const UP: u8 = 1;
const RIGHT: u8 = 2;
const DOWN: u8 = 4;
const LEFT: u8 = 8;

fn bit(side: Side) -> u8 {
    match side {
        Side::Top => UP,
        Side::Right => RIGHT,
        Side::Bottom => DOWN,
        Side::Left => LEFT,
    }
}

/// The side of `a` where its neighbour `b` is
fn side_to(a: (usize, usize), b: (usize, usize)) -> Side {
    if b.1 < a.1 {
        Side::Top
    } else if b.0 > a.0 {
        Side::Right
    } else if b.1 > a.1 {
        Side::Bottom
    } else {
        Side::Left
    }
}

/// The line glyphs of one style: one glyph for each set of directions
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lines {
    /// Indexed by the direction bits (`UP | RIGHT | DOWN | LEFT`)
    glyphs: [char; 16],
}

impl Lines {
    /// The glyphs from the straight lines and the light corners and
    /// junctions `[┌ ┐ └ ┘ ├ ┤ ┬ ┴ ┼]`
    fn of(across: char, down: char, joins: [char; 9]) -> Self {
        let [ul, ur, ll, lr, tr, tl, td, tu, cross] = joins;
        let mut glyphs = [' '; 16];
        for (mask, glyph) in glyphs.iter_mut().enumerate().skip(1) {
            *glyph = match mask as u8 {
                UP | DOWN | 5 => down,
                RIGHT | LEFT | 10 => across,
                6 => ul,  // right + down
                12 => ur, // down + left
                3 => ll,  // up + right
                9 => lr,  // up + left
                7 => tr,  // up + right + down
                13 => tl, // up + down + left
                14 => td, // right + down + left
                11 => tu, // up + right + left
                _ => cross,
            };
        }
        Self { glyphs }
    }

    fn ascii(across: char, down: char) -> Self {
        Self::of(across, down, ['+'; 9])
    }

    fn light(across: char, down: char) -> Self {
        Self::of(across, down, ['┌', '┐', '└', '┘', '├', '┤', '┬', '┴', '┼'])
    }

    /// A solid line
    pub fn solid(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::ascii('-', '|'),
            _ => Self::light('─', '│'),
        }
    }

    /// A dotted line, with light corners
    pub fn dotted(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::ascii('.', ':'),
            _ => Self::light('┄', '┆'),
        }
    }

    /// A thick line
    pub fn thick(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::ascii('=', '|'),
            _ => Self::of('━', '┃', ['┏', '┓', '┗', '┛', '┣', '┫', '┳', '┻', '╋']),
        }
    }

    fn glyph(&self, mask: u8) -> char {
        self.glyphs[usize::from(mask & 15)]
    }
}

/// A mark at an end: one glyph for each side that it points to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    /// Indexed by `Side` in the order top, right, bottom, left
    glyphs: [char; 4],
}

impl Mark {
    /// An arrow head
    pub fn arrow(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::of(['^', '>', 'v', '<']),
            _ => Self::of(['▲', '▶', '▼', '◀']),
        }
    }

    /// A hollow arrow head
    pub fn hollow(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self::arrow(style),
            _ => Self::of(['△', '▷', '▽', '◁']),
        }
    }

    /// The same glyph for each side, such as `o` or `x`
    pub fn same(c: char) -> Self {
        Self::of([c; 4])
    }

    /// The glyphs for the sides top, right, bottom and left
    pub fn of(glyphs: [char; 4]) -> Self {
        Self { glyphs }
    }

    fn glyph(&self, side: Side) -> char {
        let k = match side {
            Side::Top => 0,
            Side::Right => 1,
            Side::Bottom => 2,
            Side::Left => 3,
        };
        self.glyphs[k]
    }
}

/// The glyphs of one edge
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EdgeGlyphs {
    pub lines: Lines,
    pub start: Option<Mark>,
    pub end: Option<Mark>,
}

/// What one cell gets
#[derive(Debug, Clone, Copy)]
struct Cell {
    mask: u8,
    /// The first edge in the cell: its lines give the glyph
    edge: usize,
    mark: Option<char>,
}

/// Draw each route on the canvas, with the glyphs of its edge.
///
/// A cell that many routes share gets one glyph, from all their
/// directions. The routes of edges with many shared lane cells list those
/// cells again; the map draws each cell one time.
pub(crate) fn draw_routes(
    canvas: &mut AsciiCanvas,
    routes: &[Option<Route>],
    glyphs: impl Fn(usize) -> EdgeGlyphs,
) {
    let mut cells: BTreeMap<(usize, usize), Cell> = BTreeMap::new();
    let mut borders: Vec<((usize, usize), Side)> = Vec::new();
    for (e, route) in routes.iter().enumerate() {
        let Some(route) = route else { continue };
        let g = glyphs(e);
        let path = &route.cells;
        let last = path.len() - 1;
        for (k, &cell) in path.iter().enumerate() {
            let mut mask = 0;
            if k > 0 {
                mask |= bit(side_to(cell, path[k - 1]));
            }
            if k < last {
                mask |= bit(side_to(cell, path[k + 1]));
            }
            let mut mark = None;
            for (end, side, at_end) in [(g.start, route.toward.0, 0), (g.end, route.toward.1, last)]
            {
                if k != at_end {
                    continue;
                }
                mask |= bit(side);
                match end {
                    Some(m) => mark = Some(m.glyph(side)),
                    None => borders.push((cell, side)),
                }
            }
            let entry = cells.entry(cell).or_insert(Cell {
                mask: 0,
                edge: e,
                mark: None,
            });
            entry.mask |= mask;
            entry.mark = entry.mark.or(mark);
        }
    }
    for (&(x, y), cell) in &cells {
        let c = cell
            .mark
            .unwrap_or_else(|| glyphs(cell.edge).lines.glyph(cell.mask));
        canvas.set_char(x, y, c);
    }
    // An end without a mark joins the border of its box.
    for ((x, y), side) in borders {
        let at = match side {
            Side::Top => y.checked_sub(1).map(|y| (x, y)),
            Side::Right => Some((x + 1, y)),
            Side::Bottom => Some((x, y + 1)),
            Side::Left => x.checked_sub(1).map(|x| (x, y)),
        };
        let Some((bx, by)) = at else { continue };
        if bx >= canvas.width() || by >= canvas.height() {
            continue;
        }
        if let Some(j) = border_junction(canvas.get_char(bx, by), side.opposite()) {
            canvas.set_char(bx, by, j);
        }
    }
}

/// The junction of a straight border line with a line from side `from`
fn border_junction(border: char, from: Side) -> Option<char> {
    let j = match (border, from) {
        ('─', Side::Bottom) => '┬',
        ('─', Side::Top) => '┴',
        ('│', Side::Right) => '├',
        ('│', Side::Left) => '┤',
        ('═', Side::Bottom) => '╤',
        ('═', Side::Top) => '╧',
        ('║', Side::Right) => '╟',
        ('║', Side::Left) => '╢',
        ('-' | '|', _) => '+',
        _ => return None,
    };
    Some(j)
}

#[cfg(test)]
mod tests {
    use super::super::EdgeLabels;
    use super::*;
    use crate::core::{BoxChars, Rect};

    fn route(cells: &[(usize, usize)], toward: (Side, Side)) -> Option<Route> {
        Some(Route {
            cells: cells.to_vec(),
            labels: EdgeLabels::default(),
            reversed: false,
            fallback: false,
            toward,
        })
    }

    /// Two boxes, A at the top left and B at the bottom right, and a route
    /// from the bottom of A to the top of B with one bend
    fn drawn(style: CharacterSet, glyphs: EdgeGlyphs) -> String {
        let mut canvas = AsciiCanvas::new(11, 8);
        let frame = BoxChars::rectangle(style);
        canvas.draw_frame(Rect::new(0, 0, 5, 3), &frame);
        canvas.draw_frame(Rect::new(6, 5, 5, 3), &frame);
        let r = route(
            &[
                (2, 3),
                (2, 4),
                (3, 4),
                (4, 4),
                (5, 4),
                (6, 4),
                (7, 4),
                (8, 4),
            ],
            (Side::Top, Side::Bottom),
        );
        draw_routes(&mut canvas, &[r], |_| glyphs);
        canvas.to_string()
    }

    #[test]
    fn a_route_with_an_arrow_in_each_style() {
        let cases = [
            (
                CharacterSet::Unicode,
                "┌───┐\n│   │\n└─┬─┘\n  │\n  └─────▼\n      ┌───┐\n      │   │\n      └───┘",
            ),
            (
                CharacterSet::UnicodeMath,
                "┌───┐\n│   │\n└─┬─┘\n  │\n  └─────▼\n      ┌───┐\n      │   │\n      └───┘",
            ),
            (
                CharacterSet::Ascii,
                "+---+\n|   |\n+-+-+\n  |\n  +-----v\n      +---+\n      |   |\n      +---+",
            ),
            (
                CharacterSet::Compact,
                "+---+\n|   |\n+-+-+\n  |\n  +-----v\n      +---+\n      |   |\n      +---+",
            ),
        ];
        for (style, want) in cases {
            let glyphs = EdgeGlyphs {
                lines: Lines::solid(style),
                start: None,
                end: Some(Mark::arrow(style)),
            };
            let got = drawn(style, glyphs);
            let got: Vec<&str> = got.lines().map(str::trim_end).collect();
            let want: Vec<&str> = want.lines().collect();
            assert_eq!(got, want, "{style:?}");
        }
    }

    #[test]
    fn dotted_and_thick_lines_keep_their_glyphs() {
        let style = CharacterSet::Unicode;
        let dotted = EdgeGlyphs {
            lines: Lines::dotted(style),
            start: None,
            end: Some(Mark::hollow(style)),
        };
        let got = drawn(style, dotted);
        assert!(
            got.contains("┆") && got.contains("┄") && got.contains("▽"),
            "{got}"
        );
        let thick = EdgeGlyphs {
            lines: Lines::thick(style),
            start: Some(Mark::same('o')),
            end: None,
        };
        let got = drawn(style, thick);
        assert!(
            got.contains("┗━━━━━┓") && got.contains('o') && got.contains('┴'),
            "{got}"
        );
    }

    #[test]
    fn shared_cells_get_one_junction() {
        // Two routes from one start: a shared trunk that forks, and a third
        // route that crosses the trunk.
        let style = CharacterSet::Unicode;
        let mut canvas = AsciiCanvas::new(9, 6);
        let a = route(
            &[(4, 0), (4, 1), (4, 2), (3, 2), (2, 2), (2, 3)],
            (Side::Top, Side::Bottom),
        );
        let b = route(
            &[(4, 0), (4, 1), (4, 2), (5, 2), (6, 2), (6, 3)],
            (Side::Top, Side::Bottom),
        );
        let c = route(
            &[
                (0, 1),
                (1, 1),
                (2, 1),
                (3, 1),
                (4, 1),
                (5, 1),
                (6, 1),
                (7, 1),
                (8, 1),
            ],
            (Side::Left, Side::Right),
        );
        let glyphs = |_| EdgeGlyphs {
            lines: Lines::solid(style),
            start: None,
            end: None,
        };
        draw_routes(&mut canvas, &[a, b, c], glyphs);
        let got = canvas.to_string();
        let rows: Vec<&str> = got.lines().map(str::trim_end).collect();
        assert_eq!(rows[1], "────┼────");
        assert_eq!(rows[2], "  ┌─┴─┐");
        assert_eq!(rows[3], "  │   │");
    }
}
