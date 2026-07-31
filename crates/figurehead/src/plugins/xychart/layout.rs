//! Layout math for xychart rendering
//!
//! Maps data values into character-cell coordinates and computes the
//! geometry (slot widths, tick rows, label gutters) for the vertical chart.

use super::database::{format_number, SeriesKind, XyChartDatabase};
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

/// Width in characters of one bar column
pub const BAR_WIDTH: usize = 2;
/// Rows in the vertical plot area (extent of 12 divides evenly into
/// `TICK_COUNT - 1` segments, so tick values land on round fractions)
pub const PLOT_HEIGHT: usize = 13;
/// Category labels are truncated beyond this width
pub const MAX_LABEL_WIDTH: usize = 12;
/// Number of y-axis ticks (including both extremes)
pub const TICK_COUNT: usize = 5;
/// Columns in the horizontal plot area
pub const HORIZONTAL_PLOT_WIDTH: usize = 40;

/// Linear value-to-cell scale over a numeric range
#[derive(Debug, Clone, Copy)]
pub struct ValueScale {
    pub min: f64,
    pub max: f64,
}

impl ValueScale {
    pub fn new(min: f64, max: f64) -> Self {
        Self { min, max }
    }

    /// Fraction of the range for `v`, clamped to 0.0..=1.0
    pub fn frac(&self, v: f64) -> f64 {
        let span = self.max - self.min;
        if span.abs() < f64::EPSILON {
            return 0.0;
        }
        ((v - self.min) / span).clamp(0.0, 1.0)
    }

    /// Grid row for `v` (row 0 is the top) in a plot of `height` rows
    pub fn row(&self, v: f64, height: usize) -> usize {
        let extent = height.saturating_sub(1);
        extent - (self.frac(v) * extent as f64).round() as usize
    }

    /// Grid column for `v` in a plot of `width` columns (0..=width)
    pub fn col(&self, v: f64, width: usize) -> usize {
        (self.frac(v) * width as f64).round() as usize
    }

    /// Value at a given row of a plot with `height` rows
    pub fn value_at_row(&self, row: usize, height: usize) -> f64 {
        let extent = height.saturating_sub(1).max(1);
        self.max - (self.max - self.min) * row as f64 / extent as f64
    }
}

/// Evenly distributed tick rows for a plot of `height` rows
pub fn tick_rows(height: usize, count: usize) -> Vec<usize> {
    let count = count.min(height).max(2);
    let extent = height.saturating_sub(1);
    (0..count)
        .map(|i| (i as f64 * extent as f64 / (count - 1) as f64).round() as usize)
        .collect()
}

/// Geometry of the vertical chart
#[derive(Debug, Clone)]
pub struct VerticalGeometry {
    /// Number of x positions
    pub n: usize,
    /// Plot height in rows
    pub height: usize,
    /// Width of one category slot
    pub slot: usize,
    /// Total width of the grouped bars inside a slot (0 when no bars)
    pub bar_area: usize,
    /// Width of the y tick label gutter
    pub y_label_width: usize,
    /// (row, label) pairs for y-axis ticks
    pub ticks: Vec<(usize, String)>,
    /// Value scale for the y axis
    pub scale: ValueScale,
}

impl VerticalGeometry {
    /// Leftmost column of the plot area within the full output line
    pub fn plot_start(&self) -> usize {
        self.y_label_width + 2
    }

    /// Total output width (gutter + axis + plot)
    pub fn total_width(&self) -> usize {
        self.plot_start() + self.n * self.slot
    }

    /// Center column (within the plot) of slot `i`
    pub fn slot_center(&self, i: usize) -> usize {
        i * self.slot + self.slot / 2
    }

    /// First column (within the plot) of the bar group in slot `i`
    pub fn bar_start(&self, i: usize) -> usize {
        i * self.slot + (self.slot - self.bar_area) / 2
    }
}

/// Compute the vertical chart geometry from the parsed chart
pub fn vertical_geometry(db: &XyChartDatabase) -> VerticalGeometry {
    let layout_span = span!(Level::INFO, "layout_xychart");
    let _enter = layout_span.enter();

    let n = db.point_count().max(1);
    let height = PLOT_HEIGHT;
    let (min, max) = db.y_range();
    let scale = ValueScale::new(min, max);

    let bar_count = db
        .series
        .iter()
        .filter(|s| s.kind == SeriesKind::Bar)
        .count();
    let bar_area = bar_count * BAR_WIDTH;

    let label_max = db
        .categories()
        .iter()
        .map(|c| UnicodeWidthStr::width(c.as_str()).min(MAX_LABEL_WIDTH))
        .max()
        .unwrap_or(1);
    let slot = bar_area.max(label_max).max(1) + 2;

    let ticks: Vec<(usize, String)> = tick_rows(height, TICK_COUNT)
        .into_iter()
        .map(|row| (row, format_number(scale.value_at_row(row, height))))
        .collect();
    let y_label_width = ticks
        .iter()
        .map(|(_, l)| UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(1);

    let geometry = VerticalGeometry {
        n,
        height,
        slot,
        bar_area,
        y_label_width,
        ticks,
        scale,
    };
    debug!(
        n,
        slot,
        total_width = geometry.total_width(),
        "Computed vertical geometry"
    );
    geometry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::xychart::database::Series;

    #[test]
    fn scale_maps_extremes() {
        let s = ValueScale::new(0.0, 10.0);
        assert_eq!(s.row(0.0, 12), 11);
        assert_eq!(s.row(10.0, 12), 0);
        assert_eq!(s.col(10.0, 40), 40);
        assert_eq!(s.col(0.0, 40), 0);
    }

    #[test]
    fn scale_clamps_out_of_range() {
        let s = ValueScale::new(0.0, 10.0);
        assert_eq!(s.row(-5.0, 12), 11);
        assert_eq!(s.row(50.0, 12), 0);
    }

    #[test]
    fn tick_rows_include_extremes() {
        let rows = tick_rows(12, 5);
        assert_eq!(rows.first(), Some(&0));
        assert_eq!(rows.last(), Some(&11));
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn geometry_slots_fit_bars_and_labels() {
        let db = XyChartDatabase {
            series: vec![
                Series {
                    kind: SeriesKind::Bar,
                    name: None,
                    values: vec![1.0, 2.0],
                },
                Series {
                    kind: SeriesKind::Bar,
                    name: None,
                    values: vec![3.0, 4.0],
                },
            ],
            ..Default::default()
        };
        let g = vertical_geometry(&db);
        assert_eq!(g.bar_area, 4);
        assert!(g.slot >= g.bar_area + 2);
        assert!(g.bar_start(0) + g.bar_area <= g.slot);
    }
}
