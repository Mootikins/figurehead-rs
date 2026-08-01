//! Treemap layout: recursive slice-and-dice tiling in character cells
//!
//! The forest is tiled into a fixed-width (~78 column) box whose height
//! scales with the tree shape (clamped to 24 rows). Split direction
//! alternates by depth: root nodes are placed side by side (columns), their
//! children are stacked (rows), and so on. Each region gets an integer
//! extent proportional to its subtree value, with a minimum size; children
//! that cannot fit are merged into a single ellipsis region and reported in
//! a legend below the diagram.

use super::database::TreemapDatabase;
use tracing::{debug, span, trace, Level};
use unicode_width::UnicodeWidthStr;

/// Total diagram width in character cells
pub const WIDTH: usize = 78;
/// Maximum diagram height in rows
pub const MAX_HEIGHT: usize = 24;
/// Minimum diagram height in rows
pub const MIN_HEIGHT: usize = 8;
/// Minimum width of a tiled cell (border + a few characters)
const MIN_CELL_W: usize = 8;
/// Minimum height of a tiled cell (border + one text row)
const MIN_CELL_H: usize = 3;

/// A rectangle in canvas coordinates
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// What a region represents
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    /// A section (its children tile its interior)
    Section,
    /// A leaf with a value
    Leaf,
    /// A merged group of regions too small to draw individually
    Merged,
}

/// One rectangular region of the treemap
#[derive(Debug, Clone)]
pub struct Region {
    /// Position and size on the canvas
    pub rect: Rect,
    /// Display name (empty for merged regions)
    pub label: String,
    /// Value to display (effective subtree value for sections)
    pub value: Option<f64>,
    /// Region kind
    pub kind: RegionKind,
    /// Whether the leaf's value is displayed inside the cell
    pub show_value: bool,
}

/// Computed treemap layout
#[derive(Debug)]
pub struct TreemapLayout {
    /// Canvas width
    pub width: usize,
    /// Canvas height
    pub height: usize,
    /// Regions in draw order (parents before children)
    pub regions: Vec<Region>,
    /// `(name, value)` pairs for leaves whose value (or name) could not be
    /// displayed inside the diagram
    pub legend: Vec<(String, f64)>,
}

/// Split direction for a sibling group
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    /// Side-by-side columns (split the width)
    Horizontal,
    /// Stacked rows (split the height)
    Vertical,
}

impl Direction {
    fn at_depth(depth: usize) -> Self {
        if depth % 2 == 0 {
            Direction::Horizontal
        } else {
            Direction::Vertical
        }
    }
}

/// Compute the layout for a treemap forest
pub fn compute(db: &TreemapDatabase) -> TreemapLayout {
    let layout_span = span!(
        Level::INFO,
        "layout_treemap",
        node_count = db.nodes().len(),
        leaf_count = db.leaf_count()
    );
    let _enter = layout_span.enter();

    let needed = db
        .roots()
        .iter()
        .map(|&r| needed_height(db, r, 0))
        .max()
        .unwrap_or(MIN_HEIGHT);
    let height = needed.clamp(MIN_HEIGHT, MAX_HEIGHT);

    let mut layout = TreemapLayout {
        width: WIDTH,
        height,
        regions: Vec::new(),
        legend: Vec::new(),
    };
    layout_children(
        db,
        db.roots(),
        Rect {
            x: 0,
            y: 0,
            w: WIDTH,
            h: height,
        },
        0,
        &mut layout,
    );
    debug!(
        width = layout.width,
        height = layout.height,
        region_count = layout.regions.len(),
        legend_entries = layout.legend.len(),
        "Treemap layout completed"
    );
    layout
}

/// Ideal height (rows) for a subtree, used to size the canvas before clamping
fn needed_height(db: &TreemapDatabase, index: usize, depth: usize) -> usize {
    let node = db.node(index);
    if node.children.is_empty() {
        return 4; // border (2) + name + value
    }
    let child_heights = node
        .children
        .iter()
        .map(|&c| needed_height(db, c, depth + 1));
    let inner = match Direction::at_depth(depth + 1) {
        Direction::Vertical => child_heights.sum::<usize>(),
        Direction::Horizontal => child_heights.max().unwrap_or(0),
    };
    inner + 2
}

