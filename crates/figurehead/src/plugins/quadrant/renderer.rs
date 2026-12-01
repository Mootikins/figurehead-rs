//! Quadrant chart renderer
//!
//! Draws the laid-out quadrant chart onto an [`AsciiCanvas`]: a bordered
//! 2x2 grid with a center cross, quadrant labels, plotted points, axis
//! labels on the edges, and the title on top. Respects the configured
//! [`CharacterSet`] (unicode box drawing vs plain ASCII).

use tracing::{debug, span, Level};

use crate::core::{AsciiCanvas, CharacterSet, RenderConfig};

use super::database::QuadrantDatabase;
use super::layout::QuadrantLayoutResult;

/// Grid drawing characters for the quadrant frame
struct GridChars {
    top_left: char,
    top_right: char,
    bottom_left: char,
    bottom_right: char,
    horizontal: char,
    vertical: char,
    t_down: char,
    t_up: char,
    t_right: char,
    t_left: char,
    cross: char,
    point: char,
}

impl GridChars {
    fn new(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self {
                top_left: '+',
                top_right: '+',
                bottom_left: '+',
                bottom_right: '+',
                horizontal: '-',
                vertical: '|',
                t_down: '+',
                t_up: '+',
                t_right: '+',
                t_left: '+',
                cross: '+',
                point: '*',
            },
            _ => Self {
                top_left: '┌',
                top_right: '┐',
                bottom_left: '└',
                bottom_right: '┘',
                horizontal: '─',
                vertical: '│',
                t_down: '┬',
                t_up: '┴',
                t_right: '├',
                t_left: '┤',
                cross: '┼',
                point: '●',
            },
        }
    }
}

/// `AsciiCanvas::draw_text_centered` uses `str::width`, which can be less than
/// the number of cells.
fn draw_centered(canvas: &mut AsciiCanvas, center: usize, y: usize, text: &str) {
    let start = center.saturating_sub(AsciiCanvas::text_cells(text) / 2);
    canvas.draw_text(start, y, text);
}

/// Renderer for quadrant charts
#[derive(Debug, Default)]
pub struct QuadrantRenderer {
    config: RenderConfig,
}

impl QuadrantRenderer {
    /// Create a renderer with the given render configuration
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the chart to a string
    pub fn render(&self, db: &QuadrantDatabase, layout: &QuadrantLayoutResult) -> String {
        let render_span = span!(
            Level::INFO,
            "render_quadrant",
            points = layout.points.len(),
            style = %self.config.style
        );
        let _enter = render_span.enter();

        let chars = GridChars::new(self.config.style);
        let half_w = layout.half_w;
        let half_h = layout.half_h;
        let width = layout.interior_width();
        let height = layout.interior_height();

        // Left gutter for y-axis labels
        let gutter = [&db.y_bottom, &db.y_top]
            .iter()
            .filter_map(|l| l.as_ref())
            .map(|l| AsciiCanvas::text_cells(l))
            .max()
            .map(|w| w + 1)
            .unwrap_or(0);

        // Origin of the box (top-left border corner)
        let ox = gutter;
        let oy = if db.title.is_some() { 2 } else { 0 };
        let total_width = gutter + width + 2;

        let mut canvas = AsciiCanvas::new(total_width, oy + height + 2);

        // Title centered above the box
        if let Some(title) = &db.title {
            draw_centered(&mut canvas, ox + (width + 2) / 2, 0, title);
        }

        self.draw_frame(&mut canvas, &chars, ox, oy, half_w, half_h);

        // Quadrant labels
        for label in &layout.quadrant_labels {
            canvas.draw_text(ox + 1 + label.x, oy + 1 + label.y, &label.text);
        }

        // Point labels first, then markers on top so a marker is never
        // hidden by a neighboring label.
        for point in &layout.points {
            canvas.draw_text(ox + 1 + point.label_x, oy + 1 + point.label_y, &point.name);
        }
        for point in &layout.points {
            canvas.set_char(ox + 1 + point.px, oy + 1 + point.py, chars.point);
        }

        // y-axis labels in the left gutter, right-aligned against the box,
        // vertically centered in their half.
        if let Some(top) = &db.y_top {
            let len = AsciiCanvas::text_cells(top);
            canvas.draw_text(gutter.saturating_sub(len + 1), oy + 1 + half_h / 2, top);
        }
        if let Some(bottom) = &db.y_bottom {
            let len = AsciiCanvas::text_cells(bottom);
            canvas.draw_text(
                gutter.saturating_sub(len + 1),
                oy + 1 + half_h + 1 + half_h / 2,
                bottom,
            );
        }

        // x-axis labels below the box, centered under each half
        let axis_row = oy + height + 2;
        if let Some(left) = &db.x_left {
            draw_centered(&mut canvas, ox + 1 + half_w / 2, axis_row, left);
        }
        if let Some(right) = &db.x_right {
            draw_centered(
                &mut canvas,
                ox + 1 + half_w + 1 + half_w / 2,
                axis_row,
                right,
            );
        }

        debug!(
            width = canvas.width(),
            height = canvas.height(),
            "Quadrant chart rendered"
        );
        canvas.to_string()
    }

