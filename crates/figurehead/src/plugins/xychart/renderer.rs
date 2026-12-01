//! ASCII/Unicode renderer for xychart diagrams
//!
//! Vertical charts render a y-axis gutter with tick labels, bar columns
//! built from block glyphs, and line datasets overlaid as point markers
//! with interpolated connector dots. Horizontal charts render one row per
//! category with scaled bars and value annotations.

use super::database::{format_number, Orientation, Series, SeriesKind, XyChartDatabase};
use super::layout::{vertical_geometry, ValueScale, HORIZONTAL_PLOT_WIDTH};
use crate::core::{pad_text, text_cells, truncate_to_width, CharacterSet, RenderConfig};
use tracing::{debug, span, Level};

/// Drawing characters, selected by [`CharacterSet`]
struct Glyphs {
    bar_fills: [char; 4],
    markers: [char; 4],
    connector: char,
    vertical: char,
    tick_left: char,
    corner: char,
    horizontal: char,
    tick_down: char,
}

fn glyphs(style: CharacterSet) -> Glyphs {
    if style.is_ascii() {
        Glyphs {
            bar_fills: ['#', '%', '=', ':'],
            markers: ['*', 'o', '+', 'x'],
            connector: '.',
            vertical: '|',
            tick_left: '+',
            corner: '+',
            horizontal: '-',
            tick_down: '+',
        }
    } else {
        Glyphs {
            bar_fills: ['█', '▓', '▒', '░'],
            markers: ['●', '○', '◆', '▲'],
            connector: '·',
            vertical: '│',
            tick_left: '┤',
            corner: '└',
            horizontal: '─',
            tick_down: '┬',
        }
    }
}

/// XyChart renderer
pub struct XyChartRenderer {
    config: RenderConfig,
}

impl XyChartRenderer {
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the chart to a string
    pub fn render(&self, db: &XyChartDatabase) -> String {
        let render_span = span!(Level::INFO, "render_xychart", orientation = ?db.orientation);
        let _enter = render_span.enter();

        let g = glyphs(self.config.style);
        let output = match db.orientation {
            Orientation::Vertical => render_vertical(db, &g),
            Orientation::Horizontal => render_horizontal(db, &g),
        };
        debug!(lines = output.lines().count(), "Rendered xychart");
        output
    }
}

/// Per-series drawing info: the series plus its assigned glyph
struct SeriesGlyph<'a> {
    series: &'a Series,
    glyph: char,
}

/// Assign fill/marker glyphs per dataset kind, in declaration order
fn assign_glyphs<'a>(
    db: &'a XyChartDatabase,
    g: &Glyphs,
) -> (Vec<SeriesGlyph<'a>>, Vec<SeriesGlyph<'a>>) {
    let mut bars = Vec::new();
    let mut lines = Vec::new();
    for s in &db.series {
        match s.kind {
            SeriesKind::Bar => bars.push(SeriesGlyph {
                series: s,
                glyph: g.bar_fills[bars.len() % g.bar_fills.len()],
            }),
            SeriesKind::Line => lines.push(SeriesGlyph {
                series: s,
                glyph: g.markers[lines.len() % g.markers.len()],
            }),
        }
    }
    (bars, lines)
}

/// Legend line describing each dataset, or None when a legend adds nothing
fn legend(db: &XyChartDatabase, g: &Glyphs) -> Option<String> {
    let named = db.series.iter().any(|s| s.name.is_some());
    if db.series.len() < 2 && !named {
        return None;
    }
    let mut bar_idx = 0usize;
    let mut line_idx = 0usize;
    let entries: Vec<String> = db
        .series
        .iter()
        .map(|s| match s.kind {
            SeriesKind::Bar => {
                bar_idx += 1;
                let fill = g.bar_fills[(bar_idx - 1) % g.bar_fills.len()];
                let name = s.name.clone().unwrap_or_else(|| format!("bar {bar_idx}"));
                format!("{fill}{fill} {}", pad_text(&name, 0))
            }
            SeriesKind::Line => {
                line_idx += 1;
                let marker = g.markers[(line_idx - 1) % g.markers.len()];
                let name = s.name.clone().unwrap_or_else(|| format!("line {line_idx}"));
                format!("{marker} {}", pad_text(&name, 0))
            }
        })
        .collect();
    Some(entries.join("   "))
}