/// Tile a sibling group into `rect`, splitting along the direction for `depth`
fn layout_children(
    db: &TreemapDatabase,
    children: &[usize],
    rect: Rect,
    depth: usize,
    layout: &mut TreemapLayout,
) {
    if children.is_empty() || rect.w == 0 || rect.h == 0 {
        return;
    }
    let dir = Direction::at_depth(depth);
    let (extent, min) = match dir {
        Direction::Horizontal => (rect.w, MIN_CELL_W),
        Direction::Vertical => (rect.h, MIN_CELL_H),
    };

    // Weights: effective values, falling back to equal weights when all zero.
    let raw: Vec<f64> = children.iter().map(|&c| db.effective_value(c)).collect();
    let all_zero = raw.iter().all(|&v| v <= 0.0);
    let weight = |i: usize| -> f64 {
        if all_zero {
            1.0
        } else {
            raw[i].max(0.0)
        }
    };

    // Decide which children are placed and which are merged into "…".
    let mut placed: Vec<usize> = (0..children.len()).collect();
    let mut merged: Vec<usize> = Vec::new();
    loop {
        let slots = placed.len() + usize::from(!merged.is_empty());
        if slots * min <= extent || placed.is_empty() {
            break;
        }
        // Merge the smallest-weight placed child.
        let (pos, _) = placed
            .iter()
            .enumerate()
            .min_by(|a, b| weight(*a.1).total_cmp(&weight(*b.1)))
            .expect("placed is non-empty");
        merged.push(placed.remove(pos));
    }

    if placed.is_empty() {
        // Nothing fits: the whole rect becomes one merged region.
        push_merged(db, children, rect, layout);
        return;
    }

    // Build slot list: placed children in source order, merged cell last.
    let merged_weight: f64 = merged.iter().map(|&i| weight(i)).sum();
    let mut weights: Vec<f64> = placed.iter().map(|&i| weight(i)).collect();
    if !merged.is_empty() {
        weights.push(merged_weight);
    }
    let sizes = allocate(extent, &weights, min);

    let mut offset = 0usize;
    for (slot, size) in sizes.iter().enumerate() {
        let sub = match dir {
            Direction::Horizontal => Rect {
                x: rect.x + offset,
                y: rect.y,
                w: *size,
                h: rect.h,
            },
            Direction::Vertical => Rect {
                x: rect.x,
                y: rect.y + offset,
                w: rect.w,
                h: *size,
            },
        };
        offset += size;
        if slot >= placed.len() {
            let merged_children: Vec<usize> = merged.iter().map(|&i| children[i]).collect();
            push_merged(db, &merged_children, sub, layout);
            continue;
        }
        layout_node(db, children[placed[slot]], sub, depth, layout);
    }
}

/// Place one node into its allocated rect
fn layout_node(
    db: &TreemapDatabase,
    index: usize,
    rect: Rect,
    depth: usize,
    layout: &mut TreemapLayout,
) {
    let node = db.node(index);
    let value = db.effective_value(index);
    trace!(
        node_name = %node.name,
        node_value = value,
        rect = ?rect,
        "Placing treemap node"
    );

    if node.children.is_empty() {
        // Leaf cell: name on one row, value on the next when there is room.
        let interior_w = rect.w.saturating_sub(2);
        let value_text = format_value(value);
        let show_value = rect.h >= 4 && value_text.width() <= interior_w;
        let name_fits = node.name.width() <= interior_w && rect.h >= 3;
        if !show_value || !name_fits {
            layout.legend.push((node.name.clone(), value));
        }
        layout.regions.push(Region {
            rect,
            label: node.name.clone(),
            value: Some(value),
            kind: RegionKind::Leaf,
            show_value,
        });
        return;
    }

    // Section: bordered frame with children tiled in the interior.
    layout.regions.push(Region {
        rect,
        label: node.name.clone(),
        value: Some(value),
        kind: RegionKind::Section,
        show_value: false,
    });
    if rect.w < MIN_CELL_W.min(4) + 2 || rect.h < MIN_CELL_H + 2 {
        // Interior too small to tile: report children in the legend.
        collect_leaves(db, index, &mut layout.legend);
        return;
    }
    let interior = Rect {
        x: rect.x + 1,
        y: rect.y + 1,
        w: rect.w - 2,
        h: rect.h - 2,
    };
    let children = node.children.clone();
    layout_children(db, &children, interior, depth + 1, layout);
}

/// Push a merged "…" region and record its leaves in the legend
fn push_merged(db: &TreemapDatabase, children: &[usize], rect: Rect, layout: &mut TreemapLayout) {
    for &child in children {
        collect_leaves(db, child, &mut layout.legend);
    }
    layout.regions.push(Region {
        rect,
        label: String::new(),
        value: None,
        kind: RegionKind::Merged,
        show_value: false,
    });
}

/// Collect all leaf `(name, value)` pairs under a node
fn collect_leaves(db: &TreemapDatabase, index: usize, out: &mut Vec<(String, f64)>) {
    let node = db.node(index);
    if node.children.is_empty() {
        out.push((node.name.clone(), db.effective_value(index)));
    } else {
        for &child in &node.children {
            collect_leaves(db, child, out);
        }
    }
}

