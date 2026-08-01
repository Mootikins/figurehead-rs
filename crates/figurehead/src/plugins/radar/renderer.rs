//! Radar chart renderer
//!
//! A faithful polar plot is noise in character cells, so this renders a
//! table-style profile that preserves the comparison semantics: one row per
//! axis (in declaration order) with per-curve value bars as small multiples,
//! plus a legend header row naming each curve and a scale footer.

use super::database::RadarChart;
use crate::core::{CharacterSet, RenderConfig};
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

/// Width of each value bar in characters
const BAR_WIDTH: usize = 10;

/// Renderer for radar charts
pub struct RadarRenderer {
    config: RenderConfig,
}

impl RadarRenderer {
    /// Create a renderer with the given render configuration
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the chart to a multi-line string
    pub fn render(&self, chart: &RadarChart) -> String {
        let render_span = span!(
            Level::INFO,
            "render_radar",
            axis_count = chart.axes.len(),
            curve_count = chart.curves.len()
        );
        let _enter = render_span.enter();

        let (bar_char, track_char) = match self.config.style {
            CharacterSet::Ascii | CharacterSet::Compact => ('#', '.'),
            _ => ('█', '░'),
        };

        let mut lines: Vec<String> = Vec::new();
        if let Some(title) = &chart.title {
            if !title.is_empty() {
                lines.push(title.clone());
                if !chart.axes.is_empty() {
                    lines.push(String::new());
                }
            }
        }
        if chart.axes.is_empty() || chart.curves.is_empty() {
            return lines.join("\n");
        }

        let min = chart.effective_min();
        let max = chart.effective_max();
        let span_width = if max > min { max - min } else { 1.0 };

        let axis_width = chart
            .axes
            .iter()
            .map(|a| UnicodeWidthStr::width(a.display()))
            .max()
            .unwrap_or(0);

        // Per-curve value column width (formatted values, or "-")
        let value_widths: Vec<usize> = chart
            .curves
            .iter()
            .map(|c| {
                c.values
                    .iter()
                    .map(|v| match v {
                        Some(v) => format_value(*v).len(),
                        None => 1,
                    })
                    .max()
                    .unwrap_or(1)
            })
            .collect();
        // Full column width: bar + gap + value, or the legend label if wider
        let column_widths: Vec<usize> = chart
            .curves
            .iter()
            .zip(&value_widths)
            .map(|(c, vw)| (BAR_WIDTH + 2 + vw).max(UnicodeWidthStr::width(c.display())))
            .collect();

        // Legend header row: curve names above their columns
        if chart.show_legend {
            let mut header = " ".repeat(axis_width + 2);
            for (curve, col_w) in chart.curves.iter().zip(&column_widths) {
                let name = curve.display();
                let pad = col_w - UnicodeWidthStr::width(name);
                header.push_str(name);
                header.push_str(&" ".repeat(pad + 2));
            }
            lines.push(header.trim_end().to_string());
        }

        for (axis_index, axis) in chart.axes.iter().enumerate() {
            let mut line = String::new();
            let name = axis.display();
            line.push_str(name);
            line.push_str(&" ".repeat(axis_width - UnicodeWidthStr::width(name) + 2));
            for ((curve, vw), col_w) in chart.curves.iter().zip(&value_widths).zip(&column_widths) {
                let value = curve.values.get(axis_index).copied().flatten();
                let filled = match value {
                    Some(v) => {
                        let clamped = v.clamp(min, max);
                        let mut cells =
                            (((clamped - min) / span_width) * BAR_WIDTH as f64).round() as usize;
                        if v > min && cells == 0 {
                            cells = 1;
                        }
                        cells.min(BAR_WIDTH)
                    }
                    None => 0,
                };
                let value_text = match value {
                    Some(v) => format_value(v),
                    None => "-".to_string(),
                };
                let bar: String = std::iter::repeat_n(bar_char, filled)
                    .chain(std::iter::repeat_n(track_char, BAR_WIDTH - filled))
                    .collect();
                let cell = format!("{}  {:>vw$}", bar, value_text, vw = vw);
                let pad = col_w - UnicodeWidthStr::width(cell.as_str());
                line.push_str(&cell);
                line.push_str(&" ".repeat(pad + 2));
            }
            lines.push(line.trim_end().to_string());
        }

        // Scale footer
        lines.push(String::new());
        lines.push(format!(
            "Scale: {} to {}",
            format_value(min),
            format_value(max)
        ));

        debug!(line_count = lines.len(), "Radar rendering completed");
        lines.join("\n")
    }
}

/// Format a value: integers without decimals, otherwise up to two decimal
/// places with trailing zeros trimmed.
fn format_value(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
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
    use crate::plugins::radar::database::{RadarAxis, RadarCurve};

    fn config(style: CharacterSet) -> RenderConfig {
        RenderConfig {
            style,
            diamond_style: DiamondStyle::default(),
            color: false,
        }
    }

    fn chart() -> RadarChart {
        let mut chart = RadarChart::new();
        chart.title = Some("Grades".to_string());
        for (id, label) in [("m", "Math"), ("s", "Science")] {
            chart.axes.push(RadarAxis {
                id: id.into(),
                label: Some(label.into()),
            });
        }
        chart.curves.push(RadarCurve {
            id: "a".into(),
            label: Some("Alice".into()),
            values: vec![Some(85.0), Some(90.0)],
        });
        chart.curves.push(RadarCurve {
            id: "b".into(),
            label: Some("Bob".into()),
            values: vec![Some(70.0), None],
        });
        chart.max = Some(100.0);
        chart
    }

    #[test]
    fn renders_axis_rows_and_legend() {
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&chart());
        assert!(out.contains("Grades"));
        assert!(out.contains("Alice"));
        assert!(out.contains("Bob"));
        assert!(out.contains("Math"));
        assert!(out.contains("85"));
        assert!(out.contains('█'));
        assert!(out.contains("Scale: 0 to 100"));
    }

    #[test]
    fn axes_in_declaration_order() {
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&chart());
        assert!(out.find("Math").unwrap() < out.find("Science").unwrap());
    }

    #[test]
    fn ascii_charset_has_no_unicode() {
        let out = RadarRenderer::new(config(CharacterSet::Ascii)).render(&chart());
        assert!(out.is_ascii());
        assert!(out.contains('#'));
    }

    #[test]
    fn missing_value_renders_dash_and_empty_bar() {
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&chart());
        let science = out.lines().find(|l| l.contains("Science")).unwrap();
        assert!(science.contains('-'));
        assert!(science.contains("░░░░░░░░░░"));
    }

    #[test]
    fn show_legend_false_omits_header() {
        let mut c = chart();
        c.show_legend = false;
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&c);
        assert!(!out.contains("Alice"));
        assert!(out.contains("Math"));
    }

    #[test]
    fn values_above_max_clamp_to_full_bar() {
        let mut c = chart();
        c.curves[0].values[0] = Some(500.0);
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&c);
        let math = out.lines().find(|l| l.contains("Math")).unwrap();
        assert!(math.contains("██████████"));
        assert!(math.contains("500"));
    }

    #[test]
    fn empty_chart_renders_title_only() {
        let mut c = RadarChart::new();
        c.title = Some("Empty".to_string());
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&c);
        assert_eq!(out, "Empty");
    }

    #[test]
    fn small_nonzero_value_shows_at_least_one_cell() {
        let mut c = chart();
        c.curves[0].values[0] = Some(1.0);
        let out = RadarRenderer::new(config(CharacterSet::Unicode)).render(&c);
        let math = out.lines().find(|l| l.contains("Math")).unwrap();
        assert!(math.contains('█'));
    }
}
