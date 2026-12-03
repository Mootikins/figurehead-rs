//! Class diagram renderer
//!
//! Draws the class boxes, the namespace frames, the notes, the routes of
//! the relationships with their heads, and the labels.

use anyhow::Result;

use super::database::{ClassDatabase, HeadKind, LineStyle};
use super::layout::{layout, ClassLayoutResult, PositionedClass, PositionedNote};
use crate::core::graph::{draw_routes, with_footnotes, EdgeGlyphs, Lines, Mark};
use crate::core::{text_cells, AsciiCanvas, BoxChars, CharacterSet};

/// Class diagram renderer
pub struct ClassRenderer {
    charset: CharacterSet,
}

impl ClassRenderer {
    pub fn new() -> Self {
        Self {
            charset: CharacterSet::Unicode,
        }
    }

    pub fn with_charset(charset: CharacterSet) -> Self {
        Self { charset }
    }

    fn is_unicode(&self) -> bool {
        matches!(self.charset, CharacterSet::Unicode)
    }

    /// The mark of a head kind
    fn head(&self, kind: HeadKind) -> Option<Mark> {
        let unicode = self.is_unicode();
        // Indexed by the side of the box: top, right, bottom, left
        let arrow = Mark::of(['^', '>', 'v', '<']);
        match kind {
            HeadKind::None => None,
            HeadKind::Arrow => Some(arrow),
            HeadKind::Triangle if unicode => Some(Mark::of(['△', '▷', '▽', '◁'])),
            HeadKind::Triangle => Some(arrow),
            HeadKind::FilledDiamond => Some(Mark::same(if unicode { '◆' } else { '*' })),
            HeadKind::OpenDiamond => Some(Mark::same(if unicode { '◇' } else { 'o' })),
            HeadKind::Lollipop => Some(Mark::same(if unicode { '○' } else { 'O' })),
        }
    }

    /// Draw text centered within a given width
    fn draw_text_in_box(canvas: &mut AsciiCanvas, x: usize, y: usize, width: usize, text: &str) {
        let text_width = text_cells(text);
        let padding = (width.saturating_sub(text_width)) / 2;
        canvas.draw_text(x + padding, y, text);
    }

    /// Draw a class box on the canvas
    fn draw_class(&self, canvas: &mut AsciiCanvas, class: &PositionedClass) {
        let chars = BoxChars::rectangle(self.charset);
        let frame = class.rect;
        let (x, inner) = (frame.x, frame.w - 2);
        let mut cy = frame.y + 1;
        canvas.clear_inside(frame);

        // Annotation (centered above the class name)
        if let Some(annotation) = &class.annotation {
            let text = if self.is_unicode() {
                format!("«{}»", annotation)
            } else {
                format!("<<{}>>", annotation)
            };
            Self::draw_text_in_box(canvas, x + 1, cy, inner, &text);
            cy += 1;
        }

        // Class name (centered)
        Self::draw_text_in_box(canvas, x + 1, cy, inner, &class.display_name);
        cy += 1;

        let mut dividers = Vec::new();
        for members in [&class.attributes, &class.methods] {
            if members.is_empty() {
                continue;
            }
            dividers.push(cy);
            cy += 1;
            for member in members {
                canvas.draw_text(x + 2, cy, member);
                cy += 1;
            }
        }

        // The border covers text that is too wide for the box
        canvas.draw_frame(frame, &chars);
        for y in dividers {
            canvas.draw_divider(frame, y, &chars);
        }
    }

    /// Draw a note box
    fn draw_note(&self, canvas: &mut AsciiCanvas, note: &PositionedNote) {
        let chars = BoxChars::rectangle(self.charset);
        let frame = note.rect;
        canvas.clear_inside(frame);
        for (i, line) in note.lines.iter().enumerate() {
            canvas.draw_text(frame.x + 2, frame.y + 1 + i, line);
        }
        // The border covers text that is too wide for the box
        canvas.draw_frame(frame, &chars);
    }

    /// Render the layout to text
    pub(crate) fn render(&self, layout: &ClassLayoutResult) -> String {
        if layout.classes.is_empty() && layout.notes.is_empty() {
            return String::new();
        }
        let mut canvas = AsciiCanvas::new(layout.width, layout.height);
        // Namespace frames (double lines) with the title on the top border
        let double = BoxChars::double(self.charset);
        for ns in &layout.namespaces {
            canvas.draw_frame(ns.rect, &double);
            canvas.draw_text(ns.title.x, ns.title.y, &format!(" {} ", ns.name));
        }
        for class in &layout.classes {
            self.draw_class(&mut canvas, class);
        }
        for note in &layout.notes {
            self.draw_note(&mut canvas, note);
        }
        let routes: Vec<_> = layout.edges.iter().map(|e| e.route.clone()).collect();
        draw_routes(&mut canvas, &routes, |e| {
            let edge = &layout.edges[e];
            EdgeGlyphs {
                lines: match edge.line {
                    LineStyle::Solid => Lines::solid(self.charset),
                    LineStyle::Dashed => Lines::dotted(self.charset),
                },
                start: self.head(edge.heads.0),
                end: self.head(edge.heads.1),
            }
        });
        for (text, x, y) in &layout.texts {
            canvas.draw_text(*x, *y, text);
        }
        with_footnotes(canvas.to_string(), &layout.footnotes)
    }

    /// Lay out and render a class diagram
    pub fn render_database(&self, database: &ClassDatabase) -> Result<String> {
        Ok(self.render(&layout(database)))
    }
}

