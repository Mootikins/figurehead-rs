//! Block diagram layout
//!
//! CSS-grid-like placement: each composite lays its children into a fixed
//! cell grid controlled by `columns` (auto = one row), honoring per-block
//! column spans. Column widths grow to fit their widest occupant; blocks are
//! stretched to fill their cell so rows form a tidy grid, mirroring the look
//! of mermaid's renderer.

use super::database::{BlockDiagram, BlockShape};
use crate::core::{text_cells, wrap_label};
use std::collections::HashMap;
use tracing::{debug, span, trace, Level};

/// Horizontal gap between grid cells
const H_GAP: usize = 2;
/// Vertical gap between grid rows
const V_GAP: usize = 1;
/// Maximum label width before wrapping
const MAX_LABEL_WIDTH: usize = 26;
/// Minimum width of an empty grid cell
const MIN_CELL_WIDTH: usize = 5;
/// Minimum height of a grid row
const MIN_ROW_HEIGHT: usize = 3;

/// A block with its absolute canvas rectangle
#[derive(Debug, Clone)]
pub struct PlacedBlock {
    /// Index into [`BlockDiagram::blocks`]
    pub idx: usize,
    /// Left column on the canvas
    pub x: usize,
    /// Top row on the canvas
    pub y: usize,
    /// Width in character cells
    pub w: usize,
    /// Height in character rows
    pub h: usize,
}

/// Layout result: placed blocks (parents before children) and total size
#[derive(Debug, Clone, Default)]
pub struct BlockLayout {
    /// Placed blocks in draw order
    pub placed: Vec<PlacedBlock>,
    /// Canvas rectangle per block id (x, y, w, h)
    pub rect_by_id: HashMap<String, (usize, usize, usize, usize)>,
    /// Total canvas width
    pub width: usize,
    /// Total canvas height
    pub height: usize,
}

/// Grid layout engine for block diagrams
pub struct BlockLayoutEngine;

impl BlockLayoutEngine {
    /// Create a new layout engine
    pub fn new() -> Self {
        Self
    }

    /// Compute absolute positions for every block
    pub fn layout(&self, diagram: &BlockDiagram) -> BlockLayout {
        let layout_span = span!(Level::INFO, "layout_block", blocks = diagram.blocks.len());
        let _enter = layout_span.enter();

        let mut sizes = vec![None; diagram.blocks.len()];
        let (w, h) = natural_size(diagram, diagram.root(), &mut sizes);

        let mut out = BlockLayout {
            width: w,
            height: h,
            ..Default::default()
        };
        place(diagram, diagram.root(), 0, 0, w, h, &sizes, &mut out);
        debug!(width = out.width, height = out.height, "Block layout done");
        out
    }
}

impl Default for BlockLayoutEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Grid geometry of a composite's children
struct Grid {
    /// One entry per child: (child arena index, column, row, span)
    cells: Vec<(usize, usize, usize, usize)>,
    /// Width of each grid column
    col_widths: Vec<usize>,
    /// Height of each grid row
    row_heights: Vec<usize>,
}

impl Grid {
    fn inner_width(&self) -> usize {
        let n = self.col_widths.len();
        self.col_widths.iter().sum::<usize>() + H_GAP * n.saturating_sub(1)
    }

    fn inner_height(&self) -> usize {
        let n = self.row_heights.len();
        self.row_heights.iter().sum::<usize>() + V_GAP * n.saturating_sub(1)
    }
}

