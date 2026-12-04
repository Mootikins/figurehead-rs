//! The placement of a layout: a rectangle for each node and each group.
//! C4 gives its own placement (see `layout_placed`).

use super::{GroupBox, Rect, Size};

/// The placement of a plugin: the size of the layout, and a rectangle for
/// each node and group
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placement {
    pub size: Size,
    pub nodes: Vec<Rect>,
    /// The divider list of each group is empty
    pub groups: Vec<GroupBox>,
}
