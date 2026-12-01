//! Quadrant chart layout
//!
//! Maps normalized point coordinates onto a fixed-size character grid,
//! positions quadrant labels, and places point name labels while nudging
//! them to avoid collisions.

use tracing::{debug, span, trace, Level};

use super::database::QuadrantDatabase;
use crate::core::AsciiCanvas;

/// Default interior half-width of one quadrant (interior width = 2*hw + 1)
const DEFAULT_HALF_WIDTH: usize = 29;
/// Default interior half-height of one quadrant (interior height = 2*hh + 1)
const DEFAULT_HALF_HEIGHT: usize = 9;

/// A point placed on the interior grid
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedPoint {
    /// Marker column in interior coordinates
    pub px: usize,
    /// Marker row in interior coordinates
    pub py: usize,
    /// Label start column in interior coordinates
    pub label_x: usize,
    /// Label row in interior coordinates
    pub label_y: usize,
    /// Label text
    pub name: String,
}

/// A quadrant label placed on the interior grid (left-aligned start position)
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedLabel {
    pub x: usize,
    pub y: usize,
    pub text: String,
}

/// Result of laying out a quadrant chart
///
/// All coordinates are in *interior* space: `(0, 0)` is the top-left cell
/// inside the border. Interior width is `2 * half_w + 1` and height
/// `2 * half_h + 1`; column `half_w` and row `half_h` carry the center cross.
#[derive(Debug, Clone)]
pub struct QuadrantLayoutResult {
    pub half_w: usize,
    pub half_h: usize,
    pub quadrant_labels: Vec<PlacedLabel>,
    pub points: Vec<PlacedPoint>,
}

impl QuadrantLayoutResult {
    /// Interior width in characters
    pub fn interior_width(&self) -> usize {
        2 * self.half_w + 1
    }

    /// Interior height in characters
    pub fn interior_height(&self) -> usize {
        2 * self.half_h + 1
    }
}

/// Compute the layout for a parsed quadrant chart
pub fn layout(db: &QuadrantDatabase) -> QuadrantLayoutResult {
    let layout_span = span!(Level::INFO, "layout_quadrant", points = db.points.len());
    let _enter = layout_span.enter();

    // Scale the quadrant width to the widest quadrant label
    let widest_label = db
        .quadrant_labels
        .iter()
        .flatten()
        .map(|l| AsciiCanvas::text_cells(l))
        .max()
        .unwrap_or(0);
    let half_w = DEFAULT_HALF_WIDTH.max(widest_label + 4);
    let half_h = DEFAULT_HALF_HEIGHT;
    let width = 2 * half_w + 1;
    let height = 2 * half_h + 1;
    debug!(width, height, "Quadrant plot area sized");

    let mut occupied = vec![vec![false; width]; height];
    let is_line = |x: usize, y: usize| x == half_w || y == half_h;

    // Quadrant label placement: top of the quadrant when points are plotted,
    // vertically centered otherwise (mirrors mermaid behavior).
    let has_points = db.has_points();
    let mut quadrant_labels = Vec::new();
    for (idx, label) in db.quadrant_labels.iter().enumerate() {
        let Some(text) = label else { continue };
        // Quadrant numbering: 1 = TR, 2 = TL, 3 = BL, 4 = BR
        let right = idx == 0 || idx == 3;
        let top = idx == 0 || idx == 1;

        let center_x = if right {
            half_w + 1 + half_w / 2
        } else {
            half_w / 2
        };
        let y = match (top, has_points) {
            (true, true) => 0,
            (true, false) => half_h / 2,
            (false, true) => half_h + 1,
            (false, false) => half_h + 1 + half_h / 2,
        };
        let len = AsciiCanvas::text_cells(text);
        let x = center_x
            .saturating_sub(len / 2)
            .min(width.saturating_sub(len));
        trace!(quadrant = idx + 1, x, y, "Placed quadrant label");
        mark(&mut occupied, x, y, len);
        quadrant_labels.push(PlacedLabel {
            x,
            y,
            text: text.clone(),
        });
    }

    // Map points to grid cells and mark markers as occupied so labels of
    // other points avoid them.
    let mut markers = Vec::new();
    for point in &db.points {
        let px = scale(point.x, width);
        let py = scale(1.0 - point.y, height);
        markers.push((px, py));
        occupied[py][px] = true;
    }

    // Place point labels with collision nudging
    let mut points = Vec::new();
    for (point, &(px, py)) in db.points.iter().zip(&markers) {
        let len = AsciiCanvas::text_cells(&point.name);
        let (label_x, label_y) = place_label(px, py, len, width, height, &occupied, &is_line);
        mark(&mut occupied, label_x, label_y, len);
        trace!(name = %point.name, px, py, label_x, label_y, "Placed point");
        points.push(PlacedPoint {
            px,
            py,
            label_x,
            label_y,
            name: point.name.clone(),
        });
    }

    QuadrantLayoutResult {
        half_w,
        half_h,
        quadrant_labels,
        points,
    }
}

/// Scale a normalized coordinate in [0, 1] to a cell index in [0, size-1]
fn scale(value: f64, size: usize) -> usize {
    let max = (size - 1) as f64;
    ((value.clamp(0.0, 1.0) * max).round() as usize).min(size - 1)
}

