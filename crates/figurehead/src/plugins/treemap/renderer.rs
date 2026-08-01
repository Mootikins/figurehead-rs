//! Treemap ASCII renderer
//!
//! Draws the computed layout onto an [`AsciiCanvas`]: sections as bordered
//! frames with their name (and subtree total) inline in the top border,
//! leaves as bordered cells with centered name and value, merged groups as
//! an ellipsis cell. A legend below lists values that could not be shown.

use super::layout::{format_value, Region, RegionKind, TreemapLayout};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet, RenderConfig};
use tracing::{debug, span, Level};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Renderer for treemap layouts
pub struct TreemapRenderer {
    config: RenderConfig,
}

impl TreemapRenderer {
    /// Create a renderer with the given configuration
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the layout (plus optional title) to a string
    pub fn render(&self, layout: &TreemapLayout, title: Option<&str>) -> String {
        let render_span = span!(
            Level::INFO,
            "render_treemap",
            region_count = layout.regions.len()
        );
        let _enter = render_span.enter();

        let chars = BoxChars::rectangle(self.config.style);
        let mut canvas = AsciiCanvas::new(layout.width, layout.height);
        for region in &layout.regions {
            self.draw_region(&mut canvas, region, &chars);
        }

        let mut out = String::new();
        if let Some(title) = title.filter(|t| !t.is_empty()) {
            let pad = layout.width.saturating_sub(title.width()) / 2;
            out.push_str(&" ".repeat(pad));
            out.push_str(title);
            out.push('\n');
        }
        out.push_str(&canvas.to_string());
        out.push('\n');

        if !layout.legend.is_empty() {
            out.push('\n');
            out.push_str("Legend:\n");
            for (name, value) in &layout.legend {
                out.push_str(&format!("  {}: {}\n", name, format_value(*value)));
            }
        }
        debug!(output_len = out.len(), "Treemap rendering completed");
        out
    }

    fn draw_region(&self, canvas: &mut AsciiCanvas, region: &Region, chars: &BoxChars) {
        let r = region.rect;
        if r.w == 0 || r.h == 0 {
            return;
        }
        // Degenerate region: no room for a border, draw bare text.
        if r.h < 3 || r.w < 2 {
            let text = match region.kind {
                RegionKind::Merged => self.ellipsis().to_string(),
                _ => region.label.clone(),
            };
            canvas.draw_text(r.x, r.y, &truncate(&text, r.w, self.config.style));
            return;
        }

        draw_box(canvas, r, chars);
        let interior_w = r.w - 2;
        match region.kind {
            RegionKind::Section => {
                // Name (and total) inline in the top border: ┌ Name: 12 ───┐
                let mut label = region.label.clone();
                if let Some(v) = region.value {
                    let with_value = format!("{}: {}", label, format_value(v));
                    if with_value.width() + 2 <= interior_w {
                        label = with_value;
                    }
                }
                let label = truncate(&label, interior_w.saturating_sub(2), self.config.style);
                if !label.is_empty() {
                    canvas.draw_text(r.x + 2, r.y, &format!(" {label} "));
                }
            }
            RegionKind::Leaf => {
                let name = truncate(&region.label, interior_w, self.config.style);
                let rows = 1 + usize::from(region.show_value);
                let inner_h = r.h - 2;
                let top = r.y + 1 + inner_h.saturating_sub(rows) / 2;
                let center_x = r.x + r.w / 2;
                canvas.draw_text_centered(center_x, top, &name);
                if region.show_value {
                    let value = region.value.map(format_value).unwrap_or_default();
                    canvas.draw_text_centered(center_x, top + 1, &value);
                }
            }
            RegionKind::Merged => {
                let center_x = r.x + r.w / 2;
                let mid = r.y + r.h / 2;
                canvas.draw_text_centered(center_x, mid, self.ellipsis());
            }
        }
    }

    fn ellipsis(&self) -> &'static str {
        match self.config.style {
            CharacterSet::Ascii | CharacterSet::Compact => "...",
            _ => "…",
        }
    }
}