/// Split `extent` into integer sizes proportional to `weights`, each at
/// least `min`, summing exactly to `extent`. Caller guarantees
/// `weights.len() * min <= extent` and `weights` is non-empty.
fn allocate(extent: usize, weights: &[f64], min: usize) -> Vec<usize> {
    let n = weights.len();
    debug_assert!(n * min <= extent);
    let spare = extent - n * min;
    let total: f64 = weights.iter().sum();
    if total <= 0.0 || spare == 0 {
        // Distribute spare evenly.
        let mut sizes = vec![min; n];
        for (i, size) in sizes.iter_mut().enumerate() {
            *size += spare / n + usize::from(i < spare % n);
        }
        return sizes;
    }
    // Largest-remainder allocation of the spare.
    let ideal: Vec<f64> = weights.iter().map(|w| spare as f64 * w / total).collect();
    let mut sizes: Vec<usize> = ideal.iter().map(|f| min + f.floor() as usize).collect();
    let mut assigned: usize = sizes.iter().sum();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let fa = ideal[a] - ideal[a].floor();
        let fb = ideal[b] - ideal[b].floor();
        fb.total_cmp(&fa)
    });
    let mut i = 0;
    while assigned < extent {
        sizes[order[i % n]] += 1;
        assigned += 1;
        i += 1;
    }
    sizes
}

/// Format a value with mermaid's default `,` format: thousands separators
/// for integers, plain formatting otherwise.
pub fn format_value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        let negative = value < 0.0;
        let digits = format!("{}", value.abs() as u64);
        let mut grouped = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(c);
        }
        if negative {
            format!("-{grouped}")
        } else {
            grouped
        }
    } else {
        format!("{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::treemap::parser::TreemapParser;

    fn layout_of(input: &str) -> TreemapLayout {
        let parsed = TreemapParser::new().parse(input).unwrap();
        let db = TreemapDatabase::from_rows(&parsed.rows).unwrap();
        compute(&db)
    }

    #[test]
    fn allocate_sums_to_extent() {
        let sizes = allocate(78, &[10.0, 20.0, 15.0, 25.0], 8);
        assert_eq!(sizes.iter().sum::<usize>(), 78);
        assert!(sizes.iter().all(|&s| s >= 8));
    }

    #[test]
    fn allocate_is_proportional() {
        let sizes = allocate(60, &[10.0, 30.0], 3);
        assert!(sizes[1] > sizes[0]);
        assert_eq!(sizes.iter().sum::<usize>(), 60);
    }

    #[test]
    fn allocate_zero_weights_splits_evenly() {
        let sizes = allocate(20, &[0.0, 0.0], 3);
        assert_eq!(sizes, vec![10, 10]);
    }

    #[test]
    fn two_sections_side_by_side() {
        let layout = layout_of(
            "treemap-beta\n\"A\"\n    \"A1\": 10\n    \"A2\": 20\n\"B\"\n    \"B1\": 15\n    \"B2\": 25\n",
        );
        assert_eq!(layout.width, WIDTH);
        let sections: Vec<&Region> = layout
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Section)
            .collect();
        assert_eq!(sections.len(), 2);
        // Side by side: same y, different x.
        assert_eq!(sections[0].rect.y, sections[1].rect.y);
        assert_ne!(sections[0].rect.x, sections[1].rect.x);
        // B (40) should be wider than A (30).
        let a = sections.iter().find(|r| r.label == "A").unwrap();
        let b = sections.iter().find(|r| r.label == "B").unwrap();
        assert!(b.rect.w > a.rect.w);
    }

    #[test]
    fn leaves_stack_inside_section() {
        let layout = layout_of("treemap-beta\n\"A\"\n    \"A1\": 10\n    \"A2\": 20\n");
        let leaves: Vec<&Region> = layout
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Leaf)
            .collect();
        assert_eq!(leaves.len(), 2);
        assert_eq!(leaves[0].rect.x, leaves[1].rect.x);
        assert_ne!(leaves[0].rect.y, leaves[1].rect.y);
    }

    #[test]
    fn height_is_clamped() {
        let mut input = String::from("treemap-beta\n\"S\"\n");
        for i in 0..30 {
            input.push_str(&format!("    \"Leaf {i}\": {}\n", i + 1));
        }
        let layout = layout_of(&input);
        assert!(layout.height <= MAX_HEIGHT);
        // With 30 leaves in 24 rows, some must be merged into a legend.
        assert!(!layout.legend.is_empty());
        assert!(layout.regions.iter().any(|r| r.kind == RegionKind::Merged));
    }

    #[test]
    fn regions_stay_inside_canvas() {
        let mut input = String::from("treemap-beta\n");
        for s in 0..5 {
            input.push_str(&format!("\"Section {s}\"\n"));
            for l in 0..4 {
                input.push_str(&format!("    \"Leaf {s}.{l}\": {}\n", (s + 1) * (l + 2)));
            }
        }
        let layout = layout_of(&input);
        for region in &layout.regions {
            assert!(region.rect.x + region.rect.w <= layout.width, "{region:?}");
            assert!(region.rect.y + region.rect.h <= layout.height, "{region:?}");
        }
    }

    #[test]
    fn format_value_groups_thousands() {
        assert_eq!(format_value(700000.0), "700,000");
        assert_eq!(format_value(50.0), "50");
        assert_eq!(format_value(0.35), "0.35");
        assert_eq!(format_value(1234567.0), "1,234,567");
    }
}
