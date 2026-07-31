//! Packet diagram renderer
//!
//! Renders the classic RFC 791 style packet box diagram: a bit ruler on top,
//! boxed fields spanning their bit ranges at 2 characters per bit, a byte
//! offset gutter per row, and fields wrapping across 32-bit rows.

use super::database::PacketDiagram;
use super::layout::{layout, PacketRow};
use crate::core::{CharacterSet, RenderConfig};
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthChar;

/// Box-drawing characters for one character set
struct PacketChars {
    dash: char,
    bar: char,
    /// [left, mid, right] ticks for the top border
    top: [char; 3],
    /// [left, mid, right] ticks for borders between two rows
    middle: [char; 3],
    /// [left, mid, right] ticks for the bottom border
    bottom: [char; 3],
}

impl PacketChars {
    fn new(style: CharacterSet) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self {
                dash: '-',
                bar: '|',
                top: ['+', '+', '+'],
                middle: ['+', '+', '+'],
                bottom: ['+', '+', '+'],
            },
            _ => Self {
                dash: '─',
                bar: '│',
                top: ['┌', '┬', '┐'],
                middle: ['├', '┼', '┤'],
                bottom: ['└', '┴', '┘'],
            },
        }
    }
}

/// Renderer for packet diagrams
pub struct PacketRenderer {
    config: RenderConfig,
}

impl PacketRenderer {
    /// Create a renderer with the given render configuration
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the diagram to a multi-line string
    pub fn render(&self, diagram: &PacketDiagram) -> String {
        let render_span = span!(
            Level::INFO,
            "render_packet",
            field_count = diagram.fields.len()
        );
        let _enter = render_span.enter();

        let chars = PacketChars::new(self.config.style);
        let rows = layout(diagram);
        let mut lines: Vec<String> = Vec::new();

        if let Some(title) = &diagram.title {
            if !title.is_empty() {
                lines.push(title.clone());
                if !rows.is_empty() {
                    lines.push(String::new());
                }
            }
        }

        if rows.is_empty() {
            return lines.join("\n");
        }

        let ruler_bits = rows.iter().map(|r| r.bits).max().unwrap_or(0);
        let max_offset = rows.last().map(|r| r.byte_offset()).unwrap_or(0);
        let gutter_width = max_offset.to_string().len();
        let gutter_pad = " ".repeat(gutter_width + 1);

        // Bit ruler: tens line and ones line, RFC style
        let (tens, ones) = ruler_lines(ruler_bits);
        if ruler_bits > 10 {
            lines.push(format!("{}{}", gutter_pad, tens));
        }
        lines.push(format!("{}{}", gutter_pad, ones));

        for (idx, row) in rows.iter().enumerate() {
            let above = if idx == 0 {
                None
            } else {
                Some(rows[idx - 1].bits)
            };
            lines.push(format!(
                "{}{}",
                gutter_pad,
                border_line(above, Some(row.bits), &chars)
            ));
            lines.push(format!(
                "{:>width$} {}",
                row.byte_offset(),
                content_line(row, &chars),
                width = gutter_width
            ));
        }
        let last_bits = rows.last().map(|r| r.bits);
        lines.push(format!(
            "{}{}",
            gutter_pad,
            border_line(last_bits, None, &chars)
        ));

        let output = lines
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        debug!(line_count = lines.len(), "Packet rendering completed");
        output
    }
}

/// Build the RFC-style two-line bit ruler for `bits` bits
fn ruler_lines(bits: u64) -> (String, String) {
    let width = (2 * bits + 1) as usize;
    let mut tens = vec![' '; width];
    let mut ones = vec![' '; width];
    for bit in 0..bits {
        let col = (1 + 2 * bit) as usize;
        ones[col] = char::from_digit((bit % 10) as u32, 10).unwrap_or('?');
        if bit % 10 == 0 {
            let ten = (bit / 10) % 10;
            tens[col] = char::from_digit(ten as u32, 10).unwrap_or('?');
        }
    }
    (
        tens.into_iter().collect::<String>().trim_end().to_string(),
        ones.into_iter().collect::<String>().trim_end().to_string(),
    )
}