fn render_vertical(db: &XyChartDatabase, g: &Glyphs) -> String {
    let geo = vertical_geometry(db);
    let cats = db.categories();
    let (bars, lines) = assign_glyphs(db, g);
    let plot_width = geo.n * geo.slot;

    let mut grid: Vec<Vec<char>> = vec![vec![' '; plot_width]; geo.height];

    // Bars first so line datasets overlay them
    for (bi, sg) in bars.iter().enumerate() {
        for (i, &v) in sg.series.values.iter().enumerate().take(geo.n) {
            let top = geo.scale.row(v, geo.height);
            let x0 = geo.bar_start(i) + bi * super::layout::BAR_WIDTH;
            for row in grid.iter_mut().take(geo.height).skip(top) {
                for dx in 0..super::layout::BAR_WIDTH {
                    row[x0 + dx] = sg.glyph;
                }
            }
        }
    }

    // Line datasets: connector dots between points, markers on top
    for sg in &lines {
        let points: Vec<(usize, usize)> = sg
            .series
            .values
            .iter()
            .enumerate()
            .take(geo.n)
            .map(|(i, &v)| (geo.slot_center(i), geo.scale.row(v, geo.height)))
            .collect();
        for pair in points.windows(2) {
            let (x0, r0) = pair[0];
            let (x1, r1) = pair[1];
            #[allow(clippy::needless_range_loop)] // row varies per column
            for x in (x0 + 1)..x1 {
                let t = (x - x0) as f64 / (x1 - x0) as f64;
                let r = (r0 as f64 + t * (r1 as f64 - r0 as f64)).round() as usize;
                if grid[r][x] == ' ' {
                    grid[r][x] = g.connector;
                }
            }
        }
        for &(x, r) in &points {
            grid[r][x] = sg.glyph;
        }
    }

    let mut out: Vec<String> = Vec::new();
    let total = geo.total_width();

    if let Some(title) = &db.title {
        out.push(centered(title, total));
        out.push(String::new());
    }
    if let Some(y_title) = &db.y_axis.title {
        out.push(pad_text(y_title, 0));
    }

    // Plot rows with the y axis gutter
    let w = geo.y_label_width;
    for (row, cells) in grid.iter().enumerate() {
        let body: String = cells.iter().collect();
        let line = match geo.ticks.iter().find(|(r, _)| *r == row) {
            Some((_, label)) => format!("{label:>w$} {}{body}", g.tick_left),
            None => format!("{:>w$} {}{body}", "", g.vertical),
        };
        out.push(line);
    }

    // X axis with ticks under each slot center
    let mut axis: Vec<char> = vec![g.horizontal; plot_width];
    for i in 0..geo.n {
        axis[geo.slot_center(i)] = g.tick_down;
    }
    let axis_body: String = axis.iter().collect();
    out.push(format!("{:>w$} {}{axis_body}", "", g.corner));

    // Category labels centered under their slots
    let mut labels = String::new();
    for (i, cat) in cats.iter().enumerate().take(geo.n) {
        let text = truncate_to_width(cat, geo.slot.saturating_sub(1).max(1), "");
        let len = text_cells(&text);
        let center = geo.slot_center(i);
        let start = center
            .saturating_sub(len / 2)
            .min(plot_width.saturating_sub(len));
        let pad = start.saturating_sub(text_cells(&labels));
        labels.push_str(&format!("{:pad$}{text}", ""));
    }
    out.push(format!("{:>w$}  {labels}", ""));

    if let Some(x_title) = db.x_axis.title() {
        out.push(centered(x_title, total));
    }
    if let Some(entries) = legend(db, g) {
        out.push(String::new());
        out.push(format!("{:>w$}  {entries}", ""));
    }

    finish(out)
}

