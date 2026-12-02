//! Git graph branch-lane layout
//!
//! Mirrors mermaid's gitGraphRenderer.ts placement semantics:
//! - every branch gets its own lane (row for LR, column for TB/BT), sorted
//!   by mermaid's branch order rules (`order:` attributes, `mainBranchOrder`)
//! - every commit gets its own sequence slot (column for LR, row for TB/BT)
//!   in statement order
//! - branch creation is routed as an elbow leaving the parent commit,
//!   merge/cherry-pick edges as an elbow joining the target commit
//!
//! All coordinates are ASCII canvas cells. Elbow verticals run in the
//! label-free margin cells at slot boundaries, so edges never collide with
//! commit labels.

use anyhow::Result;
use std::collections::HashMap;
use tracing::{info, span, trace, Level};

use super::database::EdgeKind;
use super::GitGraphDatabase;
use crate::core::{text_cells, Database, Direction, LayoutAlgorithm};

/// A laid-out commit glyph plus its label anchor
#[derive(Debug, Clone)]
pub struct PositionedCommit {
    pub id: String,
    /// Glyph cell
    pub x: usize,
    pub y: usize,
    /// Label anchor (center for centered labels, left edge otherwise)
    pub label_x: usize,
    pub label_y: usize,
    /// Whether the label is centered on `label_x`
    pub label_centered: bool,
}

/// A laid-out edge as an axis-aligned polyline through commit glyph cells
#[derive(Debug, Clone)]
pub struct PositionedEdge {
    pub from_id: String,
    pub to_id: String,
    pub kind: EdgeKind,
    pub waypoints: Vec<(usize, usize)>,
}

/// A branch name label at the start of its lane
#[derive(Debug, Clone)]
pub struct BranchLabel {
    pub name: String,
    /// Anchor cell (left edge for LR gutter labels, center for TB headers)
    pub x: usize,
    pub y: usize,
    pub centered: bool,
}

/// Layout output containing positioned elements
#[derive(Debug)]
pub struct GitGraphLayoutResult {
    pub commits: Vec<PositionedCommit>,
    pub edges: Vec<PositionedEdge>,
    pub branch_labels: Vec<BranchLabel>,
    pub width: usize,
    pub height: usize,
}

impl GitGraphLayoutResult {
    fn empty() -> Self {
        Self {
            commits: Vec::new(),
            edges: Vec::new(),
            branch_labels: Vec::new(),
            width: 0,
            height: 0,
        }
    }
}

/// Rows a lane occupies in LR layouts: glyph row, label row, spacer row
const LR_LANE_HEIGHT: usize = 3;
/// Rows a sequence slot occupies in TB/BT layouts: glyph row, spacer row
const TB_SLOT_HEIGHT: usize = 2;

/// Git graph layout algorithm
pub struct GitGraphLayoutAlgorithm;

impl GitGraphLayoutAlgorithm {
    pub fn new() -> Self {
        Self
    }
}

impl Default for GitGraphLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared per-diagram data resolved before coordinate assignment
struct Prepared<'a> {
    /// Whether the slots run against the time order (RL/BT)
    reversed: bool,
    /// Branch names in lane order
    lanes: Vec<String>,
    /// Commit ids in sequence (statement) order
    seq: Vec<&'a str>,
    /// commit id -> sequence slot index (possibly reversed for RL/BT)
    slot: HashMap<&'a str, usize>,
    /// commit id -> lane index
    lane_of: HashMap<&'a str, usize>,
    /// display label width per sequence slot
    label_widths: Vec<usize>,
}

fn prepare(database: &GitGraphDatabase) -> Prepared<'_> {
    let lanes = database.lane_order();
    let lane_index: HashMap<&str, usize> = lanes
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();

    let seq: Vec<&str> = database
        .commit_sequence()
        .iter()
        .map(String::as_str)
        .collect();

    let reversed = database.direction().is_reversed();
    let n = seq.len();
    let slot: HashMap<&str, usize> = seq
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, if reversed { n - 1 - i } else { i }))
        .collect();

    let lane_of: HashMap<&str, usize> = seq
        .iter()
        .map(|&id| {
            let lane = lane_index.get(database.branch_of(id)).copied().unwrap_or(0);
            (id, lane)
        })
        .collect();

    let mut label_widths = vec![0usize; n];
    for &id in &seq {
        label_widths[slot[id]] = text_cells(database.display_label(id).as_str());
    }

    Prepared {
        reversed,
        lanes,
        seq,
        slot,
        lane_of,
        label_widths,
    }
}

