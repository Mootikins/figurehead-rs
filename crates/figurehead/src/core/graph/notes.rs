//! Notes: the room that the notes take around a box.

use super::{Rect, Side, Sides, Size};

/// A box with its notes
#[derive(Debug, Clone)]
pub(super) struct Foot {
    pub(super) size: Size,
    /// The position of the box in the foot
    pub(super) at: (usize, usize),
    /// The room that the notes take on each side
    pub(super) ext: Sides<usize>,
    /// Each note and its rectangle in the foot
    pub(super) notes: Vec<(usize, Rect)>,
}

/// Put the notes around a box of the size `core`.
///
/// The notes of one side stand in a line away from the box, with `gap`
/// cells between them. A note is centered along its side.
pub(super) fn foot(core: Size, notes: &[(usize, Size, Side)], gap: usize) -> Foot {
    let on = |side: Side| notes.iter().filter(move |n| n.2 == side);
    let ext = Sides {
        top: on(Side::Top).map(|n| n.1.h + gap).sum(),
        right: on(Side::Right).map(|n| n.1.w + gap).sum(),
        bottom: on(Side::Bottom).map(|n| n.1.h + gap).sum(),
        left: on(Side::Left).map(|n| n.1.w + gap).sum(),
    };
    let wide = on(Side::Top).chain(on(Side::Bottom)).map(|n| n.1.w);
    let core_w = wide.fold(core.w, usize::max);
    let tall = on(Side::Left).chain(on(Side::Right)).map(|n| n.1.h);
    let core_h = tall.fold(core.h, usize::max);

    let mut used = Sides::splat(0);
    let mut placed = Vec::new();
    for &(note, s, side) in notes {
        // A note on the left or right side is part of `core_h`, and a note
        // on the top or bottom side is part of `core_w`.
        let mid_x = || ext.left + (core_w - s.w) / 2;
        let mid_y = || ext.top + (core_h - s.h) / 2;
        let (x, y) = match side {
            Side::Left => {
                used.left += s.w + gap;
                (ext.left - used.left, mid_y())
            }
            Side::Right => {
                let x = ext.left + core_w + gap + used.right;
                used.right += s.w + gap;
                (x, mid_y())
            }
            Side::Top => {
                used.top += s.h + gap;
                (mid_x(), ext.top - used.top)
            }
            Side::Bottom => {
                let y = ext.top + core_h + gap + used.bottom;
                used.bottom += s.h + gap;
                (mid_x(), y)
            }
        };
        placed.push((note, Rect::new(x, y, s.w, s.h)));
    }
    Foot {
        size: Size::new(ext.left + core_w + ext.right, ext.top + core_h + ext.bottom),
        at: (
            ext.left + (core_w - core.w) / 2,
            ext.top + (core_h - core.h) / 2,
        ),
        ext,
        notes: placed,
    }
}

/// The notes of each target, in the frame: `(note, size, side)`
pub(super) type NoteList = Vec<(usize, Size, Side)>;
