//! Grid layout for architecture diagrams
//!
//! The explicit edge port sides (`T`/`B`/`L`/`R`) make ASCII layout
//! deterministic without a force solver: each edge is treated as a
//! relative-position constraint (`a:R -- L:b` places `b` grid-right of
//! `a`), nodes are BFS-placed on an integer grid, and coarse column/row
//! sizing converts grid cells into character coordinates. Group frames
//! are fitted around the bounding boxes of their members.

use super::database::{icon_tag, ArchDatabase, Side};
use crate::core::text_cells;
use anyhow::Result;
use std::collections::{HashMap, VecDeque};
use tracing::{debug, span, trace, warn, Level};

/// Kind of a placed node
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Service,
    Junction,
}

/// A node (service or junction) placed at absolute character coordinates
#[derive(Debug, Clone)]
pub struct PlacedNode {
    pub id: String,
    pub kind: NodeKind,
    /// Text inside the box, e.g. `(db) Database` (empty for junctions)
    pub content: String,
    /// Top-left corner in character coordinates
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl PlacedNode {
    /// Center column of the node
    pub fn cx(&self) -> usize {
        self.x + self.width / 2
    }

    /// Center row of the node
    pub fn cy(&self) -> usize {
        self.y + self.height / 2
    }
}

/// A group frame fitted around its members
#[derive(Debug, Clone)]
pub struct PlacedGroup {
    pub id: String,
    /// Label shown in the top border, e.g. `(cloud) API`
    pub label: String,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// An edge resolved to node indices
#[derive(Debug, Clone)]
pub struct PlacedEdge {
    pub lhs_node: usize,
    pub lhs_side: Side,
    /// Index into `groups` when the edge exits via the group border
    pub lhs_frame: Option<usize>,
    pub lhs_arrow: bool,
    pub rhs_node: usize,
    pub rhs_side: Side,
    pub rhs_frame: Option<usize>,
    pub rhs_arrow: bool,
    pub title: Option<String>,
}

/// Complete layout result consumed by the renderer
#[derive(Debug, Clone)]
pub struct ArchLayout {
    pub nodes: Vec<PlacedNode>,
    /// Outermost groups first (safe painting order)
    pub groups: Vec<PlacedGroup>,
    pub edges: Vec<PlacedEdge>,
}

/// Grid-based layout algorithm
pub struct ArchLayoutAlgorithm {
    /// Horizontal gap between grid columns (characters)
    hgap: usize,
    /// Vertical gap between grid rows (characters)
    vgap: usize,
}

impl ArchLayoutAlgorithm {
    pub fn new() -> Self {
        Self { hgap: 5, vgap: 3 }
    }

