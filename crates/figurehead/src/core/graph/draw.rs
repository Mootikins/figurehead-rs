//! The drawing of routes on a canvas: lines, corners, junctions where
//! routes share cells or cross a border, and the marks at the ends.
//!
//! The plugin draws its boxes first, then calls [`draw_routes`]. Each
//! route cell gets one glyph from the directions of all routes in the
//! cell (up, right, down, left), so a shared trunk, a fork and a crossing
//! get the right junction. The rules are in the doc of `draw_routes`.

use super::{Route, Side};
use crate::core::{
    line_bits, line_glyph, AsciiCanvas, CharacterSet, LineChars, LineWeight, LINE_DOWN, LINE_LEFT,
    LINE_RIGHT, LINE_UP,
};

fn bit(side: Side) -> u8 {
    match side {
        Side::Top => LINE_UP,
        Side::Right => LINE_RIGHT,
        Side::Bottom => LINE_DOWN,
        Side::Left => LINE_LEFT,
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

/// The line style of an edge: a character set and a weight. The glyphs
/// come from `line_glyph` in `core/box_drawing.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lines {
    style: CharacterSet,
    weight: LineWeight,
}

impl Lines {
    /// A solid line
    pub fn solid(style: CharacterSet) -> Self {
        Self {
            style,
            weight: LineWeight::Light,
        }
    }

    /// A dotted line, with light corners
    pub fn dotted(style: CharacterSet) -> Self {
        Self {
            style,
            weight: LineWeight::Dotted,
        }
    }

    /// A thick line
    pub fn thick(style: CharacterSet) -> Self {
        Self {
            style,
            weight: LineWeight::Heavy,
        }
    }
}

/// A mark at an end: one glyph for each side that it points to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    /// Indexed by `Side` in the order top, right, bottom, left
    glyphs: [char; 4],
}

