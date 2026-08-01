//! Radar chart database
//!
//! Stores axes (in declaration order), curves with values resolved per axis,
//! and scale/legend options.

/// A radar axis: an identifier plus optional display label
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadarAxis {
    /// Axis identifier
    pub id: String,
    /// Optional display label (falls back to the id)
    pub label: Option<String>,
}

impl RadarAxis {
    /// Display text for this axis
    pub fn display(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.id)
    }
}

/// A radar curve with one optional value per declared axis
#[derive(Debug, Clone, PartialEq)]
pub struct RadarCurve {
    /// Curve identifier
    pub id: String,
    /// Optional display label (falls back to the id)
    pub label: Option<String>,
    /// Values aligned to [`RadarChart::axes`] (None = no data point)
    pub values: Vec<Option<f64>>,
}

impl RadarCurve {
    /// Display text for this curve
    pub fn display(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.id)
    }
}

/// Parsed radar chart data
#[derive(Debug, Clone)]
pub struct RadarChart {
    /// Chart title from a `title` statement
    pub title: Option<String>,
    /// Axes in declaration order
    pub axes: Vec<RadarAxis>,
    /// Curves in declaration order
    pub curves: Vec<RadarCurve>,
    /// Whether to render the legend (default true)
    pub show_legend: bool,
    /// Explicit scale minimum (`min` option); default 0
    pub min: Option<f64>,
    /// Explicit scale maximum (`max` option); default = data maximum
    pub max: Option<f64>,
    /// `ticks` option (parsed, not meaningful in ASCII output)
    pub ticks: Option<f64>,
    /// `graticule` option (parsed, not meaningful in ASCII output)
    pub graticule: Option<String>,
}

impl Default for RadarChart {
    fn default() -> Self {
        Self {
            title: None,
            axes: Vec::new(),
            curves: Vec::new(),
            show_legend: true,
            min: None,
            max: None,
            ticks: None,
            graticule: None,
        }
    }
}

impl RadarChart {
    /// Create an empty chart
    pub fn new() -> Self {
        Self::default()
    }

    /// Effective scale minimum (default 0)
    pub fn effective_min(&self) -> f64 {
        self.min.unwrap_or(0.0)
    }

    /// Effective scale maximum (default: largest data value)
    pub fn effective_max(&self) -> f64 {
        self.max.unwrap_or_else(|| {
            self.curves
                .iter()
                .flat_map(|c| c.values.iter().flatten())
                .fold(f64::NEG_INFINITY, |acc, &v| acc.max(v))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_falls_back_to_id() {
        let axis = RadarAxis {
            id: "m".into(),
            label: None,
        };
        assert_eq!(axis.display(), "m");
        let axis = RadarAxis {
            id: "m".into(),
            label: Some("Math".into()),
        };
        assert_eq!(axis.display(), "Math");
    }

    #[test]
    fn effective_bounds() {
        let mut chart = RadarChart::new();
        chart.curves.push(RadarCurve {
            id: "a".into(),
            label: None,
            values: vec![Some(2.0), Some(8.0), None],
        });
        assert_eq!(chart.effective_min(), 0.0);
        assert_eq!(chart.effective_max(), 8.0);
        chart.max = Some(10.0);
        chart.min = Some(1.0);
        assert_eq!(chart.effective_max(), 10.0);
        assert_eq!(chart.effective_min(), 1.0);
    }
}
