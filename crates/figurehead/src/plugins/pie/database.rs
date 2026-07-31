//! Pie chart data model
//!
//! Stores the parsed title, `showData` flag, and slice data for a pie chart.

/// A single pie slice: label plus positive numeric value
#[derive(Debug, Clone, PartialEq)]
pub struct PieSlice {
    /// Slice label (contents of the quoted string)
    pub label: String,
    /// Slice value (positive number)
    pub value: f64,
}

/// Parsed pie chart data
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PieChart {
    /// Optional chart title
    pub title: Option<String>,
    /// Whether raw values are appended after each slice (from `showData`)
    pub show_data: bool,
    /// Slices in source order (duplicate labels keep the first value, like mermaid)
    pub slices: Vec<PieSlice>,
}

impl PieChart {
    /// Create an empty chart
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a slice, keeping the first value on duplicate labels (mermaid behavior)
    pub fn add_slice(&mut self, label: String, value: f64) {
        if self.slices.iter().any(|s| s.label == label) {
            tracing::warn!(label = %label, "Duplicate pie slice label ignored");
            return;
        }
        self.slices.push(PieSlice { label, value });
    }

    /// Total of all slice values
    pub fn total(&self) -> f64 {
        self.slices.iter().map(|s| s.value).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_labels_keep_first() {
        let mut chart = PieChart::new();
        chart.add_slice("A".to_string(), 1.0);
        chart.add_slice("A".to_string(), 9.0);
        assert_eq!(chart.slices.len(), 1);
        assert_eq!(chart.slices[0].value, 1.0);
    }

    #[test]
    fn total_sums_values() {
        let mut chart = PieChart::new();
        chart.add_slice("A".to_string(), 1.5);
        chart.add_slice("B".to_string(), 2.5);
        assert_eq!(chart.total(), 4.0);
    }
}
