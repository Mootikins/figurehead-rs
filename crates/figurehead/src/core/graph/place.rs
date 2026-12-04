//! The placement of a layout: a rectangle for each node and each group.
//! C4 gives its own placement (see `layout_placed`).

use super::{GroupBox, Rect, Size};

/// The result of the placement stage
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placement {
    pub size: Size,
    pub nodes: Vec<Rect>,
    /// The divider list of each group is empty
    pub groups: Vec<GroupBox>,
    /// True for each edge that the cycle removal turned
    pub reversed: Vec<bool>,
    /// The lane of each edge: one rectangle for each rank between its ends,
    /// in order from the `from` end to the `to` end. Each rectangle is one
    /// cell wide across the ranks, and as long as its rank. No node, group
    /// border or other lane is in it, so the route stage leads the edge
    /// straight through it.
    ///
    /// The list is empty for an edge between two adjacent ranks, a self
    /// loop, an edge to a note, and an edge between a group and a member.
    /// The route stage searches the grid for these edges. An edge between a
    /// group and a member goes from the member to the inner side of the
    /// group border (see `Graph::inside`).
    pub lanes: Vec<Vec<Rect>>,
    pub ranks: Ranks,
}

/// The ranks of a placement. C4 has none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Ranks {
    /// The first and the last rank of each node. A note has the ranks of
    /// its target. `None` for a note beside an empty group.
    pub node: Vec<Option<(usize, usize)>>,
    /// The first and the last rank of each group; `None` for an empty group
    pub group: Vec<Option<(usize, usize)>>,
    /// The rank of each lane rectangle of each edge (see `Placement::lanes`)
    pub lane: Vec<Vec<usize>>,
    /// The first row and the height of each rank, in the frame where the
    /// ranks go down. Gap `r` is the room between rank `r` and rank `r + 1`.
    pub bands: Vec<(usize, usize)>,
    /// The length of the frame along the ranks
    pub length: usize,
    /// The ranks go across (LR, RL)
    pub across: bool,
    /// The ranks go up or left (BT, RL)
    pub back: bool,
}
