//! ER diagram renderer
//!
//! Draws the laid-out ER diagram onto an [`AsciiCanvas`], honoring the
//! configured [`CharacterSet`] (ascii vs unicode box drawing).

use anyhow::Result;
use tracing::{span, Level};
use unicode_width::UnicodeWidthStr;

use super::layout::{ErLayoutResult, JunctionSide, PlacedEdge, PlacedEntity};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet};

/// Line drawing characters for relationship edges
struct EdgeChars {
    horizontal: char,
    vertical: char,
    corner_tl: char,
    corner_tr: char,
    corner_bl: char,
    corner_br: char,
    junction_top: char,
    junction_bottom: char,
    junction_left: char,
    junction_right: char,
}

impl EdgeChars {
    fn new(style: CharacterSet, identifying: bool) -> Self {
        match style {
            CharacterSet::Ascii | CharacterSet::Compact => Self {
                horizontal: if identifying { '-' } else { '.' },
                vertical: if identifying { '|' } else { ':' },
                corner_tl: '+',
                corner_tr: '+',
                corner_bl: '+',
                corner_br: '+',
                junction_top: '+',
                junction_bottom: '+',
                junction_left: '+',
                junction_right: '+',
            },
            _ => Self {
                horizontal: if identifying { '─' } else { '╌' },
                vertical: if identifying { '│' } else { '┆' },
                corner_tl: '┌',
                corner_tr: '┐',
                corner_bl: '└',
                corner_br: '┘',
                junction_top: '┴',
                junction_bottom: '┬',
                junction_left: '┤',
                junction_right: '├',
            },
        }
    }
}

/// ER diagram renderer
pub struct ErRenderer {
    style: CharacterSet,
}

impl ErRenderer {
    pub fn new(style: CharacterSet) -> Self {
        Self { style }
    }

    /// Render the layout to a string
    pub fn render(&self, layout: &ErLayoutResult) -> Result<String> {
        let render_span = span!(
            Level::INFO,
            "er_render",
            entities = layout.entities.len(),
            edges = layout.edges.len(),
            width = layout.width,
            height = layout.height
        );
        let _enter = render_span.enter();

        if layout.entities.is_empty() {
            return Ok(String::new());
        }

        let mut canvas = AsciiCanvas::new(layout.width + 1, layout.height + 1);

        for edge in &layout.edges {
            self.draw_edge_line(&mut canvas, edge);
        }
        for entity in &layout.entities {
            self.draw_entity(&mut canvas, entity);
        }
        for edge in &layout.edges {
            self.draw_edge_decorations(&mut canvas, edge);
        }

        Ok(canvas.to_string())
    }

    fn draw_entity(&self, canvas: &mut AsciiCanvas, entity: &PlacedEntity) {
        let chars = BoxChars::rectangle(self.style);
        let x = entity.x;
        let w = entity.width;
        let mut cy = entity.y;

        // Top border
        canvas.set_char(x, cy, chars.top_left);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, cy, chars.top_right);
        cy += 1;

        // Name header (centered)
        canvas.set_char(x, cy, chars.vertical);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
        let name_w = UnicodeWidthStr::width(entity.display.as_str());
        let pad = (w - 2).saturating_sub(name_w) / 2;
        canvas.draw_text(x + 1 + pad, cy, &entity.display);
        canvas.set_char(x + w - 1, cy, chars.vertical);
        cy += 1;

        // Attribute rows
        if !entity.attr_rows.is_empty() {
            canvas.set_char(x, cy, chars.t_right);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
            canvas.set_char(x + w - 1, cy, chars.t_left);
            cy += 1;

            for row in &entity.attr_rows {
                canvas.set_char(x, cy, chars.vertical);
                canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
                canvas.draw_text(x + 2, cy, row);
                canvas.set_char(x + w - 1, cy, chars.vertical);
                cy += 1;
            }
        }

        // Filler rows if layout stretched the box (e.g. for edge ports)
        let bottom = entity.y + entity.height - 1;
        while cy < bottom {
            canvas.set_char(x, cy, chars.vertical);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
            canvas.set_char(x + w - 1, cy, chars.vertical);
            cy += 1;
        }

        // Bottom border
        canvas.set_char(x, cy, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, cy, chars.bottom_right);
    }

    fn draw_edge_line(&self, canvas: &mut AsciiCanvas, edge: &PlacedEdge) {
        let chars = EdgeChars::new(self.style, edge.identifying);

        // Dedupe consecutive identical points
        let mut pts: Vec<(usize, usize)> = Vec::with_capacity(edge.points.len());
        for &p in &edge.points {
            if pts.last() != Some(&p) {
                pts.push(p);
            }
        }
        if pts.len() < 2 {
            return;
        }

        let cross = match self.style {
            CharacterSet::Ascii | CharacterSet::Compact => '+',
            _ => '┼',
        };
        let is_vertical_line = |c: char| matches!(c, '│' | '┆' | '|' | ':');
        let is_horizontal_line = |c: char| matches!(c, '─' | '╌' | '-' | '.');

        // Draw segments, marking crossings with other edges
        for pair in pts.windows(2) {
            let (x1, y1) = pair[0];
            let (x2, y2) = pair[1];
            if y1 == y2 {
                let (lo, hi) = (x1.min(x2), x1.max(x2));
                for x in lo..=hi {
                    let existing = canvas.get_char(x, y1);
                    if is_vertical_line(existing) || existing == cross {
                        canvas.set_char(x, y1, cross);
                    } else {
                        canvas.set_char(x, y1, chars.horizontal);
                    }
                }
            } else {
                let (lo, hi) = (y1.min(y2), y1.max(y2));
                for y in lo..=hi {
                    let existing = canvas.get_char(x1, y);
                    if is_horizontal_line(existing) || existing == cross {
                        canvas.set_char(x1, y, cross);
                    } else {
                        canvas.set_char(x1, y, chars.vertical);
                    }
                }
            }
        }

        // Corner characters at interior vertices where direction changes
        for window in pts.windows(3) {
            let (px, py) = window[0];
            let (cx, cy) = window[1];
            let (nx, ny) = window[2];
            let d_in = direction(px, py, cx, cy);
            let d_out = direction(cx, cy, nx, ny);
            if let Some(c) = corner_char(&chars, d_in, d_out) {
                canvas.set_char(cx, cy, c);
            }
        }
    }

    fn draw_edge_decorations(&self, canvas: &mut AsciiCanvas, edge: &PlacedEdge) {
        let chars = EdgeChars::new(self.style, edge.identifying);
        for &(jx, jy, side) in &edge.junctions {
            let c = match side {
                JunctionSide::Top => chars.junction_top,
                JunctionSide::Bottom => chars.junction_bottom,
                JunctionSide::Left => chars.junction_left,
                JunctionSide::Right => chars.junction_right,
            };
            canvas.set_char(jx, jy, c);
        }
        for (text, x, y) in &edge.texts {
            canvas.draw_text(*x, *y, text);
        }
    }
}