impl Prepared<'_> {
    /// Whether the parent slot comes after the child slot in time. Mermaid
    /// allows this for a repeated commit ID, and draws a backward link.
    fn is_backward(&self, parent_slot: usize, child_slot: usize) -> bool {
        (parent_slot > child_slot) != self.reversed
    }
}

/// LR / RL: lanes are rows, sequence slots are columns
fn layout_horizontal(database: &GitGraphDatabase, prep: &Prepared) -> GitGraphLayoutResult {
    let show_branches = database.show_branches();

    // Left gutter for branch name labels
    let gutter = if show_branches {
        prep.lanes
            .iter()
            .map(|name| text_cells(name.as_str()))
            .max()
            .unwrap_or(0)
            + 2
    } else {
        0
    };

    // One column per sequence slot, wide enough that the centered label
    // leaves the first and last cells free as elbow channels
    let n = prep.seq.len();
    let mut col_start = vec![0usize; n];
    let mut col_width = vec![0usize; n];
    let mut x = gutter;
    for i in 0..n {
        col_start[i] = x;
        col_width[i] = prep.label_widths[i].max(1) + 4;
        x += col_width[i];
    }
    let width = x;
    let glyph_x: Vec<usize> = (0..n).map(|i| col_start[i] + col_width[i] / 2).collect();

    let lane_y = |lane: usize| lane * LR_LANE_HEIGHT;

    let commits = prep
        .seq
        .iter()
        .map(|&id| {
            let s = prep.slot[id];
            let y = lane_y(prep.lane_of[id]);
            PositionedCommit {
                id: id.to_string(),
                x: glyph_x[s],
                y,
                label_x: glyph_x[s],
                label_y: y + 1,
                label_centered: true,
            }
        })
        .collect();

    let mut edges = Vec::new();
    for edge in database.edges() {
        let (Some(&sp), Some(&sc)) = (
            prep.slot.get(edge.from.as_str()),
            prep.slot.get(edge.to.as_str()),
        ) else {
            continue;
        };
        let kind = database.edge_kind(&edge.from, &edge.to);
        let (lp, lc) = (
            prep.lane_of[edge.from.as_str()],
            prep.lane_of[edge.to.as_str()],
        );
        let (yp, yc) = (lane_y(lp), lane_y(lc));
        let (xp, xc) = (glyph_x[sp], glyph_x[sc]);

        let waypoints = if prep.is_backward(sp, sc) {
            // The line leaves the parent lane in the free row under its
            // labels, so it does not run along a lane through other commits.
            let bp = boundary_toward(col_start[sp], col_width[sp], xc > xp);
            let bc = boundary_toward(col_start[sc], col_width[sc], xp > xc);
            let yd = yp + 2;
            vec![(xp, yp), (bp, yp), (bp, yd), (bc, yd), (bc, yc), (xc, yc)]
        } else if lp == lc {
            vec![(xp, yp), (xc, yc)]
        } else {
            // Elbow channel: fork edges turn at the parent slot's boundary
            // (leaving the parent immediately); merge/cherry-pick edges turn
            // at the child slot's boundary (joining right at the target)
            let xb = match kind {
                EdgeKind::Parent => boundary_toward(col_start[sp], col_width[sp], xp < xc),
                EdgeKind::Merge | EdgeKind::CherryPick => {
                    boundary_toward(col_start[sc], col_width[sc], xc < xp)
                }
            };
            vec![(xp, yp), (xb, yp), (xb, yc), (xc, yc)]
        };
        edges.push(PositionedEdge {
            from_id: edge.from.clone(),
            to_id: edge.to.clone(),
            kind,
            waypoints,
        });
    }

    let branch_labels = if show_branches {
        prep.lanes
            .iter()
            .enumerate()
            .map(|(i, name)| BranchLabel {
                name: name.clone(),
                x: 0,
                y: lane_y(i),
                centered: false,
            })
            .collect()
    } else {
        Vec::new()
    };

    let lowest = edges.iter().flat_map(|e| &e.waypoints).map(|&(_, y)| y);
    let height = lowest
        .max()
        .unwrap_or(0)
        .max(lane_y(prep.lanes.len().saturating_sub(1)) + 1)
        + 1;
    GitGraphLayoutResult {
        commits,
        edges,
        branch_labels,
        width,
        height,
    }
}