impl Mark {
    /// An arrow head (the arrows of `LineChars`)
    pub fn arrow(style: CharacterSet) -> Self {
        let c = LineChars::new(style);
        Self::of([c.arrow_up, c.arrow_right, c.arrow_down, c.arrow_left])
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

/// What one cell gets, in 16 bits: a dense grid of these takes 2 bytes
/// for each cell of the drawing
#[derive(Debug, Clone, Copy, Default)]
struct Cell(u16);

impl Cell {
    /// The directions of the routes (`LINE_UP` ... `LINE_LEFT`)
    const MASK: u16 = 0b1111;
    /// A route is in the cell.
    const USED: u16 = 1 << 4;
    /// A route does not go straight through the cell.
    const BENT: u16 = 1 << 5;
    /// Routes of different weights meet in the cell.
    const MIXED: u16 = 1 << 6;
    /// The index of the lines of the first route, in the list of lines
    const LINES: u32 = 7;
    /// The index plus one of the lines of a route that goes straight down
    /// or up through the cell; 0 for none
    const DOWN: u32 = 10;

    fn lines(self) -> usize {
        usize::from(self.0 >> Self::LINES & 0b111)
    }

    fn down(self) -> Option<usize> {
        usize::from(self.0 >> Self::DOWN & 0b111).checked_sub(1)
    }
}

/// Draw each route on the canvas, with the glyphs of its edge.
///
/// The rules of a cell:
///
/// - The glyph joins the directions of all routes in the cell, and of the
///   border line that the canvas has there (a route crosses a group border
///   straight: `──┼──`).
/// - A cell on a border has the weight of the border. A cell where routes
///   of different weights meet (a thick and a dotted line cross) has the
///   light weight of its character set. Thus the order of the edges does
///   not change a glyph.
/// - Where routes cross straight (each route goes straight through the
///   cell), the cell shows the vertical route, as a bridge: `┼` means a
///   join only.
/// - A mark wins over a line.
/// - An end without a mark joins the border of its box, with the weight of
///   the border.
///
/// A dense grid of 2 bytes for each cell keeps the state of the cells, so
/// that a cell of many routes (a trunk) is drawn one time.
pub(crate) fn draw_routes(
    canvas: &mut AsciiCanvas,
    routes: &[Option<Route>],
    glyphs: impl Fn(usize) -> EdgeGlyphs,
) {
    let width = routes
        .iter()
        .flatten()
        .flat_map(|r| r.cells.points())
        .fold(canvas.width(), |w, c| w.max(c.0 + 1));
    let height = routes
        .iter()
        .flatten()
        .flat_map(|r| r.cells.points())
        .fold(canvas.height(), |h, c| h.max(c.1 + 1));
    let mut cells = vec![Cell::default(); width * height];
    // The different lines of the edges; a cell keeps an index in this list.
    let mut kinds: Vec<Lines> = Vec::new();
    // The mark of each end cell, in the order of the routes: the first wins.
    let mut marks: Vec<(usize, char)> = Vec::new();
    let mut borders: Vec<((usize, usize), Side, CharacterSet)> = Vec::new();
    let mut path = Vec::new();
    for (e, route) in routes.iter().enumerate() {
        let Some(route) = route else { continue };
        let g = glyphs(e);
        let kind = kinds.iter().position(|&k| k == g.lines).unwrap_or_else(|| {
            kinds.push(g.lines);
            // A cell keeps a line index in 3 bits, and `DOWN` keeps the
            // index plus one: 7 kinds of lines at most.
            assert!(
                kinds.len() <= 7,
                "more than 7 kinds of lines in one drawing"
            );
            kinds.len() - 1
        });
        path.clear();
        path.extend(route.cells.iter());
        let last = path.len() - 1;
        for (k, &cell) in path.iter().enumerate() {
            let mut mask = 0;
            if k > 0 {
                mask |= bit(side_to(cell, path[k - 1]));
            }
            if k < last {
                mask |= bit(side_to(cell, path[k + 1]));
            }
            let at = cell.1 * width + cell.0;
            for (end, side, at_end) in [(g.start, route.toward.0, 0), (g.end, route.toward.1, last)]
            {
                if k != at_end {
                    continue;
                }
                mask |= bit(side);
                match end {
                    Some(m) => marks.push((at, m.glyph(side))),
                    None => borders.push((cell, side, g.lines.style)),
                }
            }
            let c = &mut cells[at];
            if c.0 & Cell::USED == 0 {
                c.0 = Cell::USED | (kind as u16) << Cell::LINES;
            }
            let vertical = mask == LINE_UP | LINE_DOWN;
            if !(vertical || mask == LINE_LEFT | LINE_RIGHT) {
                c.0 |= Cell::BENT;
            }
            if vertical {
                c.0 = c.0 & !(0b111 << Cell::DOWN) | (kind as u16 + 1) << Cell::DOWN;
            }
            c.0 |= u16::from(mask);
            if kinds[c.lines()].weight != g.lines.weight {
                c.0 |= Cell::MIXED;
            }
        }
    }
    marks.sort_by_key(|m| m.0);
    marks.dedup_by_key(|m| m.0);
    let mut marks = marks.into_iter().peekable();
    for (at, cell) in cells.iter().enumerate() {
        if cell.0 & Cell::USED == 0 {
            continue;
        }
        let (x, y) = (at % width, at / width);
        let mark = marks.next_if(|m| m.0 == at).map(|m| m.1);
        let mask = (cell.0 & Cell::MASK) as u8;
        let lines = kinds[cell.lines()];
        let c = mark.unwrap_or_else(|| {
            let style = lines.style;
            let below = canvas.get_char(x, y);
            // An ASCII junction (`+`, or `#` of a double border) has no
            // known directions; it stays, so that the border is not cut.
            if matches!(below, '+' | '#') {
                return below;
            }
            let all = LINE_UP | LINE_DOWN | LINE_LEFT | LINE_RIGHT;
            match line_bits(below) {
                Some((bits, weight)) => line_glyph(style, weight, mask | bits),
                // Two routes cross: the vertical one goes over the other
                // (`┼` only where routes join).
                None if cell.0 & Cell::BENT == 0 && mask == all => {
                    let down = cell.down().map_or(lines, |k| kinds[k]);
                    line_glyph(down.style, down.weight, LINE_UP | LINE_DOWN)
                }
                None if cell.0 & Cell::MIXED == 0 => line_glyph(style, lines.weight, mask),
                None => line_glyph(style, LineWeight::Light, mask),
            }
        });
        canvas.set_char(x, y, c);
    }
    drop(cells);
    // An end without a mark joins the border of its box.
    for ((x, y), side, style) in borders {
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
        if let Some((bits, weight)) = line_bits(canvas.get_char(bx, by)) {
            let joined = line_glyph(style, weight, bits | bit(side.opposite()));
            canvas.set_char(bx, by, joined);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::EdgeLabels;
    use super::*;
    use crate::core::{BoxChars, Rect};

    fn route(cells: &[(usize, usize)], toward: (Side, Side)) -> Option<Route> {
        Some(Route {
            cells: crate::core::graph::Path::from_cells(cells),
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

    /// A route across a double border in ASCII keeps the border
    #[test]
    fn a_route_across_an_ascii_double_border_keeps_it() {
        let mut canvas = AsciiCanvas::new(9, 3);
        canvas.draw_frame(
            Rect::new(2, 0, 5, 3),
            &BoxChars::double(CharacterSet::Ascii),
        );
        let r = route(
            &[
                (0, 1),
                (1, 1),
                (2, 1),
                (3, 1),
                (4, 1),
                (5, 1),
                (6, 1),
                (7, 1),
            ],
            (Side::Left, Side::Right),
        );
        let lines = Lines::solid(CharacterSet::Ascii);
        draw_routes(&mut canvas, &[r], |_| EdgeGlyphs {
            lines,
            start: None,
            end: None,
        });
        assert_eq!(canvas.to_string().lines().nth(1), Some("--#---#-"));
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
        // Route c crosses the trunk: the trunk goes over it (the owner's
        // rule: `┼` only where lines join).
        assert_eq!(rows[1], "────│────");
        assert_eq!(rows[2], "  ┌─┴─┐");
        assert_eq!(rows[3], "  │   │");
    }

    fn plain(lines: Lines) -> EdgeGlyphs {
        EdgeGlyphs {
            lines,
            start: None,
            end: None,
        }
    }

    #[test]
    fn a_route_across_a_group_border_joins_the_border() {
        let style = CharacterSet::Unicode;
        let mut canvas = AsciiCanvas::new(9, 5);
        canvas.draw_frame(Rect::new(0, 1, 9, 3), &BoxChars::rectangle(style));
        let r = route(
            &[(4, 0), (4, 1), (4, 2), (4, 3), (4, 4)],
            (Side::Top, Side::Bottom),
        );
        draw_routes(&mut canvas, &[r], |_| plain(Lines::solid(style)));
        let got = canvas.to_string();
        let rows: Vec<&str> = got.lines().map(str::trim_end).collect();
        assert_eq!(rows[1], "┌───┼───┐");
        assert_eq!(rows[3], "└───┼───┘");
    }

    #[test]
    fn a_crossing_of_two_weights_is_light_in_each_order() {
        let style = CharacterSet::Unicode;
        let down = route(
            &[(2, 0), (2, 1), (2, 2), (2, 3), (2, 4)],
            (Side::Top, Side::Bottom),
        );
        let across = route(
            &[(0, 2), (1, 2), (2, 2), (3, 2), (4, 2)],
            (Side::Left, Side::Right),
        );
        for order in [[0, 1], [1, 0]] {
            let mut canvas = AsciiCanvas::new(5, 5);
            let routes = [down.clone(), across.clone()];
            let routes = [routes[order[0]].clone(), routes[order[1]].clone()];
            let weights = [Lines::thick(style), Lines::dotted(style)];
            draw_routes(&mut canvas, &routes, |e| plain(weights[order[e]]));
            // A crossing shows the vertical line going over: no `┼`.
            assert_eq!(canvas.get_char(2, 2), '┃', "{order:?}");
            assert_eq!(canvas.get_char(2, 0), '┃');
            assert_eq!(canvas.get_char(0, 2), '┄');
        }
    }

    #[test]
    fn an_end_joins_a_heavy_border_with_its_weight() {
        let style = CharacterSet::Unicode;
        let mut canvas = AsciiCanvas::new(5, 5);
        for x in 0..5 {
            canvas.set_char(x, 2, '━');
        }
        let r = route(&[(2, 3), (2, 4)], (Side::Top, Side::Bottom));
        draw_routes(&mut canvas, &[r], |_| plain(Lines::solid(style)));
        assert_eq!(canvas.get_char(2, 2), '┳');
    }
}