    pub fn layout(&self, db: &ArchDatabase) -> Result<ArchLayout> {
        let layout_span = span!(
            Level::INFO,
            "architecture_layout",
            services = db.services().len(),
            junctions = db.junctions().len(),
            edges = db.edges().len()
        );
        let _enter = layout_span.enter();

        let specs = node_specs(db);
        if specs.is_empty() {
            anyhow::bail!("architecture diagram contains no services or junctions");
        }
        let index: HashMap<&str, usize> = specs
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect();

        let cells = place_on_grid(db, &specs, &index);
        debug!(placed = cells.len(), "grid placement complete");

        // Extra spacing when group frames must fit between cells, and
        // enough room for the longest edge label to sit between nodes
        let depth = db.max_group_depth();
        let max_title = db
            .edges()
            .iter()
            .filter_map(|e| e.title.as_deref())
            .map(text_cells)
            .max()
            .unwrap_or(0);
        let hgap = (self.hgap + 2 * depth).max(max_title + 4);
        let vgap = self.vgap + depth;
        let margin_x = 2 * depth + 1;
        let margin_y = 2 * depth + 1;

        let nodes = size_nodes(&specs, &cells, hgap, vgap, margin_x, margin_y);
        let groups = fit_group_frames(db, &specs, &nodes);
        let edges = resolve_edges(db, &index, &groups);

        Ok(ArchLayout {
            nodes,
            groups,
            edges,
        })
    }
}

impl Default for ArchLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Node specs
// ---------------------------------------------------------------------------

struct NodeSpec {
    id: String,
    kind: NodeKind,
    content: String,
    parent: Option<String>,
    width: usize,
    height: usize,
}

/// Build sizing specs for all services and junctions in declaration order
fn node_specs(db: &ArchDatabase) -> Vec<NodeSpec> {
    let mut specs = Vec::new();
    for svc in db.services() {
        let tag = svc
            .icon_text
            .clone()
            .or_else(|| svc.icon.as_deref().and_then(icon_tag).map(str::to_string));
        let label = svc.title.clone().unwrap_or_else(|| svc.id.clone());
        let content = match tag {
            Some(t) if !t.is_empty() => format!("({}) {}", t, label),
            _ => label,
        };
        let width = text_cells(content.as_str()) + 4; // borders + padding
        specs.push(NodeSpec {
            id: svc.id.clone(),
            kind: NodeKind::Service,
            content,
            parent: svc.parent.clone(),
            width,
            height: 3,
        });
    }
    for junction in db.junctions() {
        specs.push(NodeSpec {
            id: junction.id.clone(),
            kind: NodeKind::Junction,
            content: String::new(),
            parent: junction.parent.clone(),
            width: 1,
            height: 1,
        });
    }
    specs
}

// ---------------------------------------------------------------------------
// Grid placement
// ---------------------------------------------------------------------------

/// BFS-place nodes on an integer grid using edge side constraints.
///
/// Each edge yields a preferred displacement for the rhs node relative to
/// the lhs node: `dir(lhs_side) - dir(rhs_side)`, clamped to unit steps.
/// Occupied target cells fall back to the nearest free cell.
fn place_on_grid(
    db: &ArchDatabase,
    specs: &[NodeSpec],
    index: &HashMap<&str, usize>,
) -> Vec<(i32, i32)> {
    // adjacency[i] = (neighbor, preferred displacement of neighbor)
    let mut adjacency: Vec<Vec<(usize, (i32, i32))>> = vec![Vec::new(); specs.len()];
    for edge in db.edges() {
        let (Some(&a), Some(&b)) = (
            index.get(edge.lhs_id.as_str()),
            index.get(edge.rhs_id.as_str()),
        ) else {
            continue;
        };
        let d = displacement(edge.lhs_side, edge.rhs_side);
        adjacency[a].push((b, d));
        adjacency[b].push((a, (-d.0, -d.1)));
    }

    let mut positions: Vec<Option<(i32, i32)>> = vec![None; specs.len()];
    let mut occupied: HashMap<(i32, i32), usize> = HashMap::new();
    let mut max_x: i32 = -2;

    for seed in 0..specs.len() {
        if positions[seed].is_some() {
            continue;
        }
        // Start each new component to the right of everything placed so far
        let start = (max_x + 2, 0);
        let start = free_cell_near(start, &occupied);
        positions[seed] = Some(start);
        occupied.insert(start, seed);
        max_x = max_x.max(start.0);

        let mut queue = VecDeque::from([seed]);
        while let Some(current) = queue.pop_front() {
            let pos = positions[current].expect("queued node placed");
            for &(neighbor, d) in &adjacency[current] {
                if positions[neighbor].is_some() {
                    continue;
                }
                let target = (pos.0 + d.0, pos.1 + d.1);
                let cell = free_cell_near(target, &occupied);
                if cell != target {
                    trace!(
                        node = %specs[neighbor].id,
                        "preferred cell occupied; using nearest free cell"
                    );
                }
                positions[neighbor] = Some(cell);
                occupied.insert(cell, neighbor);
                max_x = max_x.max(cell.0);
                queue.push_back(neighbor);
            }
        }
    }

    positions
        .into_iter()
        .map(|p| p.expect("all nodes placed"))
        .collect()
}

/// Preferred grid displacement of the rhs node given the two exit sides
fn displacement(lhs: Side, rhs: Side) -> (i32, i32) {
    let (lx, ly) = lhs.vector();
    let (rx, ry) = rhs.vector();
    let d = (lx - rx, ly - ry);
    if d == (0, 0) {
        // Same side on both ends (e.g. a:R -- R:b): fall back to lhs exit
        return (lx, ly);
    }
    (d.0.signum(), d.1.signum())
}

/// The closest free cell to `target` (spiral probe by manhattan distance)
fn free_cell_near(target: (i32, i32), occupied: &HashMap<(i32, i32), usize>) -> (i32, i32) {
    if !occupied.contains_key(&target) {
        return target;
    }
    for radius in 1..=64i32 {
        for dx in -radius..=radius {
            let rest = radius - dx.abs();
            for dy in [rest, -rest] {
                let cell = (target.0 + dx, target.1 + dy);
                if !occupied.contains_key(&cell) {
                    return cell;
                }
                if rest == 0 {
                    break;
                }
            }
        }
    }
    warn!("no free cell found near target; overlapping placement");
    target
}

// ---------------------------------------------------------------------------
// Character-coordinate sizing
// ---------------------------------------------------------------------------

/// Convert grid cells into absolute character rectangles, centering each
/// node inside its grid cell
fn size_nodes(
    specs: &[NodeSpec],
    cells: &[(i32, i32)],
    hgap: usize,
    vgap: usize,
    margin_x: usize,
    margin_y: usize,
) -> Vec<PlacedNode> {
    let min_col = cells.iter().map(|c| c.0).min().unwrap_or(0);
    let min_row = cells.iter().map(|c| c.1).min().unwrap_or(0);
    let max_col = cells.iter().map(|c| c.0).max().unwrap_or(0);
    let max_row = cells.iter().map(|c| c.1).max().unwrap_or(0);
    let ncols = (max_col - min_col + 1) as usize;
    let nrows = (max_row - min_row + 1) as usize;

    let mut col_width = vec![1usize; ncols];
    let mut row_height = vec![1usize; nrows];
    for (spec, cell) in specs.iter().zip(cells) {
        let c = (cell.0 - min_col) as usize;
        let r = (cell.1 - min_row) as usize;
        col_width[c] = col_width[c].max(spec.width);
        row_height[r] = row_height[r].max(spec.height);
    }

    let mut col_x = vec![0usize; ncols];
    let mut x = margin_x;
    for c in 0..ncols {
        col_x[c] = x;
        x += col_width[c] + hgap;
    }
    let mut row_y = vec![0usize; nrows];
    let mut y = margin_y;
    for r in 0..nrows {
        row_y[r] = y;
        y += row_height[r] + vgap;
    }

    specs
        .iter()
        .zip(cells)
        .map(|(spec, cell)| {
            let c = (cell.0 - min_col) as usize;
            let r = (cell.1 - min_row) as usize;
            PlacedNode {
                id: spec.id.clone(),
                kind: spec.kind,
                content: spec.content.clone(),
                // Align on cell centers so nodes of different sizes in the
                // same column/row share center coordinates (straight edges)
                x: col_x[c] + col_width[c] / 2 - spec.width / 2,
                y: row_y[r] + row_height[r] / 2 - spec.height / 2,
                width: spec.width,
                height: spec.height,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Group frames
// ---------------------------------------------------------------------------

/// Fit a frame around each group's members (nodes and child groups),
/// returned outermost-first so painting order is correct
fn fit_group_frames(
    db: &ArchDatabase,
    specs: &[NodeSpec],
    nodes: &[PlacedNode],
) -> Vec<PlacedGroup> {
    // Process deepest groups first so parents can enclose child frames
    let mut order: Vec<usize> = (0..db.groups().len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(db.group_depth(&db.groups()[i].id)));

    let mut frames: HashMap<&str, (usize, usize, usize, usize)> = HashMap::new(); // id -> x,y,x2,y2
    let mut placed: Vec<(usize, PlacedGroup)> = Vec::new();

    for &gi in &order {
        let group = &db.groups()[gi];
        let mut bounds: Option<(usize, usize, usize, usize)> = None;
        let mut extend = |x: usize, y: usize, x2: usize, y2: usize| {
            bounds = Some(match bounds {
                None => (x, y, x2, y2),
                Some((bx, by, bx2, by2)) => (bx.min(x), by.min(y), bx2.max(x2), by2.max(y2)),
            });
        };

        for (spec, node) in specs.iter().zip(nodes) {
            if spec.parent.as_deref() == Some(group.id.as_str()) {
                extend(
                    node.x,
                    node.y,
                    node.x + node.width - 1,
                    node.y + node.height - 1,
                );
            }
        }
        for child in db.groups() {
            if child.parent.as_deref() == Some(group.id.as_str()) {
                if let Some(&(x, y, x2, y2)) = frames.get(child.id.as_str()) {
                    extend(x, y, x2, y2);
                }
            }
        }

        let Some((x, y, x2, y2)) = bounds else {
            warn!(group = %group.id, "group has no members; skipping frame");
            continue;
        };
        // Expand by one character on each side for the border
        let (fx, fy) = (x.saturating_sub(1), y.saturating_sub(1));
        let (fx2, fy2) = (x2 + 1, y2 + 1);
        frames.insert(group.id.as_str(), (fx, fy, fx2, fy2));

        let tag = group.icon.as_deref().and_then(icon_tag);
        let name = group.title.clone().unwrap_or_else(|| group.id.clone());
        let label = match tag {
            Some(t) => format!("({}) {}", t, name),
            None => name,
        };
        placed.push((
            gi,
            PlacedGroup {
                id: group.id.clone(),
                label,
                x: fx,
                y: fy,
                width: fx2 - fx + 1,
                height: fy2 - fy + 1,
            },
        ));
    }

    // Outermost first: shallow depth before deep
    placed.sort_by_key(|(gi, _)| db.group_depth(&db.groups()[*gi].id));
    placed.into_iter().map(|(_, g)| g).collect()
}

// ---------------------------------------------------------------------------
// Edge resolution
// ---------------------------------------------------------------------------

/// Resolve edge endpoint ids to node indices and `{group}` modifiers to
/// frame indices
fn resolve_edges(
    db: &ArchDatabase,
    index: &HashMap<&str, usize>,
    groups: &[PlacedGroup],
) -> Vec<PlacedEdge> {
    let frame_of = |node_parent: Option<&str>| -> Option<usize> {
        node_parent.and_then(|p| groups.iter().position(|g| g.id == p))
    };
    let parent_of = |id: &str| -> Option<&str> {
        db.services()
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.parent.as_deref())
            .or_else(|| {
                db.junctions()
                    .iter()
                    .find(|j| j.id == id)
                    .and_then(|j| j.parent.as_deref())
            })
    };

    db.edges()
        .iter()
        .filter_map(|edge| {
            let (Some(&a), Some(&b)) = (
                index.get(edge.lhs_id.as_str()),
                index.get(edge.rhs_id.as_str()),
            ) else {
                warn!(
                    skipped = true,
                    lhs = %edge.lhs_id,
                    rhs = %edge.rhs_id,
                    "edge references undeclared id; skipping"
                );
                return None;
            };
            Some(PlacedEdge {
                lhs_node: a,
                lhs_side: edge.lhs_side,
                lhs_frame: if edge.lhs_group {
                    frame_of(parent_of(&edge.lhs_id))
                } else {
                    None
                },
                lhs_arrow: edge.lhs_arrow,
                rhs_node: b,
                rhs_side: edge.rhs_side,
                rhs_frame: if edge.rhs_group {
                    frame_of(parent_of(&edge.rhs_id))
                } else {
                    None
                },
                rhs_arrow: edge.rhs_arrow,
                title: edge.title.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::architecture::database::{Edge, Group, Junction, Service};

    fn service(id: &str, parent: Option<&str>) -> Service {
        Service {
            id: id.to_string(),
            icon: None,
            icon_text: None,
            title: None,
            parent: parent.map(str::to_string),
        }
    }

    fn edge(lhs: &str, ls: Side, rs: Side, rhs: &str) -> Edge {
        Edge {
            lhs_id: lhs.to_string(),
            lhs_side: ls,
            lhs_group: false,
            lhs_arrow: false,
            rhs_id: rhs.to_string(),
            rhs_side: rs,
            rhs_group: false,
            rhs_arrow: false,
            title: None,
        }
    }

    #[test]
    fn test_displacement() {
        assert_eq!(displacement(Side::Right, Side::Left), (1, 0));
        assert_eq!(displacement(Side::Left, Side::Right), (-1, 0));
        assert_eq!(displacement(Side::Top, Side::Bottom), (0, -1));
        assert_eq!(displacement(Side::Bottom, Side::Top), (0, 1));
        // Diagonal for mixed sides
        assert_eq!(displacement(Side::Top, Side::Left), (1, -1));
        // Same-side fallback
        assert_eq!(displacement(Side::Right, Side::Right), (1, 0));
    }

    #[test]
    fn test_horizontal_pair_layout() {
        let mut db = ArchDatabase::new();
        db.add_service(service("a", None));
        db.add_service(service("b", None));
        db.add_edge(edge("a", Side::Right, Side::Left, "b"));
        let layout = ArchLayoutAlgorithm::new().layout(&db).unwrap();
        let a = &layout.nodes[0];
        let b = &layout.nodes[1];
        assert!(a.x + a.width <= b.x, "b should be right of a");
        assert_eq!(a.cy(), b.cy(), "same row centers");
    }

    #[test]
    fn test_vertical_pair_layout() {
        let mut db = ArchDatabase::new();
        db.add_service(service("a", None));
        db.add_service(service("b", None));
        db.add_edge(edge("a", Side::Bottom, Side::Top, "b"));
        let layout = ArchLayoutAlgorithm::new().layout(&db).unwrap();
        let a = &layout.nodes[0];
        let b = &layout.nodes[1];
        assert!(a.y + a.height <= b.y, "b should be below a");
    }

    #[test]
    fn test_group_frame_encloses_members() {
        let mut db = ArchDatabase::new();
        db.add_group(Group {
            id: "api".into(),
            icon: Some("cloud".into()),
            title: Some("API".into()),
            parent: None,
        });
        db.add_service(service("a", Some("api")));
        db.add_service(service("b", Some("api")));
        db.add_service(service("outside", None));
        db.add_edge(edge("a", Side::Right, Side::Left, "b"));
        let layout = ArchLayoutAlgorithm::new().layout(&db).unwrap();
        assert_eq!(layout.groups.len(), 1);
        let frame = &layout.groups[0];
        assert_eq!(frame.label, "(cloud) API");
        for node in &layout.nodes[..2] {
            assert!(frame.x < node.x);
            assert!(frame.y < node.y);
            assert!(node.x + node.width < frame.x + frame.width);
            assert!(node.y + node.height < frame.y + frame.height);
        }
    }

    #[test]
    fn test_junction_is_single_cell() {
        let mut db = ArchDatabase::new();
        db.add_service(service("a", None));
        db.add_junction(Junction {
            id: "j".into(),
            parent: None,
        });
        db.add_edge(edge("a", Side::Right, Side::Left, "j"));
        let layout = ArchLayoutAlgorithm::new().layout(&db).unwrap();
        let j = layout.nodes.iter().find(|n| n.id == "j").unwrap();
        assert_eq!(j.kind, NodeKind::Junction);
        assert_eq!((j.width, j.height), (1, 1));
    }

    #[test]
    fn test_empty_diagram_fails() {
        let db = ArchDatabase::new();
        assert!(ArchLayoutAlgorithm::new().layout(&db).is_err());
    }

    #[test]
    fn test_edge_to_unknown_id_skipped() {
        let mut db = ArchDatabase::new();
        db.add_service(service("a", None));
        db.add_edge(edge("a", Side::Right, Side::Left, "ghost"));
        let layout = ArchLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(layout.edges.is_empty());
    }

    #[test]
    fn test_free_cell_near_prefers_target() {
        let occupied = HashMap::new();
        assert_eq!(free_cell_near((3, 4), &occupied), (3, 4));
    }

    #[test]
    fn test_disconnected_components_do_not_overlap() {
        let mut db = ArchDatabase::new();
        for id in ["a", "b", "c"] {
            db.add_service(service(id, None));
        }
        let layout = ArchLayoutAlgorithm::new().layout(&db).unwrap();
        for i in 0..3 {
            for k in (i + 1)..3 {
                let (n1, n2) = (&layout.nodes[i], &layout.nodes[k]);
                let overlap = n1.x < n2.x + n2.width
                    && n2.x < n1.x + n1.width
                    && n1.y < n2.y + n2.height
                    && n2.y < n1.y + n1.height;
                assert!(!overlap, "nodes {} and {} overlap", n1.id, n2.id);
            }
        }
    }
}