impl Default for ErRenderer {
    fn default() -> Self {
        Self::new(CharacterSet::Unicode)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

fn direction(x1: usize, y1: usize, x2: usize, y2: usize) -> Dir {
    if y1 == y2 {
        if x2 > x1 {
            Dir::Right
        } else {
            Dir::Left
        }
    } else if y2 > y1 {
        Dir::Down
    } else {
        Dir::Up
    }
}

fn corner_char(chars: &EdgeChars, d_in: Dir, d_out: Dir) -> Option<char> {
    match (d_in, d_out) {
        (Dir::Down, Dir::Right) | (Dir::Left, Dir::Up) => Some(chars.corner_bl),
        (Dir::Down, Dir::Left) | (Dir::Right, Dir::Up) => Some(chars.corner_br),
        (Dir::Up, Dir::Right) | (Dir::Left, Dir::Down) => Some(chars.corner_tl),
        (Dir::Up, Dir::Left) | (Dir::Right, Dir::Down) => Some(chars.corner_tr),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::er::database::{Attribute, Cardinality, ErDatabase, Relationship};
    use crate::plugins::er::layout::ErLayoutAlgorithm;

    fn render_db(db: &ErDatabase, style: CharacterSet) -> String {
        let layout = ErLayoutAlgorithm::new().layout(db).unwrap();
        ErRenderer::new(style).render(&layout).unwrap()
    }

    #[test]
    fn test_render_empty() {
        let db = ErDatabase::new();
        assert_eq!(render_db(&db, CharacterSet::Unicode), "");
    }

    #[test]
    fn test_render_single_entity_unicode() {
        let mut db = ErDatabase::new();
        db.ensure_entity("CUSTOMER");
        let out = render_db(&db, CharacterSet::Unicode);
        assert!(out.contains("CUSTOMER"));
        assert!(out.contains('┌'));
        assert!(out.contains('└'));
    }

    #[test]
    fn test_render_single_entity_ascii() {
        let mut db = ErDatabase::new();
        db.ensure_entity("CUSTOMER");
        let out = render_db(&db, CharacterSet::Ascii);
        assert!(out.contains("CUSTOMER"));
        assert!(out.contains('+'));
        assert!(out.contains('-'));
        assert!(!out.contains('┌'), "ascii output must not contain unicode");
    }

    #[test]
    fn test_render_attributes_with_separator() {
        let mut db = ErDatabase::new();
        db.add_attributes(
            "CAR",
            vec![Attribute {
                attr_type: "string".into(),
                name: "make".into(),
                keys: vec!["PK".into()],
                comment: Some("note".into()),
            }],
        );
        let out = render_db(&db, CharacterSet::Unicode);
        assert!(out.contains("CAR"));
        assert!(out.contains("string make PK \"note\""));
        assert!(out.contains('├'), "expected header separator");
    }

    #[test]
    fn test_render_relationship_markers_and_label() {
        let mut db = ErDatabase::new();
        db.add_relationship(Relationship {
            from: "CUSTOMER".into(),
            to: "ORDER".into(),
            from_card: Cardinality::ExactlyOne,
            to_card: Cardinality::ZeroOrMore,
            identifying: true,
            label: Some("places".into()),
        });
        let out = render_db(&db, CharacterSet::Unicode);
        assert!(out.contains("places"));
        assert!(out.contains("1"));
        assert!(out.contains("0..N"));
        assert!(out.contains('│') || out.contains('─'));
    }

    #[test]
    fn test_render_non_identifying_dashed() {
        let mut db = ErDatabase::new();
        db.add_relationship(Relationship {
            from: "PERSON".into(),
            to: "CAR".into(),
            from_card: Cardinality::OneOrMore,
            to_card: Cardinality::OneOrMore,
            identifying: false,
            label: Some("driver".into()),
        });
        let out = render_db(&db, CharacterSet::Unicode);
        assert!(
            out.contains('┆') || out.contains('╌'),
            "expected dashed line chars in:\n{}",
            out
        );
    }

    #[test]
    fn test_render_non_identifying_dashed_ascii() {
        let mut db = ErDatabase::new();
        db.add_relationship(Relationship {
            from: "PERSON".into(),
            to: "CAR".into(),
            from_card: Cardinality::OneOrMore,
            to_card: Cardinality::OneOrMore,
            identifying: false,
            label: None,
        });
        let out = render_db(&db, CharacterSet::Ascii);
        assert!(
            out.contains(':') || out.contains('.'),
            "expected ascii dashed chars in:\n{}",
            out
        );
    }
}