    /// Draw the outer border and the center cross
    fn draw_frame(
        &self,
        canvas: &mut AsciiCanvas,
        chars: &GridChars,
        ox: usize,
        oy: usize,
        half_w: usize,
        half_h: usize,
    ) {
        let width = 2 * half_w + 1;
        let height = 2 * half_h + 1;
        let right = ox + width + 1;
        let bottom = oy + height + 1;
        let center_x = ox + 1 + half_w;
        let center_y = oy + 1 + half_h;

        // Top and bottom borders
        canvas.draw_horizontal_line(ox + 1, oy, width, chars.horizontal);
        canvas.draw_horizontal_line(ox + 1, bottom, width, chars.horizontal);
        // Side borders
        canvas.draw_vertical_line(ox, oy + 1, height, chars.vertical);
        canvas.draw_vertical_line(right, oy + 1, height, chars.vertical);
        // Center cross
        canvas.draw_horizontal_line(ox + 1, center_y, width, chars.horizontal);
        canvas.draw_vertical_line(center_x, oy + 1, height, chars.vertical);

        // Corners and junctions
        canvas.set_char(ox, oy, chars.top_left);
        canvas.set_char(right, oy, chars.top_right);
        canvas.set_char(ox, bottom, chars.bottom_left);
        canvas.set_char(right, bottom, chars.bottom_right);
        canvas.set_char(center_x, oy, chars.t_down);
        canvas.set_char(center_x, bottom, chars.t_up);
        canvas.set_char(ox, center_y, chars.t_right);
        canvas.set_char(right, center_y, chars.t_left);
        canvas.set_char(center_x, center_y, chars.cross);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::quadrant::database::QuadrantPoint;
    use crate::plugins::quadrant::layout::layout;

    fn render(db: &QuadrantDatabase, style: CharacterSet) -> String {
        let result = layout(db);
        QuadrantRenderer::new(RenderConfig {
            style,
            ..Default::default()
        })
        .render(db, &result)
    }

    #[test]
    fn test_empty_chart_unicode_frame() {
        let output = render(&QuadrantDatabase::new(), CharacterSet::Unicode);
        assert!(output.contains('┌'));
        assert!(output.contains('┐'));
        assert!(output.contains('└'));
        assert!(output.contains('┘'));
        assert!(output.contains('┼'));
        assert!(output.contains('┬'));
        assert!(output.contains('┴'));
    }

    #[test]
    fn test_empty_chart_ascii_frame() {
        let output = render(&QuadrantDatabase::new(), CharacterSet::Ascii);
        assert!(output.contains('+'));
        assert!(!output.contains('┌'));
        assert!(!output.contains('─'));
    }

    #[test]
    fn test_point_markers() {
        let mut db = QuadrantDatabase::new();
        db.points.push(QuadrantPoint {
            name: "P".to_string(),
            x: 0.25,
            y: 0.75,
        });
        let unicode = render(&db, CharacterSet::Unicode);
        assert!(unicode.contains('●'));
        let ascii = render(&db, CharacterSet::Ascii);
        assert!(ascii.contains('*'));
    }

    #[test]
    fn test_title_on_top() {
        let mut db = QuadrantDatabase::new();
        db.title = Some("The Title".to_string());
        let output = render(&db, CharacterSet::Unicode);
        assert!(output.lines().next().unwrap().contains("The Title"));
    }

    #[test]
    fn test_x_axis_labels_on_bottom() {
        let mut db = QuadrantDatabase::new();
        db.x_left = Some("Left".to_string());
        db.x_right = Some("Right".to_string());
        let output = render(&db, CharacterSet::Unicode);
        let last = output.lines().last().unwrap();
        assert!(last.contains("Left"));
        assert!(last.contains("Right"));
    }

    #[test]
    fn test_y_axis_labels_in_gutter() {
        let mut db = QuadrantDatabase::new();
        db.y_bottom = Some("Bottom".to_string());
        db.y_top = Some("Top".to_string());
        let output = render(&db, CharacterSet::Unicode);
        assert!(output.contains("Top"));
        assert!(output.contains("Bottom"));
        // Top label appears on an earlier line than the bottom label
        let top_row = output.lines().position(|l| l.contains("Top")).unwrap();
        let bottom_row = output.lines().position(|l| l.contains("Bottom")).unwrap();
        assert!(top_row < bottom_row);
    }
}