fn render_horizontal(db: &XyChartDatabase, g: &Glyphs) -> String {
    let cats = db.categories();
    let n = db.point_count().max(1);
    let (min, max) = db.y_range();
    let scale = ValueScale::new(min, max);
    let width = HORIZONTAL_PLOT_WIDTH;

    let label_w = cats
        .iter()
        .map(|c| text_cells(c.as_str()).min(16))
        .max()
        .unwrap_or(1);

    // Assign per-kind glyph indexes while preserving declaration order
    let mut bar_idx = 0usize;
    let mut line_idx = 0usize;
    let series_glyphs: Vec<SeriesGlyph<'_>> = db
        .series
        .iter()
        .map(|s| match s.kind {
            SeriesKind::Bar => {
                bar_idx += 1;
                SeriesGlyph {
                    series: s,
                    glyph: g.bar_fills[(bar_idx - 1) % g.bar_fills.len()],
                }
            }
            SeriesKind::Line => {
                line_idx += 1;
                SeriesGlyph {
                    series: s,
                    glyph: g.markers[(line_idx - 1) % g.markers.len()],
                }
            }
        })
        .collect();

    let mut out: Vec<String> = Vec::new();
    let total = label_w + 2 + width;

    if let Some(title) = &db.title {
        out.push(centered(title, total));
        out.push(String::new());
    }
    if let Some(x_title) = db.x_axis.title() {
        out.push(pad_text(x_title, 0));
    }

    for (i, cat) in cats.iter().enumerate().take(n) {
        let cat = truncate_to_width(cat, label_w, "");
        // `{:>label_w$}` counts characters, not columns.
        let pad = label_w.saturating_sub(text_cells(&cat));
        let mut first = true;
        for sg in &series_glyphs {
            let Some(&v) = sg.series.values.get(i) else {
                continue;
            };
            let col = scale.col(v, width);
            let body = match sg.series.kind {
                SeriesKind::Bar => {
                    let bar: String = std::iter::repeat_n(sg.glyph, col).collect();
                    format!("{bar} {}", format_number(v))
                }
                SeriesKind::Line => {
                    let pad: String = std::iter::repeat_n(' ', col).collect();
                    format!("{pad}{} {}", sg.glyph, format_number(v))
                }
            };
            let line = if first {
                format!("{:pad$}{cat} {}{body}", "", g.tick_left)
            } else {
                format!("{:>label_w$} {}{body}", "", g.vertical)
            };
            out.push(line);
            first = false;
        }
        // Spacer row between categories when several datasets are stacked
        if series_glyphs.len() > 1 && i + 1 < n {
            out.push(format!("{:>label_w$} {}", "", g.vertical));
        }
    }

    // Bottom axis with min / mid / max tick labels
    let axis: String = std::iter::repeat_n(g.horizontal, width).collect();
    out.push(format!("{:>label_w$} {}{axis}", "", g.corner));

    let mut tick_row: Vec<char> = vec![' '; width + 1];
    for (frac, value) in [(0.0, min), (0.5, min + (max - min) / 2.0), (1.0, max)] {
        let label = format_number(value);
        let len = label.chars().count();
        let center = (frac * width as f64).round() as usize;
        let start = center
            .saturating_sub(if frac == 0.0 { 0 } else { len / 2 })
            .min((width + 1).saturating_sub(len));
        for (k, c) in label.chars().enumerate() {
            tick_row[start + k] = c;
        }
    }
    let ticks: String = tick_row.iter().collect();
    out.push(format!("{:>label_w$}  {ticks}", ""));

    if let Some(y_title) = &db.y_axis.title {
        out.push(centered(y_title, total));
    }
    if let Some(entries) = legend(db, g) {
        out.push(String::new());
        out.push(format!("{:>label_w$}  {entries}", ""));
    }

    finish(out)
}

/// Center text. `{:^width$}` counts characters, not cells.
fn centered(text: &str, width: usize) -> String {
    let pad = width.saturating_sub(text_cells(text)) / 2;
    format!("{}{}", " ".repeat(pad), pad_text(text, 0))
}

/// Trim trailing whitespace and join lines
fn finish(lines: Vec<String>) -> String {
    let mut s = lines
        .iter()
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::xychart::parser::XyChartParser;

    fn render(input: &str, style: CharacterSet) -> String {
        let db = XyChartParser::new().parse(input).unwrap();
        let config = RenderConfig {
            style,
            ..Default::default()
        };
        XyChartRenderer::new(config).render(&db)
    }

    #[test]
    fn vertical_bar_reaches_top_row_at_max() {
        let out = render(
            "xychart\n y-axis 0 --> 10\n bar [10]",
            CharacterSet::Unicode,
        );
        let first_plot_line = out.lines().find(|l| l.contains('█')).expect("bar rendered");
        assert!(first_plot_line.contains("10"), "top tick labelled:\n{out}");
    }

    #[test]
    fn line_connectors_drawn_between_markers() {
        let out = render("xychart\n line [0, 10]", CharacterSet::Unicode);
        assert!(out.contains('·'), "expected connector dots:\n{out}");
    }

    #[test]
    fn distinct_fills_for_multiple_bar_series() {
        let out = render("xychart\n bar [1, 2]\n bar [2, 1]", CharacterSet::Unicode);
        assert!(out.contains('█') && out.contains('▓'), "{out}");
    }

    #[test]
    fn ascii_glyphs_used_in_ascii_mode() {
        let out = render("xychart\n bar [1, 2]\n line [2, 1]", CharacterSet::Ascii);
        assert!(out.is_ascii(), "{out}");
        assert!(out.contains('#') && out.contains('*'), "{out}");
    }

    #[test]
    fn horizontal_rows_have_value_annotations() {
        let out = render(
            "xychart horizontal\n x-axis [a, b]\n bar [4, 8]",
            CharacterSet::Unicode,
        );
        let a_line = out
            .lines()
            .find(|l| l.trim_start().starts_with('a'))
            .unwrap();
        assert!(a_line.ends_with('4'), "value annotated:\n{out}");
    }

    #[test]
    fn legend_omitted_for_single_unnamed_series() {
        let out = render("xychart\n bar [1, 2]", CharacterSet::Unicode);
        assert!(!out.contains("bar 1"), "{out}");
    }

    #[test]
    fn no_trailing_whitespace() {
        let out = render(
            "xychart\n title \"T\"\n bar [1, 2]\n line [2, 1]",
            CharacterSet::Unicode,
        );
        for line in out.lines() {
            assert_eq!(line, line.trim_end());
        }
    }
}