/// Build a horizontal border between the row above (with `above` bits) and the
/// row below (with `below` bits); `None` means no row on that side.
fn border_line(above: Option<u64>, below: Option<u64>, chars: &PacketChars) -> String {
    let total = above.unwrap_or(0).max(below.unwrap_or(0));
    let mut line = String::new();
    for k in 0..=total {
        let has_above = above.is_some_and(|a| k <= a);
        let has_below = below.is_some_and(|b| k <= b);
        // Pick the tick from the top/middle/bottom set depending on whether a
        // row exists above and/or below this junction column.
        let set = match (has_above, has_below) {
            (true, true) => chars.middle,
            (true, false) => chars.bottom,
            _ => chars.top,
        };
        let tick = if k == 0 {
            set[0]
        } else if k == total {
            set[2]
        } else {
            set[1]
        };
        line.push(tick);
        if k < total {
            line.push(chars.dash);
        }
    }
    line
}

/// Build a row's content line: field separators plus centered labels
fn content_line(row: &PacketRow, chars: &PacketChars) -> String {
    let width = (2 * row.bits + 1) as usize;
    let mut cells = vec![' '; width];
    for seg in &row.segments {
        cells[(2 * seg.start) as usize] = chars.bar;
        cells[(2 * (seg.end + 1)) as usize] = chars.bar;
        let inner_start = (2 * seg.start + 1) as usize;
        let inner_width = (2 * (seg.end - seg.start + 1) - 1) as usize;
        let label = truncate_to_width(&seg.label, inner_width);
        let label_width: usize = label.chars().filter_map(UnicodeWidthChar::width).sum();
        let mut col = inner_start + (inner_width.saturating_sub(label_width)) / 2;
        for ch in label.chars() {
            cells[col] = ch;
            col += UnicodeWidthChar::width(ch).unwrap_or(1);
        }
    }
    cells.into_iter().collect()
}

/// Truncate a label to fit `max_width` terminal columns
fn truncate_to_width(label: &str, max_width: usize) -> String {
    let mut result = String::new();
    let mut used = 0;
    for ch in label.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1);
        if used + w > max_width {
            break;
        }
        result.push(ch);
        used += w;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::packet::database::PacketField;

    fn config(style: CharacterSet) -> RenderConfig {
        RenderConfig {
            style,
            ..Default::default()
        }
    }

    fn diagram(fields: Vec<(u64, u64, &str)>) -> PacketDiagram {
        PacketDiagram {
            title: None,
            fields: fields
                .into_iter()
                .map(|(start, end, label)| PacketField {
                    start,
                    end,
                    label: label.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn ascii_borders_and_labels() {
        let d = diagram(vec![(0, 15, "Source Port"), (16, 31, "Destination Port")]);
        let out = PacketRenderer::new(config(CharacterSet::Ascii)).render(&d);
        assert!(out.contains("+-+-+"), "{out}");
        assert!(out.contains("Source Port"), "{out}");
        // 16-bit field: inner width 31, label centered between bars
        assert!(out.contains("|          Source Port          |"), "{out}");
    }

    #[test]
    fn unicode_borders() {
        let d = diagram(vec![(0, 7, "Field")]);
        let out = PacketRenderer::new(config(CharacterSet::Unicode)).render(&d);
        assert!(out.contains('┌'), "{out}");
        assert!(out.contains('└'), "{out}");
        assert!(out.contains('│'), "{out}");
    }

    #[test]
    fn single_bit_label_truncated() {
        let d = diagram(vec![(0, 0, "SYN")]);
        let out = PacketRenderer::new(config(CharacterSet::Ascii)).render(&d);
        assert!(out.contains("|S|"), "{out}");
    }

    #[test]
    fn ruler_matches_rfc_style() {
        let d = diagram(vec![(0, 31, "Word")]);
        let out = PacketRenderer::new(config(CharacterSet::Ascii)).render(&d);
        assert!(
            out.contains("0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1"),
            "{out}"
        );
    }

    #[test]
    fn empty_diagram_renders_nothing() {
        let d = diagram(vec![]);
        let out = PacketRenderer::new(config(CharacterSet::Ascii)).render(&d);
        assert!(out.is_empty());
    }

    #[test]
    fn byte_offset_gutter() {
        let d = diagram(vec![(0, 63, "Data")]);
        let out = PacketRenderer::new(config(CharacterSet::Ascii)).render(&d);
        assert!(out.lines().any(|l| l.starts_with("0 |")), "{out}");
        assert!(out.lines().any(|l| l.starts_with("4 |")), "{out}");
    }
}