impl Default for ClassRenderer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{
        Class, Classifier, Member, Note, Relationship, RelationshipKind, Visibility,
    };
    use super::*;

    #[test]
    fn test_render_empty() {
        let db = ClassDatabase::new();
        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();
        assert_eq!(result, "");
    }

    #[test]
    fn test_render_simple_class() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains("┌"));
        assert!(result.contains("└"));
    }

    #[test]
    fn test_render_ascii_charset() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();

        let renderer = ClassRenderer::with_charset(CharacterSet::Ascii);
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains('+'));
        assert!(!result.contains('┌'));
    }

    #[test]
    fn test_render_class_with_attributes() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("Person");
        class.add_attribute(
            Member::attribute("name")
                .with_visibility(Visibility::Public)
                .with_type("string"),
        );
        class.add_attribute(
            Member::attribute("age")
                .with_visibility(Visibility::Private)
                .with_type("int"),
        );
        db.add_class(class).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Person"));
        assert!(result.contains("+name: string"));
        assert!(result.contains("-age: int"));
        // Has separator
        assert!(result.contains("├"));
    }

    #[test]
    fn test_render_class_with_methods() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("Animal");
        class.add_attribute(Member::attribute("name").with_visibility(Visibility::Public));
        class.add_method(
            Member::method("eat")
                .with_visibility(Visibility::Public)
                .with_params(""),
        );
        class.add_method(
            Member::method("digest")
                .with_visibility(Visibility::Protected)
                .with_params("")
                .with_classifier(Classifier::Abstract),
        );
        db.add_class(class).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("+eat()"));
        assert!(result.contains("#digest()*"));
    }

    #[test]
    fn test_render_annotation() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Shape").with_annotation("interface"))
            .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("«interface»"));
        assert!(result.contains("Shape"));
        // Annotation line appears above the class name
        let annotation_line = result
            .lines()
            .position(|l| l.contains("«interface»"))
            .unwrap();
        let name_line = result.lines().position(|l| l.contains("Shape")).unwrap();
        assert!(annotation_line < name_line);
    }

    #[test]
    fn test_render_class_label() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal").with_label("Animal with a label"))
            .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal with a label"));
    }

    #[test]
    fn test_render_multiple_classes() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();
        db.add_class(Class::new("Dog")).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains("Dog"));
    }

    #[test]
    fn test_box_structure() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("X");
        class.add_attribute(Member::attribute("a"));
        class.add_method(Member::method("m").with_params(""));
        db.add_class(class).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Should have top border, name, separator, attr, separator, method, bottom border
        let lines: Vec<_> = result.lines().collect();
        assert!(lines.len() >= 7);
        assert!(lines[0].starts_with('┌'));
        assert!(lines[lines.len() - 1].starts_with('└'));
    }

    // =========================================================================
    // Relationship rendering tests
    // =========================================================================

    #[test]
    fn test_render_inheritance() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();
        db.add_class(Class::new("Dog")).unwrap();
        db.add_relationship(Relationship::new(
            "Animal",
            "Dog",
            RelationshipKind::INHERITANCE,
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains("Dog"));
        // The inheritance triangle points at Animal (the parent, above Dog)
        assert!(result.contains('△'), "{result}");
    }

    #[test]
    fn test_render_composition() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Person")).unwrap();
        db.add_class(Class::new("Heart")).unwrap();
        db.add_relationship(Relationship::new(
            "Person",
            "Heart",
            RelationshipKind::COMPOSITION,
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Filled diamond at the Person (from) side
        assert!(result.contains('◆'));
    }

    #[test]
    fn test_render_association_arrow_at_target() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Order")).unwrap();
        db.add_relationship(Relationship::new(
            "Customer",
            "Order",
            RelationshipKind::ASSOCIATION,
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // The arrow points at Order (the target, below Customer)
        assert!(result.contains('v'), "{result}");
    }

    #[test]
    fn test_render_two_way() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_relationship(Relationship::new(
            "A",
            "B",
            RelationshipKind::new(HeadKind::Triangle, HeadKind::Triangle, LineStyle::Solid),
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // One triangle at each end
        assert!(result.contains('△') && result.contains('▽'), "{result}");
    }

    #[test]
    fn test_render_relationship_with_label() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Order")).unwrap();
        db.add_relationship(
            Relationship::new("Customer", "Order", RelationshipKind::ASSOCIATION)
                .with_label("places"),
        )
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("places"));
    }

    #[test]
    fn test_render_cardinalities() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Ticket")).unwrap();
        db.add_relationship(
            Relationship::new("Customer", "Ticket", RelationshipKind::ASSOCIATION)
                .with_from_cardinality("1")
                .with_to_cardinality("*"),
        )
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Each cardinality stands near its end
        let row = |c: char| result.lines().position(|l| l.contains(c)).unwrap();
        assert!(row('1') < row('*'), "{result}");
    }

    #[test]
    fn test_render_vertical_label() {
        let mut db = ClassDatabase::new();
        // Force different rows (4 classes, 3 per row)
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_class(Class::new("C")).unwrap();
        db.add_class(Class::new("D")).unwrap();
        db.add_relationship(
            Relationship::new("A", "D", RelationshipKind::ASSOCIATION).with_label("owns"),
        )
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("owns"));
    }

    #[test]
    fn test_render_note() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Duck")).unwrap();
        db.add_note(Note {
            lines: vec!["can fly".to_string(), "can swim".to_string()],
            for_class: Some("Duck".to_string()),
        });

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("can fly"));
        assert!(result.contains("can swim"));
        // A dotted connector to the class
        assert!(result.contains('┄') || result.contains('┆'), "{result}");
    }

    #[test]
    fn test_render_namespace_frame() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Triangle")).unwrap();
        db.add_class_to_namespace("BaseShapes", "Triangle");

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("BaseShapes"));
        assert!(result.contains('╔'));
        assert!(result.contains('╚'));
        assert!(result.contains("Triangle"));
    }
}
