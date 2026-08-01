//! Data model for quadrant charts
//!
//! Holds the parsed content of a `quadrantChart` diagram: title, axis labels,
//! quadrant labels, and data points.

/// A single data point plotted on the quadrant chart
///
/// Coordinates are normalized: both `x` and `y` are in `[0, 1]`, with the
/// origin at the bottom-left of the chart (mermaid convention).
#[derive(Debug, Clone, PartialEq)]
pub struct QuadrantPoint {
    /// Display name printed next to the point marker
    pub name: String,
    /// Horizontal position in `[0, 1]` (0 = left, 1 = right)
    pub x: f64,
    /// Vertical position in `[0, 1]` (0 = bottom, 1 = top)
    pub y: f64,
}

/// Parsed contents of a quadrant chart
///
/// Quadrant labels follow mermaid numbering:
/// 1 = top-right, 2 = top-left, 3 = bottom-left, 4 = bottom-right
/// (stored at indices 0..=3).
#[derive(Debug, Clone, Default)]
pub struct QuadrantDatabase {
    /// Chart title (rendered above the plot)
    pub title: Option<String>,
    /// Left x-axis text
    pub x_left: Option<String>,
    /// Right x-axis text
    pub x_right: Option<String>,
    /// Bottom y-axis text
    pub y_bottom: Option<String>,
    /// Top y-axis text
    pub y_top: Option<String>,
    /// Labels for quadrants 1..=4 (indices 0..=3)
    pub quadrant_labels: [Option<String>; 4],
    /// Plotted points in declaration order
    pub points: Vec<QuadrantPoint>,
}

impl QuadrantDatabase {
    /// Create an empty database
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the chart has any plotted points
    pub fn has_points(&self) -> bool {
        !self.points.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_is_empty() {
        let db = QuadrantDatabase::new();
        assert!(db.title.is_none());
        assert!(!db.has_points());
        assert!(db.quadrant_labels.iter().all(|l| l.is_none()));
    }

    #[test]
    fn test_has_points() {
        let mut db = QuadrantDatabase::new();
        db.points.push(QuadrantPoint {
            name: "A".to_string(),
            x: 0.5,
            y: 0.5,
        });
        assert!(db.has_points());
    }
}