/// Compute cell assignments and per-column/row sizes for a composite
fn build_grid(diagram: &BlockDiagram, idx: usize, sizes: &mut Vec<Option<(usize, usize)>>) -> Grid {
    let block = &diagram.blocks[idx];
    let children = &block.children;

    // Auto columns: everything on a single row
    let total_span: usize = children
        .iter()
        .map(|&c| diagram.blocks[c].width_in_columns.max(1))
        .sum();
    let columns = block.columns.unwrap_or(total_span.max(1));

    let mut cells = Vec::with_capacity(children.len());
    let mut pos = 0usize;
    let mut max_col = 0usize;
    let mut max_row = 0usize;
    for &child in children {
        let want = diagram.blocks[child].width_in_columns.max(1);
        let px = pos % columns;
        let py = pos / columns;
        // Clamp span to the columns remaining in this row (mermaid behavior)
        let span = want.min(columns - px).max(1);
        cells.push((child, px, py, span));
        max_col = max_col.max(px + span);
        max_row = max_row.max(py + 1);
        pos += span;
    }

    let mut col_widths = vec![MIN_CELL_WIDTH; max_col.max(1)];
    let mut row_heights = vec![MIN_ROW_HEIGHT; max_row.max(1)];

    // Single-span children set base column widths; all children set row heights
    for &(child, px, py, span) in &cells {
        let (w, h) = natural_size(diagram, child, sizes);
        row_heights[py] = row_heights[py].max(h);
        if span == 1 {
            col_widths[px] = col_widths[px].max(w);
        }
    }
    // Spanning children widen their columns if still too narrow
    for &(child, px, _, span) in &cells {
        if span <= 1 {
            continue;
        }
        let (w, _) = natural_size(diagram, child, sizes);
        let have: usize = col_widths[px..px + span].iter().sum::<usize>() + H_GAP * (span - 1);
        if w > have {
            let deficit = w - have;
            let per = deficit / span;
            let extra = deficit % span;
            for (i, cw) in col_widths[px..px + span].iter_mut().enumerate() {
                *cw += per + usize::from(i < extra);
            }
        }
    }

    Grid {
        cells,
        col_widths,
        row_heights,
    }
}

/// Natural (minimum) size of a block, memoized
fn natural_size(
    diagram: &BlockDiagram,
    idx: usize,
    sizes: &mut Vec<Option<(usize, usize)>>,
) -> (usize, usize) {
    if let Some(s) = sizes[idx] {
        return s;
    }
    let block = &diagram.blocks[idx];
    let size = match &block.shape {
        BlockShape::Composite => {
            let grid = build_grid(diagram, idx, sizes);
            let label_w = text_cells(block.label.as_str());
            let mut w = grid.inner_width() + 4; // border + padding
            if label_w > 0 {
                w = w.max(label_w + 6);
            }
            let h = grid.inner_height() + 2;
            (w, h)
        }
        BlockShape::Space => (MIN_CELL_WIDTH, MIN_ROW_HEIGHT),
        BlockShape::BlockArrow(_) => {
            let label = block.label.trim();
            let lw = text_cells(label);
            ((lw + 8).max(9), MIN_ROW_HEIGHT)
        }
        shape => {
            let lines = wrap_label(&block.label, MAX_LABEL_WIDTH);
            let text_w = lines
                .iter()
                .map(|l| text_cells(l.as_str()))
                .max()
                .unwrap_or(0);
            let text_h = lines.len().max(1);
            let extra_w = match shape {
                BlockShape::DoubleCircle | BlockShape::Subroutine => 2,
                BlockShape::Diamond | BlockShape::Hexagon => 2,
                _ => 0,
            };
            let extra_h = usize::from(matches!(shape, BlockShape::Cylinder));
            (text_w + 4 + extra_w, text_h + 2 + extra_h)
        }
    };
    trace!(id = %block.id, w = size.0, h = size.1, "Natural size");
    sizes[idx] = Some(size);
    size
}