/// Draw a rectangular border
fn draw_box(canvas: &mut AsciiCanvas, r: super::layout::Rect, chars: &BoxChars) {
    let right = r.x + r.w - 1;
    let bottom = r.y + r.h - 1;
    canvas.draw_horizontal_line(r.x + 1, r.y, r.w.saturating_sub(2), chars.horizontal);
    canvas.draw_horizontal_line(r.x + 1, bottom, r.w.saturating_sub(2), chars.horizontal);
    canvas.draw_vertical_line(r.x, r.y + 1, r.h.saturating_sub(2), chars.vertical);
    canvas.draw_vertical_line(right, r.y + 1, r.h.saturating_sub(2), chars.vertical);
    canvas.set_char(r.x, r.y, chars.top_left);
    canvas.set_char(right, r.y, chars.top_right);
    canvas.set_char(r.x, bottom, chars.bottom_left);
    canvas.set_char(right, bottom, chars.bottom_right);
}

/// Truncate a string to a display width, appending an ellipsis when cut
fn truncate(text: &str, max_width: usize, style: CharacterSet) -> String {
    if text.width() <= max_width {
        return text.to_string();
    }
    let (suffix, suffix_width) = match style {
        CharacterSet::Ascii | CharacterSet::Compact => ("..", 2),
        _ => ("…", 1),
    };
    if max_width <= suffix_width {
        // Not enough room for any content: show as much ellipsis as fits.
        return suffix.chars().take(max_width).collect();
    }
    let budget = max_width - suffix_width;
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > budget {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push_str(suffix);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::treemap::database::TreemapDatabase;
    use crate::plugins::treemap::layout;
    use crate::plugins::treemap::parser::TreemapParser;

    fn render_with(input: &str, style: CharacterSet) -> String {
        let parsed = TreemapParser::new().parse(input).unwrap();
        let db = TreemapDatabase::from_rows(&parsed.rows).unwrap();
        let computed = layout::compute(&db);
        let config = RenderConfig {
            style,
            ..Default::default()
        };
        TreemapRenderer::new(config).render(&computed, parsed.title.as_deref())
    }

    #[test]
    fn unicode_borders_by_default() {
        let out = render_with(
            "treemap-beta\n\"A\"\n    \"A1\": 10\n",
            CharacterSet::Unicode,
        );
        assert!(out.contains('┌'), "missing unicode corner:\n{out}");
        assert!(out.contains("A1"));
        assert!(out.contains("10"));
    }

    #[test]
    fn ascii_mode_has_no_unicode() {
        let out = render_with("treemap-beta\n\"A\"\n    \"A1\": 10\n", CharacterSet::Ascii);
        assert!(out.is_ascii(), "non-ascii output:\n{out}");
        assert!(out.contains('+'), "missing ascii corner:\n{out}");
    }

    #[test]
    fn title_is_rendered() {
        let out = render_with(
            "treemap-beta\ntitle Budget\n\"A\": 5\n",
            CharacterSet::Unicode,
        );
        assert!(out.lines().next().unwrap().contains("Budget"));
    }

    #[test]
    fn truncate_appends_ellipsis() {
        assert_eq!(truncate("Hello World", 6, CharacterSet::Unicode), "Hello…");
        assert_eq!(truncate("Hello World", 6, CharacterSet::Ascii), "Hell..");
        assert_eq!(truncate("Hi", 6, CharacterSet::Unicode), "Hi");
        assert_eq!(truncate("Hello", 1, CharacterSet::Unicode), "…");
    }

    #[test]
    fn legend_lists_hidden_values() {
        let mut input = String::from("treemap-beta\n\"S\"\n");
        for i in 0..30 {
            input.push_str(&format!("    \"Leaf number {i}\": {}\n", i + 1));
        }
        let out = render_with(&input, CharacterSet::Unicode);
        assert!(out.contains("Legend:"), "missing legend:\n{out}");
    }

    #[test]
    fn lines_fit_within_width() {
        let out = render_with(
            "treemap-beta\n\"A\"\n    \"A1\": 10\n    \"A2\": 20\n\"B\"\n    \"B1\": 15\n",
            CharacterSet::Unicode,
        );
        for line in out.lines() {
            assert!(line.width() <= layout::WIDTH, "line too wide: {line}");
        }
    }
}