/// The label-free margin cell on the side of a slot facing the neighbor
fn boundary_toward(start: usize, width: usize, toward_right: bool) -> usize {
    if toward_right {
        start + width - 1
    } else {
        start
    }
}

/// TB / BT: lanes are columns, sequence slots are rows
fn layout_vertical(database: &GitGraphDatabase, prep: &Prepared) -> GitGraphLayoutResult {
    let show_branches = database.show_branches();
    let header = if show_branches { 2 } else { 0 };
    let n = prep.seq.len();

    // Widest commit label per lane (labels sit right of the glyph)
    let mut lane_label_w = vec![0usize; prep.lanes.len()];
    for &id in &prep.seq {
        let w = prep.label_widths[prep.slot[id]];
        let lane = prep.lane_of[id];
        lane_label_w[lane] = lane_label_w[lane].max(w);
    }

    let mut lane_x = vec![0usize; prep.lanes.len()];
    let mut x = 0usize;
    for (i, name) in prep.lanes.iter().enumerate() {
        let name_w = if show_branches {
            text_cells(name.as_str())
        } else {
            0
        };
        // Glyph column: branch name is centered above it
        let glyph_off = (name_w / 2).max(1);
        lane_x[i] = x + glyph_off;
        let label_extent = if lane_label_w[i] > 0 {
            glyph_off + 2 + lane_label_w[i]
        } else {
            glyph_off + 1
        };
        let name_extent = glyph_off + name_w.saturating_sub(name_w / 2);
        x += label_extent.max(name_extent) + 3;
    }
    let width = x;

    let row_y = |slot: usize| header + slot * TB_SLOT_HEIGHT;

    let commits = prep
        .seq
        .iter()
        .map(|&id| {
            let y = row_y(prep.slot[id]);
            let gx = lane_x[prep.lane_of[id]];
            PositionedCommit {
                id: id.to_string(),
                x: gx,
                y,
                label_x: gx + 2,
                label_y: y,
                label_centered: false,
            }
        })
        .collect();

    let mut edges = Vec::new();
    for edge in database.edges() {
        let (Some(&sp), Some(&sc)) = (
            prep.slot.get(edge.from.as_str()),
            prep.slot.get(edge.to.as_str()),
        ) else {
            continue;
        };
        let kind = database.edge_kind(&edge.from, &edge.to);
        let (lp, lc) = (
            prep.lane_of[edge.from.as_str()],
            prep.lane_of[edge.to.as_str()],
        );
        let (xp, xc) = (lane_x[lp], lane_x[lc]);
        let (yp, yc) = (row_y(sp), row_y(sc));

        let waypoints = if prep.is_backward(sp, sc) {
            // The line leaves the parent lane in the free column left of its
            // glyphs, and reaches the child from the spacer row next to it.
            let xd = xp - 1;
            let ys = if yp > yc { yc + 1 } else { yc - 1 };
            vec![(xp, yp), (xd, yp), (xd, ys), (xc, ys), (xc, yc)]
        } else if lp == lc {
            vec![(xp, yp), (xc, yc)]
        } else {
            // Fork: turn on the spacer row next to the parent; merge/pick:
            // turn on the spacer row next to the child
            let yb = match kind {
                EdgeKind::Parent => {
                    if yc > yp {
                        yp + 1
                    } else {
                        yp - 1
                    }
                }
                EdgeKind::Merge | EdgeKind::CherryPick => {
                    if yc > yp {
                        yc - 1
                    } else {
                        yc + 1
                    }
                }
            };
            vec![(xp, yp), (xp, yb), (xc, yb), (xc, yc)]
        };
        edges.push(PositionedEdge {
            from_id: edge.from.clone(),
            to_id: edge.to.clone(),
            kind,
            waypoints,
        });
    }

    let branch_labels = if show_branches {
        prep.lanes
            .iter()
            .enumerate()
            .map(|(i, name)| BranchLabel {
                name: name.clone(),
                x: lane_x[i],
                y: 0,
                centered: true,
            })
            .collect()
    } else {
        Vec::new()
    };

    let height = row_y(n.saturating_sub(1)) + 1;
    GitGraphLayoutResult {
        commits,
        edges,
        branch_labels,
        width,
        height,
    }
}

impl LayoutAlgorithm<GitGraphDatabase> for GitGraphLayoutAlgorithm {
    type Output = GitGraphLayoutResult;

