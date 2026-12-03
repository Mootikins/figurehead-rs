//! ER diagram renderer
//!
//! Draws the laid-out ER diagram onto an [`AsciiCanvas`], honoring the
//! configured [`CharacterSet`] (ascii vs unicode box drawing).

use tracing::{span, Level};

use super::layout::{ErLayoutResult, PlacedEntity};
use crate::core::graph::{draw_routes, EdgeGlyphs, Lines};
use crate::core::{text_cells, AsciiCanvas, BoxChars, CharacterSet};

/// ER diagram renderer
pub(crate) struct ErRenderer {
    style: CharacterSet,
}

impl ErRenderer {
    pub fn new(style: CharacterSet) -> Self {
        Self { style }
    }

    /// Render the layout to a string
    pub fn render(&self, layout: &ErLayoutResult) -> String {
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
            return String::new();
        }

        let mut canvas = AsciiCanvas::new(layout.width, layout.height);
        for entity in &layout.entities {
            self.draw_entity(&mut canvas, entity);
        }
        let routes: Vec<_> = layout.edges.iter().map(|e| e.route.clone()).collect();
        draw_routes(&mut canvas, &routes, |e| EdgeGlyphs {
            lines: if layout.edges[e].identifying {
                Lines::solid(self.style)
            } else {
                Lines::dotted(self.style)
            },
            start: None,
            end: None,
        });
        for (text, x, y) in layout.edges.iter().flat_map(|e| &e.texts) {
            canvas.draw_text(*x, *y, text);
        }
        let mut out = canvas.to_string();
        // The labels without room near their lines
        for note in &layout.footnotes {
            out.push('\n');
            out.push_str(note);
        }
        out
    }

    fn draw_entity(&self, canvas: &mut AsciiCanvas, entity: &PlacedEntity) {
        let chars = BoxChars::rectangle(self.style);
        let frame = entity.rect;
        let (x, y) = (frame.x, frame.y);
        canvas.clear_inside(frame);

        // Name header (centered)
        let name_w = text_cells(entity.display.as_str());
        let pad = (frame.w - 2).saturating_sub(name_w) / 2;
        canvas.draw_text(x + 1 + pad, y + 1, &entity.display);
        for (i, row) in entity.attr_rows.iter().enumerate() {
            canvas.draw_text(x + 2, y + 3 + i, row);
        }

        // The border covers text that is too wide for the box
        canvas.draw_frame(frame, &chars);
        if !entity.attr_rows.is_empty() {
            canvas.draw_divider(frame, y + 2, &chars);
        }
    }
}

impl Default for ErRenderer {
    fn default() -> Self {
        Self::new(CharacterSet::Unicode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::er::database::{Attribute, Cardinality, ErDatabase, Relationship};
    use crate::plugins::er::layout::layout;

    fn render_db(db: &ErDatabase, style: CharacterSet) -> String {
        let layout = layout(db);
        ErRenderer::new(style).render(&layout)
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