/// Recursively place a block and its children into absolute coordinates
#[allow(clippy::too_many_arguments)]
fn place(
    diagram: &BlockDiagram,
    idx: usize,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    sizes: &[Option<(usize, usize)>],
    out: &mut BlockLayout,
) {
    let block = &diagram.blocks[idx];
    out.placed.push(PlacedBlock { idx, x, y, w, h });
    out.rect_by_id.insert(block.id.clone(), (x, y, w, h));
    out.width = out.width.max(x + w);
    out.height = out.height.max(y + h);

    if block.shape != BlockShape::Composite {
        return;
    }

    // Rebuild the grid (memoized child sizes make this cheap)
    let mut memo: Vec<Option<(usize, usize)>> = sizes.to_vec();
    let mut grid = build_grid(diagram, idx, &mut memo);

    // Interior origin: root has no border, nested composites do
    let is_root = idx == diagram.root();
    let (ox, oy, avail_w) = if is_root {
        (x, y, w)
    } else {
        (x + 2, y + 1, w.saturating_sub(4))
    };

    // Stretch columns evenly to fill any extra width from cell stretching
    let inner = grid.inner_width();
    if avail_w > inner && !grid.col_widths.is_empty() {
        let extra = avail_w - inner;
        let n = grid.col_widths.len();
        for (i, cw) in grid.col_widths.iter_mut().enumerate() {
            *cw += extra / n + usize::from(i < extra % n);
        }
    }

    let col_offsets: Vec<usize> = grid
        .col_widths
        .iter()
        .scan(0usize, |acc, &cw| {
            let off = *acc;
            *acc += cw + H_GAP;
            Some(off)
        })
        .collect();
    let row_offsets: Vec<usize> = grid
        .row_heights
        .iter()
        .scan(0usize, |acc, &rh| {
            let off = *acc;
            *acc += rh + V_GAP;
            Some(off)
        })
        .collect();

    for &(child, px, py, span) in &grid.cells {
        let cx = ox + col_offsets[px];
        let cw = grid.col_widths[px..px + span].iter().sum::<usize>() + H_GAP * (span - 1);
        let cy = oy + row_offsets[py];
        let ch = grid.row_heights[py];
        place(diagram, child, cx, cy, cw, ch, sizes, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::block::parser::BlockParser;

    fn layout(input: &str) -> (BlockDiagram, BlockLayout) {
        let d = BlockParser::new()
            .parse(input, &mut crate::core::Diagnostics::default())
            .unwrap();
        let l = BlockLayoutEngine::new().layout(&d);
        (d, l)
    }

    #[test]
    fn single_row_layout() {
        let (_, l) = layout("block\n  a b c\n");
        // Three blocks side by side after the root
        let rects: Vec<_> = ["a", "b", "c"].iter().map(|id| l.rect_by_id[*id]).collect();
        assert_eq!(rects[0].1, rects[1].1);
        assert!(rects[0].0 < rects[1].0 && rects[1].0 < rects[2].0);
    }

    #[test]
    fn columns_wrap_to_next_row() {
        let (_, l) = layout("block\n  columns 3\n  a b c d\n");
        let a = l.rect_by_id["a"];
        let d = l.rect_by_id["d"];
        assert_eq!(a.0, d.0, "d wraps into column 0");
        assert!(d.1 > a.1, "d is on the second row");
    }

    #[test]
    fn span_covers_multiple_columns() {
        let (_, l) = layout("block\n  columns 3\n  a:3\n  b c d\n");
        let a = l.rect_by_id["a"];
        let b = l.rect_by_id["b"];
        let d = l.rect_by_id["d"];
        // a spans all three columns: at least as wide as b..d combined
        assert!(a.0 + a.2 >= d.0 + d.2);
        assert_eq!(a.0, b.0);
    }

    #[test]
    fn composite_contains_children() {
        let (_, l) = layout("block\n  block:ID\n    A\n    B\n  end\n");
        let id = l.rect_by_id["ID"];
        let a = l.rect_by_id["A"];
        assert!(a.0 > id.0 && a.1 > id.1);
        assert!(a.0 + a.2 < id.0 + id.2);
    }

    #[test]
    fn column_width_fits_widest_occupant() {
        let (_, l) = layout("block\n  columns 1\n  short\n  longer_label_here\n");
        let a = l.rect_by_id["short"];
        let b = l.rect_by_id["longer_label_here"];
        assert_eq!(a.2, b.2, "cells in a column share their width");
        assert!(b.2 >= "longer_label_here".len() + 4);
    }
}
