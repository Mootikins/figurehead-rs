//! The frame of a top-down layout. The stages work across the ranks (a
//! column) and along the ranks (a row), as in a top-down layout. The last
//! stage turns the result into the direction of the graph.

use crate::core::graph::{Side, Size};
use crate::core::Direction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The side of a node toward the rank before it
    pub upper: Side,
    /// The side of a node toward the rank after it
    pub lower: Side,
    /// True: the rows of the frame are columns of the drawing
    pub across_y: bool,
    /// True: the rows of the frame go in the reverse order
    pub flip: bool,
}

impl Frame {
    pub fn of(direction: Direction) -> Self {
        let (upper, across_y, flip) = match direction {
            Direction::TopDown => (Side::Top, false, false),
            Direction::BottomUp => (Side::Bottom, false, true),
            Direction::LeftRight => (Side::Left, true, false),
            Direction::RightLeft => (Side::Right, true, true),
        };
        Self {
            upper,
            lower: upper.opposite(),
            across_y,
            flip,
        }
    }

    /// The side of a box toward the next unit of its rank (`after`) or
    /// toward the unit before it
    pub fn across_side(self, after: bool) -> Side {
        match (self.across_y, after) {
            (false, true) => Side::Right,
            (false, false) => Side::Left,
            (true, true) => Side::Bottom,
            (true, false) => Side::Top,
        }
    }

    /// The size of a box across the ranks and along the ranks
    pub fn size(self, size: Size) -> (usize, usize) {
        if self.across_y {
            (size.h, size.w)
        } else {
            (size.w, size.h)
        }
    }

    /// The drawing cell of frame cell `(column, row)`, in a frame of
    /// `rows` rows
    pub fn cell(self, (column, row): (usize, usize), rows: usize) -> (usize, usize) {
        let row = if self.flip { rows - 1 - row } else { row };
        if self.across_y {
            (row, column)
        } else {
            (column, row)
        }
    }

    /// The frame cell of drawing cell `(x, y)`, in a frame of `rows` rows
    pub fn uncell(self, (x, y): (usize, usize), rows: usize) -> (usize, usize) {
        let (column, row) = if self.across_y { (y, x) } else { (x, y) };
        (column, if self.flip { rows - 1 - row } else { row })
    }

    /// The drawing size of a frame of `columns` and `rows`
    pub fn extent(self, columns: usize, rows: usize) -> Size {
        let (w, h) = if self.across_y {
            (rows, columns)
        } else {
            (columns, rows)
        };
        Size::new(w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_right_frame_swaps_the_axes() {
        let f = Frame::of(Direction::LeftRight);
        assert_eq!(f.cell((3, 1), 10), (1, 3));
        assert_eq!(f.size(Size::new(7, 3)), (3, 7));
        assert_eq!((f.upper, f.lower), (Side::Left, Side::Right));
    }

    #[test]
    fn a_bottom_up_frame_reverses_the_rows() {
        let f = Frame::of(Direction::BottomUp);
        assert_eq!(f.cell((3, 1), 10), (3, 8));
        assert_eq!(f.upper, Side::Bottom);
    }
}
