//! Packet diagram renderer
//!
//! Renders the classic RFC 791 style packet box diagram: a bit ruler on top,
//! boxed fields spanning their bit ranges at 2 characters per bit, a byte
//! offset gutter per row, and fields wrapping across 32-bit rows.

use super::database::{PacketDiagram, PacketField};
use super::layout::{layout, PacketRow, RowSegment};
use crate::core::{pad_text, text_cells, truncate_to_width, CharacterSet, RenderConfig};
use tracing::{debug, span, Level};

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
                lines.push(pad_text(title, 0));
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

        // The full text of each label that its box cuts, below the diagram.
        let mut cut: Vec<&PacketField> = Vec::new();
        for row in &rows {
            for seg in row
                .segments
                .iter()
                .filter(|s| text_cells(&s.label) > inner_width(s))
            {
                let bit = row.start_bit + seg.start;
                // The fields are in bit order, and they have no gaps.
                let field = &diagram.fields[diagram.fields.partition_point(|f| f.end < bit)];
                if cut.last().is_none_or(|c| c.start != field.start) {
                    cut.push(field);
                }
            }
        }
        if !cut.is_empty() {
            lines.push(String::new());
        }
        for field in cut {
            let bits = if field.start == field.end {
                field.start.to_string()
            } else {
                format!("{}-{}", field.start, field.end)
            };
            lines.push(format!("{gutter_pad}{bits}: {}", pad_text(&field.label, 0)));
        }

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

/// The number of cells between the two bars of a segment
fn inner_width(seg: &RowSegment) -> usize {
    (2 * (seg.end - seg.start + 1) - 1) as usize
}

/// Build a row's content line: field separators plus centered labels. The
/// fields of a row have no gaps between them.
fn content_line(row: &PacketRow, chars: &PacketChars) -> String {
    let mut line = String::new();
    for seg in &row.segments {
        let inner_width = inner_width(seg);
        let label = truncate_to_width(&seg.label, inner_width, "");
        let pad = (inner_width - text_cells(&label)) / 2;
        line.push(chars.bar);
        line.push_str(&" ".repeat(pad));
        line.push_str(&pad_text(&label, inner_width - pad));
    }
    line.push(chars.bar);
    line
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