    fn layout(&self, database: &GitGraphDatabase) -> Result<Self::Output> {
        let layout_span = span!(
            Level::INFO,
            "layout_gitgraph",
            commit_count = database.commit_sequence().len(),
            direction = ?database.direction()
        );
        let _enter = layout_span.enter();

        trace!("Starting git graph branch-lane layout");

        let prep = prepare(database);
        if prep.seq.is_empty() {
            return Ok(GitGraphLayoutResult::empty());
        }

        let result = match database.direction() {
            Direction::LeftRight | Direction::RightLeft => layout_horizontal(database, &prep),
            Direction::TopDown | Direction::BottomUp => layout_vertical(database, &prep),
        };

        info!(
            commit_count = result.commits.len(),
            edge_count = result.edges.len(),
            lane_count = prep.lanes.len(),
            width = result.width,
            height = result.height,
            "Git graph layout completed"
        );

        Ok(result)
    }

    fn name(&self) -> &'static str {
        "gitgraph"
    }

    fn direction(&self) -> &'static str {
        "left-right"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positioned<'a>(result: &'a GitGraphLayoutResult, id: &str) -> &'a PositionedCommit {
        result
            .commits
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("commit {id} missing from layout"))
    }

    #[test]
    fn test_basic_layout() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("c1", Some("Initial")).unwrap();
        db.add_commit("c2", Some("Feature")).unwrap();
        db.add_parent_edge("c2", "c1").unwrap();

        let layout = GitGraphLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.commits.len(), 2);
        assert_eq!(result.edges.len(), 1);
        assert!(result.width > 0);
        assert!(result.height > 0);
    }

    #[test]
    fn test_lanes_assign_distinct_rows_lr() {
        use super::super::database::CommitMeta;
        let mut db = GitGraphDatabase::new();
        db.add_commit("a", None::<String>).unwrap();
        db.add_commit("b", None::<String>).unwrap();
        db.set_commit_meta(
            "a",
            CommitMeta {
                branch: Some("main".into()),
                ..Default::default()
            },
        );
        db.set_commit_meta(
            "b",
            CommitMeta {
                branch: Some("develop".into()),
                ..Default::default()
            },
        );
        db.register_branch("develop", None);
        db.add_parent_edge("a", "b").unwrap();

        let result = GitGraphLayoutAlgorithm::new().layout(&db).unwrap();
        let a = positioned(&result, "a");
        let b = positioned(&result, "b");
        assert_eq!(a.y, 0, "main lane is the first row");
        assert_eq!(b.y, LR_LANE_HEIGHT, "develop gets its own lane row");
        assert!(b.x > a.x, "later commit is in a later column");
        // Cross-lane edge is an elbow, not a straight line
        assert_eq!(result.edges[0].waypoints.len(), 4);
    }

    #[test]
    fn test_branch_labels_present_by_default() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("a", None::<String>).unwrap();
        db.register_branch("develop", None);
        let result = GitGraphLayoutAlgorithm::new().layout(&db).unwrap();
        let names: Vec<&str> = result
            .branch_labels
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, vec!["main", "develop"]);

        db.set_show_branches(false);
        let result = GitGraphLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(result.branch_labels.is_empty());
    }

    #[test]
    fn test_tb_layout_transposes() {
        use crate::core::Direction;
        let mut db = GitGraphDatabase::with_direction(Direction::TopDown);
        db.add_commit("a", None::<String>).unwrap();
        db.add_commit("b", None::<String>).unwrap();
        db.add_parent_edge("a", "b").unwrap();
        let result = GitGraphLayoutAlgorithm::new().layout(&db).unwrap();
        let a = positioned(&result, "a");
        let b = positioned(&result, "b");
        assert_eq!(a.x, b.x, "same lane means same column in TB");
        assert!(b.y > a.y, "later commit is lower in TB");
    }

    #[test]
    fn test_bt_layout_reverses_rows() {
        use crate::core::Direction;
        let mut db = GitGraphDatabase::with_direction(Direction::BottomUp);
        db.add_commit("old", None::<String>).unwrap();
        db.add_commit("new", None::<String>).unwrap();
        db.add_parent_edge("old", "new").unwrap();
        let result = GitGraphLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(
            positioned(&result, "new").y < positioned(&result, "old").y,
            "BT places newest commit on top"
        );
    }
}
