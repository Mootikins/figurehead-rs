//! Timeline renderer: draws the computed layout onto an ASCII canvas
//!
//! Output structure per band:
//!
//! ```text
//!             History of Social Media Platform
//!
//! ── Section One ──────────────
//! ──●───────────●───────────●──
//!  ╔════════╗  ╔════════╗
//!  ║  2002  ║  ║  2004  ║
//!  ╚════════╝  ╚════════╝
//!  ┌────────┐  ┌────────┐
//!  │LinkedIn│  │Facebook│
//!  └────────┘  └────────┘
//! ```
//!
//! Periods use double-line boxes, events use single-line boxes. The
//! character set (ascii vs unicode) comes from [`RenderConfig`].

use super::layout::{Band, TimelineLayout};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet, LineChars, RenderConfig};
use tracing::{debug, span, trace, Level};
use unicode_width::UnicodeWidthStr;

/// Renderer for timeline diagrams
#[derive(Debug, Default)]
pub struct TimelineRenderer {
    config: RenderConfig,
}

impl TimelineRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_config(config: RenderConfig) -> Self {
        Self { config }
    }

    fn marker(&self) -> char {
        match self.config.style {
            CharacterSet::Ascii | CharacterSet::Compact => '*',
            _ => '●',
        }
    }

    /// Render the layout to a string
    pub fn render(&self, layout: &TimelineLayout) -> String {
        let render_span = span!(Level::INFO, "render_timeline", bands = layout.bands.len());
        let _enter = render_span.enter();

        let mut canvas = AsciiCanvas::new(layout.width.max(1), 1);
        let mut y = 0;

        if let Some(title) = &layout.title {
            canvas.draw_text_centered(layout.width / 2, y, title);
            y += 2;
        }

        for band in &layout.bands {
            y = self.render_band(&mut canvas, band, y) + 1;
        }

        debug!(
            width = canvas.width,
            height = canvas.height,
            "Timeline rendering completed"
        );
        canvas.to_string()
    }

    /// Render one band starting at row `y`; returns the next free row
    fn render_band(&self, canvas: &mut AsciiCanvas, band: &Band, mut y: usize) -> usize {
        let period_chars = BoxChars::double(self.config.style);
        let event_chars = BoxChars::rectangle(self.config.style);
        let line_chars = LineChars::new(self.config.style);

        // Section header row
        if !band.sections.is_empty() {
            for section in &band.sections {
                canvas.draw_horizontal_line(section.x, y, section.width, line_chars.horizontal);
                let label = truncate_to_width(&section.name, section.width.saturating_sub(6));
                canvas.draw_text(section.x + 2, y, &format!(" {label} "));
            }
            y += 1;
        }

        // Spine row with a marker centered over each column
        canvas.draw_horizontal_line(0, y, band.width, line_chars.horizontal);
        for col in &band.columns {
            canvas.set_char(col.x + col.width / 2, y, self.marker());
        }
        y += 1;

        // Period and event boxes
        let mut max_y = y;
        for col in &band.columns {
            let mut cy = y;
            trace!(x = col.x, "Rendering timeline column");
            cy = draw_box(
                canvas,
                col.x,
                cy,
                col.width,
                &col.period_lines,
                &period_chars,
                true,
            );
            for event in &col.events {
                cy = draw_box(canvas, col.x, cy, col.width, event, &event_chars, false);
            }
            max_y = max_y.max(cy);
        }
        max_y
    }
}

/// Truncate text to a display width, appending an ellipsis when cut
fn truncate_to_width(text: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(text) <= max_width {
        return text.to_string();
    }
    let mut result = String::new();
    let mut width = 0;
    for c in text.chars() {
        let cw = UnicodeWidthStr::width(c.to_string().as_str());
        if width + cw + 1 > max_width {
            break;
        }
        result.push(c);
        width += cw;
    }
    result.push('.');
    result
}

/// Draw a bordered box; returns the row below the box
fn draw_box(
    canvas: &mut AsciiCanvas,
    x: usize,
    y: usize,
    width: usize,
    lines: &[String],
    chars: &BoxChars,
    center: bool,
) -> usize {
    let inner = width.saturating_sub(2);
    // Top border
    canvas.set_char(x, y, chars.top_left);
    canvas.draw_horizontal_line(x + 1, y, inner, chars.horizontal);
    canvas.set_char(x + width - 1, y, chars.top_right);
    // Content
    let mut cy = y + 1;
    for line in lines {
        canvas.set_char(x, cy, chars.vertical);
        canvas.set_char(x + width - 1, cy, chars.vertical);
        let line_width = UnicodeWidthStr::width(line.as_str());
        let offset = if center {
            1 + inner.saturating_sub(line_width) / 2
        } else {
            2
        };
        canvas.draw_text(x + offset, cy, line);
        cy += 1;
    }
    // Bottom border
    canvas.set_char(x, cy, chars.bottom_left);
    canvas.draw_horizontal_line(x + 1, cy, inner, chars.horizontal);
    canvas.set_char(x + width - 1, cy, chars.bottom_right);
    cy + 1
}

#[cfg(test)]
mod tests {
    use super::super::layout::TimelineLayoutAlgorithm;
    use super::super::parser::TimelineParser;
    use super::*;

    fn render_with(input: &str, style: CharacterSet) -> String {
        let diagram = TimelineParser::new().parse(input).unwrap();
        let layout = TimelineLayoutAlgorithm::new().layout(&diagram);
        TimelineRenderer::with_config(RenderConfig {
            style,
            ..RenderConfig::default()
        })
        .render(&layout)
    }

    #[test]
    fn test_render_unicode_basic() {
        let out = render_with("timeline\n2002 : LinkedIn\n", CharacterSet::Unicode);
        assert!(out.contains("2002"), "{out}");
        assert!(out.contains("LinkedIn"), "{out}");
        assert!(out.contains('●'), "{out}");
        assert!(out.contains('╔'), "{out}");
        assert!(out.contains('┌'), "{out}");
    }

    #[test]
    fn test_render_ascii_basic() {
        let out = render_with("timeline\n2002 : LinkedIn\n", CharacterSet::Ascii);
        assert!(out.is_ascii(), "{out}");
        assert!(out.contains('*'), "{out}");
    }

    #[test]
    fn test_truncate_to_width() {
        assert_eq!(truncate_to_width("short", 10), "short");
        assert_eq!(truncate_to_width("longer text", 6), "longe.");
    }

    #[test]
    fn test_events_stack_below_period() {
        let out = render_with(
            "timeline\n2004 : Facebook : Google\n",
            CharacterSet::Unicode,
        );
        let lines: Vec<&str> = out.lines().collect();
        let period = lines.iter().position(|l| l.contains("2004")).unwrap();
        let facebook = lines.iter().position(|l| l.contains("Facebook")).unwrap();
        let google = lines.iter().position(|l| l.contains("Google")).unwrap();
        assert!(period < facebook && facebook < google, "{out}");
    }
}
