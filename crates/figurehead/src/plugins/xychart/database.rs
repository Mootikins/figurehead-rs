//! Data model for xychart diagrams
//!
//! Holds the parsed chart: orientation, title, axes, and data series.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeriesKind {
    Line,
    Bar,
}

/// One `line [...]` or `bar [...]` dataset
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub kind: SeriesKind,
    /// Optional dataset name (`line "revenue" [..]`)
    pub name: Option<String>,
    pub values: Vec<f64>,
}

/// The x axis: categorical band, numeric range, or auto-derived
#[derive(Debug, Clone, PartialEq, Default)]
pub enum XAxis {
    #[default]
    Auto,
    Band {
        title: Option<String>,
        categories: Vec<String>,
    },
    Range {
        title: Option<String>,
        min: f64,
        max: f64,
    },
}

impl XAxis {
    pub fn title(&self) -> Option<&str> {
        match self {
            XAxis::Auto => None,
            XAxis::Band { title, .. } | XAxis::Range { title, .. } => title.as_deref(),
        }
    }
}

/// The y axis: optional title and optional explicit numeric range
#[derive(Debug, Clone, PartialEq, Default)]
pub struct YAxis {
    pub title: Option<String>,
    pub range: Option<(f64, f64)>,
}

/// Parsed xychart diagram
#[derive(Debug, Clone, PartialEq, Default)]
pub struct XyChartDatabase {
    pub orientation: Orientation,
    pub title: Option<String>,
    pub x_axis: XAxis,
    pub y_axis: YAxis,
    pub series: Vec<Series>,
}

impl XyChartDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of x positions: the longest dataset or category list
    pub fn point_count(&self) -> usize {
        let data_len = self
            .series
            .iter()
            .map(|s| s.values.len())
            .max()
            .unwrap_or(0);
        let cat_len = match &self.x_axis {
            XAxis::Band { categories, .. } => categories.len(),
            _ => 0,
        };
        data_len.max(cat_len)
    }

    /// Resolved category labels for each x position
    pub fn categories(&self) -> Vec<String> {
        let n = self.point_count();
        match &self.x_axis {
            XAxis::Band { categories, .. } => {
                let mut cats = categories.clone();
                // Extra data points beyond declared categories get index labels
                while cats.len() < n {
                    cats.push((cats.len() + 1).to_string());
                }
                cats
            }
            XAxis::Range { min, max, .. } => {
                if n <= 1 {
                    vec![format_number(*min)]
                } else {
                    (0..n)
                        .map(|i| {
                            let v = min + (max - min) * i as f64 / (n - 1) as f64;
                            format_number(v)
                        })
                        .collect()
                }
            }
            XAxis::Auto => (1..=n).map(|i| i.to_string()).collect(),
        }
    }

    /// Effective y range: explicit if given, otherwise derived from data.
    /// A degenerate (zero-width) range is expanded so scaling stays valid.
    pub fn y_range(&self) -> (f64, f64) {
        let (mut min, mut max) = match self.y_axis.range {
            Some((min, max)) => (min.min(max), min.max(max)),
            None => {
                let mut min = f64::INFINITY;
                let mut max = f64::NEG_INFINITY;
                for s in &self.series {
                    for &v in &s.values {
                        min = min.min(v);
                        max = max.max(v);
                    }
                }
                if !min.is_finite() {
                    (0.0, 1.0)
                } else {
                    (min, max)
                }
            }
        };
        if (max - min).abs() < f64::EPSILON {
            min -= 1.0;
            max += 1.0;
        }
        (min, max)
    }

    pub fn has_bars(&self) -> bool {
        self.series.iter().any(|s| s.kind == SeriesKind::Bar)
    }
}

/// Format a number compactly: integers without decimals, otherwise
/// up to two decimals with trailing zeros trimmed.
pub fn format_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{:.2}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart_with(series: Vec<Series>) -> XyChartDatabase {
        XyChartDatabase {
            series,
            ..Default::default()
        }
    }

    #[test]
    fn auto_y_range_from_data() {
        let db = chart_with(vec![Series {
            kind: SeriesKind::Bar,
            name: None,
            values: vec![2.3, 45.0, 0.98, -3.4],
        }]);
        assert_eq!(db.y_range(), (-3.4, 45.0));
    }

    #[test]
    fn explicit_range_wins() {
        let mut db = chart_with(vec![]);
        db.y_axis.range = Some((4000.0, 11000.0));
        assert_eq!(db.y_range(), (4000.0, 11000.0));
    }

    #[test]
    fn degenerate_range_expanded() {
        let db = chart_with(vec![Series {
            kind: SeriesKind::Line,
            name: None,
            values: vec![5.0, 5.0],
        }]);
        let (min, max) = db.y_range();
        assert!(max > min);
    }

    #[test]
    fn categories_auto_numbered() {
        let db = chart_with(vec![Series {
            kind: SeriesKind::Bar,
            name: None,
            values: vec![1.0, 2.0, 3.0],
        }]);
        assert_eq!(db.categories(), vec!["1", "2", "3"]);
    }

    #[test]
    fn categories_extended_when_data_longer() {
        let mut db = chart_with(vec![Series {
            kind: SeriesKind::Bar,
            name: None,
            values: vec![1.0, 2.0, 3.0],
        }]);
        db.x_axis = XAxis::Band {
            title: None,
            categories: vec!["a".into(), "b".into()],
        };
        assert_eq!(db.categories(), vec!["a", "b", "3"]);
    }

    #[test]
    fn numeric_range_categories() {
        let mut db = chart_with(vec![Series {
            kind: SeriesKind::Line,
            name: None,
            values: vec![1.0, 2.0, 3.0, 4.0],
        }]);
        db.x_axis = XAxis::Range {
            title: None,
            min: 0.0,
            max: 30.0,
        };
        assert_eq!(db.categories(), vec!["0", "10", "20", "30"]);
    }

    #[test]
    fn format_number_trims() {
        assert_eq!(format_number(4000.0), "4000");
        assert_eq!(format_number(-0.34), "-0.34");
        assert_eq!(format_number(2.5), "2.5");
    }
}
