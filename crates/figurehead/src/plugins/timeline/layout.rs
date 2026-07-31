//! Timeline layout: arranges periods into horizontal bands
//!
//! Each period becomes a fixed-width column (period box + stacked event
//! boxes). Columns are packed left-to-right into bands of at most
//! [`MAX_BAND_WIDTH`] columns wide; overflow wraps to the next band.
//! Section headers span the columns of their periods within each band.

use super::parser::TimelineDiagram;
use crate::core::wrap_label;
use tracing::{debug, span, trace, Level};
use unicode_width::UnicodeWidthStr;

/// Maximum width of a band in character cells before wrapping
pub const MAX_BAND_WIDTH: usize = 100;
/// Maximum text content width inside a box
const MAX_CONTENT_WIDTH: usize = 18;
/// Minimum text content width inside a box
const MIN_CONTENT_WIDTH: usize = 4;
/// Horizontal gap between columns
const COL_GAP: usize = 2;
/// Border + padding overhead of a box (`| text |`)
const BOX_OVERHEAD: usize = 4;

/// Computed layout for a timeline diagram
#[derive(Debug, Clone, Default)]
pub struct TimelineLayout {
    /// Diagram title, if any
    pub title: Option<String>,
    /// Horizontal bands, top to bottom
    pub bands: Vec<Band>,
    /// Width of the widest band
    pub width: usize,
}

/// One horizontal band of columns
#[derive(Debug, Clone, Default)]
pub struct Band {
    /// Total band width in character cells
    pub width: usize,
    /// Section header spans within this band
    pub sections: Vec<SectionSpan>,
    /// Period columns within this band
    pub columns: Vec<ColumnLayout>,
}

/// A section header spanning a range of columns
#[derive(Debug, Clone)]
pub struct SectionSpan {
    /// Section name
    pub name: String,
    /// Left x of the span
    pub x: usize,
    /// Width of the span
    pub width: usize,
}

/// A single period column
#[derive(Debug, Clone)]
pub struct ColumnLayout {
    /// Left x of the column
    pub x: usize,
    /// Total box width (content + borders/padding)
    pub width: usize,
    /// Wrapped period label lines
    pub period_lines: Vec<String>,
    /// Wrapped event lines, one entry per event box
    pub events: Vec<Vec<String>>,
}

/// Split text on `<br>` / `<br/>` / `<br />` tags (case-insensitive)
fn split_br(text: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    let text_bytes = text.as_bytes();
    while i < bytes.len() {
        if lower[i..].starts_with("<br") {
            // Skip to closing '>'
            if let Some(end) = lower[i..].find('>') {
                segments.push(current.trim().to_string());
                current = String::new();
                i += end + 1;
                continue;
            }
        }
        // Push the original (non-lowercased) byte-equivalent char
        let ch_len = {
            let mut len = 1;
            while i + len < text_bytes.len() && !text.is_char_boundary(i + len) {
                len += 1;
            }
            len
        };
        current.push_str(&text[i..i + ch_len]);
        i += ch_len;
    }
    segments.push(current.trim().to_string());
    segments.retain(|s| !s.is_empty());
    if segments.is_empty() {
        segments.push(String::new());
    }
    segments
}

/// Wrap text (honoring `<br>` breaks) to the given content width
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    split_br(text)
        .iter()
        .flat_map(|segment| wrap_label(segment, width))
        .collect()
}

/// Natural (unwrapped) display width of text, considering `<br>` segments
fn natural_width(text: &str) -> usize {
    split_br(text)
        .iter()
        .map(|s| UnicodeWidthStr::width(s.as_str()))
        .max()
        .unwrap_or(0)
}

/// Layout algorithm for timeline diagrams
#[derive(Debug, Default)]
pub struct TimelineLayoutAlgorithm;

impl TimelineLayoutAlgorithm {
    pub fn new() -> Self {
        Self
    }

