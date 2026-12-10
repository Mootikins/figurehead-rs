//! Sankey diagram renderer
//!
//! ASCII sankey ribbons are infeasible to draw faithfully, so this renders a
//! clean flow table: one line per link, `source ══value══▶ target`, grouped by
//! topological stage of the source node and sorted descending by value inside
//! each group. Connector thickness is value-proportional by tercile
//! (`═`/`─`/`╌`, ascii `=`/`-`/`.`), and a per-node totals section follows.

use super::database::SankeyDiagram;
use super::layout::assign_stages;
use crate::core::{pad_text, text_cells, CharacterSet, RenderConfig};
use anyhow::Result;
use std::cmp::Ordering;
use std::collections::HashMap;
use tracing::{debug, span, Level};

/// Renderer for sankey diagrams
pub struct SankeyRenderer {
    config: RenderConfig,
}

struct Charset {
    heavy: char,
    medium: char,
    light: char,
    arrow: char,
}

impl SankeyRenderer {
    /// Create a renderer with the given render configuration
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the diagram to a multi-line string
    pub fn render(&self, diagram: &SankeyDiagram) -> Result<String> {
        let render_span = span!(
            Level::INFO,
            "render_sankey",
            link_count = diagram.links.len()
        );
        let _enter = render_span.enter();

        let chars = match self.config.style {
            CharacterSet::Ascii | CharacterSet::Compact => Charset {
                heavy: '=',
                medium: '-',
                light: '.',
                arrow: '>',
            },
            _ => Charset {
                heavy: '═',
                medium: '─',
                light: '╌',
                arrow: '▶',
            },
        };

        let stages = assign_stages(diagram)?;
        let nodes = diagram.nodes();
        let positions: HashMap<&str, usize> =
            nodes.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let node_order = |name: &str| positions.get(name).copied().unwrap_or(usize::MAX);

        // Tercile thresholds over all link values
        let mut sorted_values: Vec<f64> = diagram.links.iter().map(|l| l.value).collect();
        sorted_values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        let n = sorted_values.len();
        let (t1, t2) = if n == 0 {
            (0.0, 0.0)
        } else {
            (sorted_values[n / 3], sorted_values[(2 * n) / 3])
        };
        let thickness = |value: f64| {
            if value >= t2 {
                chars.heavy
            } else if value >= t1 {
                chars.medium
            } else {
                chars.light
            }
        };

        // Flow lines ordered by (source stage, source appearance), value desc
        let mut links: Vec<usize> = (0..diagram.links.len()).collect();
        links.sort_by(|&a, &b| {
            let la = &diagram.links[a];
            let lb = &diagram.links[b];
            let key_a = (stages[la.source.as_str()], node_order(&la.source));
            let key_b = (stages[lb.source.as_str()], node_order(&lb.source));
            key_a
                .cmp(&key_b)
                .then_with(|| lb.value.partial_cmp(&la.value).unwrap_or(Ordering::Equal))
        });

        let src_width = diagram
            .links
            .iter()
            .map(|l| text_cells(l.source.as_str()))
            .max()
            .unwrap_or(0);
        let val_width = diagram
            .links
            .iter()
            .map(|l| format_value(l.value).len())
            .max()
            .unwrap_or(0);

        let mut lines: Vec<String> = Vec::new();
        let mut prev_stage: Option<usize> = None;
        for idx in links {
            let link = &diagram.links[idx];
            let stage = stages[link.source.as_str()];
            if let Some(prev) = prev_stage {
                if stage != prev {
                    lines.push(String::new());
                }
            }
            prev_stage = Some(stage);

            let c = thickness(link.value);
            let value_text = format_value(link.value);
            let source = pad_text(&link.source, src_width);
            let fill: String = std::iter::repeat_n(c, val_width - value_text.len() + 2).collect();
            lines.push(format!(
                "{} {}{}{}{}{}{} {}",
                source,
                c,
                c,
                value_text,
                fill,
                c,
                chars.arrow,
                pad_text(&link.target, 0)
            ));
        }

        // Per-node totals, ordered by (stage, appearance)
        if !nodes.is_empty() {
            let totals_in = diagram.totals_in();
            let totals_out = diagram.totals_out();
            let mut ordered: Vec<&str> = nodes.clone();
            ordered.sort_by_key(|&name| (stages[name], node_order(name)));

            let node_width = ordered.iter().map(|n| text_cells(n)).max().unwrap_or(0);
            let fmt_total = |total: Option<&f64>| match total {
                Some(v) => format_value(*v),
                None => "-".to_string(),
            };
            let in_width = ordered
                .iter()
                .map(|n| fmt_total(totals_in.get(n)).len())
                .max()
                .unwrap_or(1);
            let out_width = ordered
                .iter()
                .map(|n| fmt_total(totals_out.get(n)).len())
                .max()
                .unwrap_or(1);

            lines.push(String::new());
            lines.push("Node totals".to_string());
            for name in ordered {
                lines.push(format!(
                    "  {}  in {:>iw$}  out {:>ow$}",
                    pad_text(name, node_width),
                    fmt_total(totals_in.get(name)),
                    fmt_total(totals_out.get(name)),
                    iw = in_width,
                    ow = out_width,
                ));
            }
        }

        debug!(line_count = lines.len(), "Sankey rendering completed");
        Ok(lines.join("\n"))
    }
}

