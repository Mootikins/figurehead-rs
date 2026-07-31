//! Pie chart renderer
//!
//! Renders a [`PieChart`] as a labeled horizontal bar breakdown: one row per
//! slice with a proportional bar, percentage, and (with `showData`) the raw
//! value. Slices are sorted descending by value, matching mermaid's rendering
//! order.

use super::database::PieChart;
use crate::core::{CharacterSet, RenderConfig};
use std::cmp::Ordering;
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

/// Maximum bar length in characters (the largest slice gets this width)
const BAR_WIDTH: usize = 30;

/// Renderer for pie charts
pub struct PieRenderer {
    config: RenderConfig,
}

impl PieRenderer {
    /// Create a renderer with the given render configuration
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the chart to a multi-line string
    pub fn render(&self, chart: &PieChart) -> String {
        let render_span = span!(Level::INFO, "render_pie", slice_count = chart.slices.len());
        let _enter = render_span.enter();

        let bar_char = match self.config.style {
            CharacterSet::Ascii | CharacterSet::Compact => '#',
            _ => '█',
        };

        let mut slices = chart.slices.clone();
        slices.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(Ordering::Equal));

        let total = chart.total();
        let max_value = slices.first().map(|s| s.value).unwrap_or(0.0);
        let label_width = slices
            .iter()
            .map(|s| UnicodeWidthStr::width(s.label.as_str()))
            .max()
            .unwrap_or(0);

        let mut lines: Vec<String> = Vec::new();
        if let Some(title) = &chart.title {
            if !title.is_empty() {
                lines.push(title.clone());
                if !slices.is_empty() {
                    lines.push(String::new());
                }
            }
        }

        for slice in &slices {
            let pct = if total > 0.0 {
                slice.value / total * 100.0
            } else {
                0.0
            };
            let mut bar_len = if max_value > 0.0 {
                ((slice.value / max_value) * BAR_WIDTH as f64).round() as usize
            } else {
                0
            };
            if slice.value > 0.0 && bar_len == 0 {
                bar_len = 1;
            }

            let pad = label_width - UnicodeWidthStr::width(slice.label.as_str());
            let bar: String = std::iter::repeat_n(bar_char, bar_len).collect();
            let mut line = format!(
                "{}{}  {}{}  {:>5.1}%",
                slice.label,
                " ".repeat(pad),
                bar,
                " ".repeat(BAR_WIDTH - bar_len),
                pct
            );
            if chart.show_data {
                line.push_str(&format!("  {}", format_value(slice.value)));
            }
            lines.push(line.trim_end().to_string());
        }

        debug!(line_count = lines.len(), "Pie rendering completed");
        lines.join("\n")
    }
}

/// Format a slice value: integers without decimals, otherwise up to two
/// decimal places with trailing zeros trimmed.
fn format_value(value: f64) -> String {
    if (value - value.round()).abs() < f64::EPSILON {
        format!("{}", value.round() as i64)
    } else {
        let s = format!("{:.2}", value);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::DiamondStyle;

    fn config(style: CharacterSet) -> RenderConfig {
        RenderConfig {
            style,
            diamond_style: DiamondStyle::default(),
            color: false,
        }
    }

    fn chart() -> PieChart {
        let mut chart = PieChart::new();
        chart.title = Some("Pets".to_string());
        chart.add_slice("Dogs".to_string(), 386.0);
        chart.add_slice("Cats".to_string(), 85.0);
        chart.add_slice("Rats".to_string(), 15.0);
        chart
    }

    #[test]
    fn renders_sorted_with_percentages() {
        let out = PieRenderer::new(config(CharacterSet::Unicode)).render(&chart());
        let dogs = out.find("Dogs").unwrap();
        let rats = out.find("Rats").unwrap();
        assert!(dogs < rats);
        assert!(out.contains("79.4%"));
    }

    #[test]
    fn ascii_style_uses_hash() {
        let out = PieRenderer::new(config(CharacterSet::Ascii)).render(&chart());
        assert!(out.contains('#'));
        assert!(!out.contains('█'));
    }

    #[test]
    fn show_data_appends_values() {
        let mut c = chart();
        c.show_data = true;
        let out = PieRenderer::new(config(CharacterSet::Unicode)).render(&c);
        assert!(out.contains("386"));
    }

    #[test]
    fn format_value_trims_trailing_zeros() {
        assert_eq!(format_value(5.0), "5");
        assert_eq!(format_value(42.96), "42.96");
        assert_eq!(format_value(10.5), "10.5");
    }

    #[test]
    fn empty_chart_renders_title_only() {
        let mut c = PieChart::new();
        c.title = Some("Empty".to_string());
        let out = PieRenderer::new(config(CharacterSet::Unicode)).render(&c);
        assert_eq!(out, "Empty");
    }
}