/// Mark `len` cells starting at (x, y) as occupied
fn mark(occupied: &mut [Vec<bool>], x: usize, y: usize, len: usize) {
    if y >= occupied.len() {
        return;
    }
    for cell in occupied[y].iter_mut().skip(x).take(len) {
        *cell = true;
    }
}

/// Choose a position for a point label of `len` columns near (px, py).
///
/// Candidates are tried right and left of the marker at increasing vertical
/// offsets. A position free of other labels/markers and off the center-cross
/// lines is preferred; failing that, one merely free of labels/markers; the
/// final fallback sits right of the marker clamped into bounds.
fn place_label(
    px: usize,
    py: usize,
    len: usize,
    width: usize,
    height: usize,
    occupied: &[Vec<bool>],
    is_line: &dyn Fn(usize, usize) -> bool,
) -> (usize, usize) {
    let px = px as isize;
    let py = py as isize;
    let len_i = len as isize;

    let mut candidates: Vec<(isize, isize)> = Vec::new();
    for dy in [0isize, -1, 1, -2, 2, -3, 3] {
        // Right of the marker (one space gap), then left of it
        candidates.push((px + 2, py + dy));
        candidates.push((px - 1 - len_i, py + dy));
    }

    let valid = |&(x, y): &(isize, isize)| {
        x >= 0 && y >= 0 && (y as usize) < height && (x as usize) + len <= width
    };
    let free = |x: usize, y: usize, check_lines: bool| {
        (x..x + len).all(|cx| !occupied[y][cx] && (!check_lines || !is_line(cx, y)))
    };

    // Pass 1: fully free and off the grid lines
    if let Some(&(x, y)) = candidates
        .iter()
        .filter(|c| valid(c))
        .find(|&&(x, y)| free(x as usize, y as usize, true))
    {
        return (x as usize, y as usize);
    }
    // Pass 2: free of other labels/markers (may cross grid lines)
    if let Some(&(x, y)) = candidates
        .iter()
        .filter(|c| valid(c))
        .find(|&&(x, y)| free(x as usize, y as usize, false))
    {
        return (x as usize, y as usize);
    }
    // Fallback: right of the marker, clamped into the interior
    let x = (px + 2).max(0) as usize;
    let x = x.min(width.saturating_sub(len));
    (x, py.max(0) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::quadrant::database::QuadrantPoint;

    fn db_with_points(points: &[(&str, f64, f64)]) -> QuadrantDatabase {
        let mut db = QuadrantDatabase::new();
        for (name, x, y) in points {
            db.points.push(QuadrantPoint {
                name: name.to_string(),
                x: *x,
                y: *y,
            });
        }
        db
    }

    #[test]
    fn test_default_size() {
        let result = layout(&QuadrantDatabase::new());
        assert_eq!(result.interior_width(), 59);
        assert_eq!(result.interior_height(), 19);
    }

    #[test]
    fn test_scales_to_wide_quadrant_label() {
        let mut db = QuadrantDatabase::new();
        db.quadrant_labels[0] = Some("An exceptionally long quadrant label indeed".to_string());
        let result = layout(&db);
        assert!(result.half_w >= 43 + 4);
    }

    #[test]
    fn test_point_mapping_corners() {
        let db = db_with_points(&[("BL", 0.0, 0.0), ("TR", 1.0, 1.0)]);
        let result = layout(&db);
        let bl = &result.points[0];
        let tr = &result.points[1];
        assert_eq!((bl.px, bl.py), (0, result.interior_height() - 1));
        assert_eq!((tr.px, tr.py), (result.interior_width() - 1, 0));
    }

    #[test]
    fn test_center_point_on_cross() {
        let db = db_with_points(&[("C", 0.5, 0.5)]);
        let result = layout(&db);
        assert_eq!(result.points[0].px, result.half_w);
        assert_eq!(result.points[0].py, result.half_h);
    }

    #[test]
    fn test_colliding_labels_get_distinct_positions() {
        let db = db_with_points(&[("Alpha", 0.3, 0.6), ("Beta", 0.3, 0.6)]);
        let result = layout(&db);
        let a = &result.points[0];
        let b = &result.points[1];
        assert_ne!((a.label_x, a.label_y), (b.label_x, b.label_y));
    }

    #[test]
    fn test_quadrant_label_positions_with_points() {
        let mut db = db_with_points(&[("P", 0.5, 0.5)]);
        db.quadrant_labels = [
            Some("One".to_string()),
            Some("Two".to_string()),
            Some("Three".to_string()),
            Some("Four".to_string()),
        ];
        let result = layout(&db);
        assert_eq!(result.quadrant_labels.len(), 4);
        // With points, top quadrant labels sit on row 0, bottom on half_h + 1
        let one = &result.quadrant_labels[0];
        let three = &result.quadrant_labels[2];
        assert_eq!(one.y, 0);
        assert!(one.x > result.half_w);
        assert_eq!(three.y, result.half_h + 1);
        assert!(three.x < result.half_w);
    }

    #[test]
    fn test_quadrant_labels_centered_without_points() {
        let mut db = QuadrantDatabase::new();
        db.quadrant_labels[0] = Some("One".to_string());
        let result = layout(&db);
        let one = &result.quadrant_labels[0];
        assert_eq!(one.y, result.half_h / 2);
    }
}