/// Format a flow value: integers without decimals, otherwise up to three
/// decimal places with trailing zeros trimmed.
fn format_value(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format!("{}", value.round() as i64)
    } else {
        let s = format!("{:.3}", value);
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
            max_width: None,
            compact: false,
        }
    }

    fn diagram() -> SankeyDiagram {
        let mut d = SankeyDiagram::new();
        d.add_link("Electricity grid".into(), "Industry".into(), 342.165);
        d.add_link("Electricity grid".into(), "Agriculture".into(), 4.412);
        d.add_link("Industry".into(), "Losses".into(), 56.691);
        d
    }

    #[test]
    fn renders_flow_lines_with_arrows() {
        let out = SankeyRenderer::new(config(CharacterSet::Unicode))
            .render(&diagram())
            .unwrap();
        assert!(out.contains("Electricity grid"));
        assert!(out.contains("342.165"));
        assert!(out.contains('▶'));
        assert!(out.contains("Node totals"));
    }

    #[test]
    fn ascii_charset_has_no_unicode() {
        let out = SankeyRenderer::new(config(CharacterSet::Ascii))
            .render(&diagram())
            .unwrap();
        assert!(out.is_ascii());
        assert!(out.contains('>'));
    }

    #[test]
    fn flows_sorted_by_value_within_source() {
        let out = SankeyRenderer::new(config(CharacterSet::Unicode))
            .render(&diagram())
            .unwrap();
        let big = out.find("342.165").unwrap();
        let small = out.find("4.412").unwrap();
        assert!(big < small);
    }

    #[test]
    fn stage_groups_separated_by_blank_line() {
        let out = SankeyRenderer::new(config(CharacterSet::Unicode))
            .render(&diagram())
            .unwrap();
        // Industry -> Losses is a stage-1 flow, separated from stage 0
        let flows: Vec<&str> = out
            .lines()
            .take_while(|l| !l.contains("Node totals"))
            .collect();
        assert!(flows.iter().any(|l| l.is_empty()));
    }

    #[test]
    fn totals_use_dash_for_missing_side() {
        let out = SankeyRenderer::new(config(CharacterSet::Unicode))
            .render(&diagram())
            .unwrap();
        let grid_line = out
            .lines()
            .find(|l| l.contains("Electricity grid") && l.contains("in "))
            .unwrap();
        assert!(grid_line.contains("in "));
        assert!(grid_line.contains('-'));
    }

    #[test]
    fn cycle_is_a_render_error() {
        let mut d = SankeyDiagram::new();
        d.add_link("A".into(), "B".into(), 1.0);
        d.add_link("B".into(), "A".into(), 1.0);
        assert!(SankeyRenderer::new(config(CharacterSet::Unicode))
            .render(&d)
            .is_err());
    }

    #[test]
    fn empty_diagram_renders_empty() {
        let out = SankeyRenderer::new(config(CharacterSet::Unicode))
            .render(&SankeyDiagram::new())
            .unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn format_value_trims() {
        assert_eq!(format_value(35.0), "35");
        assert_eq!(format_value(124.729), "124.729");
        assert_eq!(format_value(0.597), "0.597");
    }

    #[test]
    fn connectors_align_in_columns() {
        let out = SankeyRenderer::new(config(CharacterSet::Ascii))
            .render(&diagram())
            .unwrap();
        let arrow_cols: Vec<usize> = out
            .lines()
            .filter(|l| l.contains('>'))
            .map(|l| l.find('>').unwrap())
            .collect();
        assert!(arrow_cols.windows(2).all(|w| w[0] == w[1]));
    }
}