    /// Compute the layout for a parsed timeline
    pub fn layout(&self, diagram: &TimelineDiagram) -> TimelineLayout {
        let layout_span = span!(
            Level::INFO,
            "layout_timeline",
            periods = diagram.period_count()
        );
        let _enter = layout_span.enter();

        // Flatten periods with their section index
        struct Col {
            section: Option<usize>,
            width: usize,
            period_lines: Vec<String>,
            events: Vec<Vec<String>>,
        }

        let mut cols = Vec::new();
        for (section_idx, section) in diagram.sections.iter().enumerate() {
            let section_ref = section.name.as_ref().map(|_| section_idx);
            for period in &section.periods {
                let texts = std::iter::once(period.label.as_str())
                    .chain(period.events.iter().map(String::as_str));
                let content_width = texts
                    .map(|t| natural_width(t).min(MAX_CONTENT_WIDTH))
                    .max()
                    .unwrap_or(MIN_CONTENT_WIDTH)
                    .max(MIN_CONTENT_WIDTH);
                trace!(period = %period.label, content_width, "Sized timeline column");
                cols.push(Col {
                    section: section_ref,
                    width: content_width + BOX_OVERHEAD,
                    period_lines: wrap_text(&period.label, content_width),
                    events: period
                        .events
                        .iter()
                        .map(|e| wrap_text(e, content_width))
                        .collect(),
                });
            }
        }

        // Pack columns into bands
        let mut layout = TimelineLayout {
            title: diagram.title.clone(),
            ..TimelineLayout::default()
        };
        let mut band = Band::default();
        let mut band_sections: Vec<(usize, usize, usize)> = Vec::new(); // (section idx, x, width)
        let mut x = 0;

        let flush = |layout: &mut TimelineLayout,
                     band: &mut Band,
                     band_sections: &mut Vec<(usize, usize, usize)>,
                     x: &mut usize| {
            if band.columns.is_empty() {
                return;
            }
            band.width = *x - COL_GAP;
            band.sections = band_sections
                .iter()
                .map(|(idx, sx, sw)| SectionSpan {
                    name: diagram.sections[*idx].name.clone().unwrap_or_default(),
                    x: *sx,
                    width: *sw,
                })
                .collect();
            layout.bands.push(std::mem::take(band));
            band_sections.clear();
            *x = 0;
        };

        for col in cols {
            if !band.columns.is_empty() && x + col.width > MAX_BAND_WIDTH {
                flush(&mut layout, &mut band, &mut band_sections, &mut x);
            }
            let col_x = x;
            band.columns.push(ColumnLayout {
                x: col_x,
                width: col.width,
                period_lines: col.period_lines,
                events: col.events,
            });
            if let Some(section_idx) = col.section {
                match band_sections.last_mut() {
                    Some((idx, sx, sw)) if *idx == section_idx => {
                        *sw = col_x + col.width - *sx;
                    }
                    _ => band_sections.push((section_idx, col_x, col.width)),
                }
            }
            x = col_x + col.width + COL_GAP;
        }
        flush(&mut layout, &mut band, &mut band_sections, &mut x);

        layout.width = layout.bands.iter().map(|b| b.width).max().unwrap_or(0);
        debug!(
            bands = layout.bands.len(),
            width = layout.width,
            "Timeline layout completed"
        );
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::super::parser::TimelineParser;
    use super::*;

    fn layout_of(input: &str) -> TimelineLayout {
        let diagram = TimelineParser::new().parse(input).unwrap();
        TimelineLayoutAlgorithm::new().layout(&diagram)
    }

    #[test]
    fn test_split_br() {
        assert_eq!(split_br("a<br>b"), vec!["a", "b"]);
        assert_eq!(split_br("a <br/> b"), vec!["a", "b"]);
        assert_eq!(split_br("a <BR /> b"), vec!["a", "b"]);
        assert_eq!(split_br("plain"), vec!["plain"]);
    }

    #[test]
    fn test_single_band_layout() {
        let layout = layout_of("timeline\n2002 : LinkedIn\n2004 : Facebook\n");
        assert_eq!(layout.bands.len(), 1);
        assert_eq!(layout.bands[0].columns.len(), 2);
        assert!(layout.bands[0].width <= MAX_BAND_WIDTH);
    }

    #[test]
    fn test_band_wrapping() {
        let mut input = String::from("timeline\n");
        for year in 2000..2020 {
            input.push_str(&format!("{year} : event number {year}\n"));
        }
        let layout = layout_of(&input);
        assert!(layout.bands.len() > 1, "expected wrap: {layout:?}");
        for band in &layout.bands {
            assert!(band.width <= MAX_BAND_WIDTH);
        }
        let total: usize = layout.bands.iter().map(|b| b.columns.len()).sum();
        assert_eq!(total, 20);
    }

    #[test]
    fn test_section_spans() {
        let layout = layout_of("timeline\nsection One\na : x\nb : y\nsection Two\nc : z\n");
        let band = &layout.bands[0];
        assert_eq!(band.sections.len(), 2);
        assert_eq!(band.sections[0].name, "One");
        // Section One spans columns a and b
        let expected = band.columns[1].x + band.columns[1].width - band.columns[0].x;
        assert_eq!(band.sections[0].width, expected);
        assert_eq!(band.sections[1].name, "Two");
    }

    #[test]
    fn test_long_text_wraps_to_content_width() {
        let layout =
            layout_of("timeline\n2002 : a very long event description that must wrap nicely\n");
        let col = &layout.bands[0].columns[0];
        assert!(col.events[0].len() > 1);
        for line in &col.events[0] {
            assert!(UnicodeWidthStr::width(line.as_str()) <= MAX_CONTENT_WIDTH);
        }
    }
}
