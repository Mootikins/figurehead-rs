//! Class diagram renderer
//!
//! Renders class diagrams to ASCII art (Unicode or plain ASCII character sets).

use anyhow::Result;
use unicode_width::UnicodeWidthStr;

use super::database::{ClassDatabase, HeadKind, LineStyle};
use super::layout::{
    ClassLayoutAlgorithm, ClassLayoutResult, PositionedClass, PositionedNamespace, PositionedNote,
    PositionedRelationship,
};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet};

/// Direction an arrowhead points (toward the class it touches)
#[derive(Debug, Clone, Copy)]
enum HeadDirection {
    Left,
    Right,
    Up,
    Down,
}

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

    /// Create a renderer using the given character set (ascii or unicode)
    pub fn with_charset(charset: CharacterSet) -> Self {
        Self { charset }
    }

    fn is_unicode(&self) -> bool {
        matches!(self.charset, CharacterSet::Unicode)
    }

    fn solid_h(&self) -> char {
        if self.is_unicode() {
            '─'
        } else {
            '-'
        }
    }

    fn dashed_h(&self) -> char {
        if self.is_unicode() {
            '╌'
        } else {
            '.'
        }
    }

    fn solid_v(&self) -> char {
        if self.is_unicode() {
            '│'
        } else {
            '|'
        }
    }

    fn dashed_v(&self) -> char {
        if self.is_unicode() {
            '┆'
        } else {
            ':'
        }
    }

    fn line_char(&self, line: LineStyle, horizontal: bool) -> char {
        match (line, horizontal) {
            (LineStyle::Solid, true) => self.solid_h(),
            (LineStyle::Dashed, true) => self.dashed_h(),
            (LineStyle::Solid, false) => self.solid_v(),
            (LineStyle::Dashed, false) => self.dashed_v(),
        }
    }

    /// Arrowhead glyph for a head kind pointing in a direction
    fn head_char(&self, kind: HeadKind, dir: HeadDirection) -> Option<char> {
        let unicode = self.is_unicode();
        match kind {
            HeadKind::None => None,
            HeadKind::Arrow => Some(match dir {
                HeadDirection::Left => '<',
                HeadDirection::Right => '>',
                HeadDirection::Up => '^',
                HeadDirection::Down => 'v',
            }),
            HeadKind::Triangle => Some(if unicode {
                match dir {
                    HeadDirection::Left => '◁',
                    HeadDirection::Right => '▷',
                    HeadDirection::Up => '△',
                    HeadDirection::Down => '▽',
                }
            } else {
                match dir {
                    HeadDirection::Left => '<',
                    HeadDirection::Right => '>',
                    HeadDirection::Up => '^',
                    HeadDirection::Down => 'v',
                }
            }),
            HeadKind::FilledDiamond => Some(if unicode { '◆' } else { '*' }),
            HeadKind::OpenDiamond => Some(if unicode { '◇' } else { 'o' }),
            HeadKind::Lollipop => Some(if unicode { '○' } else { 'O' }),
        }
    }

    /// Draw text centered within a given width
    fn draw_text_in_box(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        width: usize,
        text: &str,
    ) {
        let text_width = UnicodeWidthStr::width(text);
        let padding = (width.saturating_sub(text_width)) / 2;
        canvas.draw_text(x + padding, y, text);
    }

    /// Draw a class box on the canvas
    fn draw_class(&self, canvas: &mut AsciiCanvas, class: &PositionedClass) {
        let x = class.x;
        let y = class.y;
        let w = class.width;

        let chars = BoxChars::rectangle(self.charset);

        let mut cy = y;

        // Top border
        canvas.set_char(x, cy, chars.top_left);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, cy, chars.top_right);
        cy += 1;

        // Annotation (centered above the class name)
        if let Some(annotation) = &class.annotation {
            let text = if self.is_unicode() {
                format!("«{}»", annotation)
            } else {
                format!("<<{}>>", annotation)
            };
            canvas.set_char(x, cy, chars.vertical);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
            self.draw_text_in_box(canvas, x + 1, cy, w - 2, &text);
            canvas.set_char(x + w - 1, cy, chars.vertical);
            cy += 1;
        }

        // Class name (centered)
        canvas.set_char(x, cy, chars.vertical);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
        self.draw_text_in_box(canvas, x + 1, cy, w - 2, &class.display_name);
        canvas.set_char(x + w - 1, cy, chars.vertical);
        cy += 1;

        // Attributes section
        if !class.attributes.is_empty() {
            canvas.set_char(x, cy, chars.t_right);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
            canvas.set_char(x + w - 1, cy, chars.t_left);
            cy += 1;

            for attr in &class.attributes {
                canvas.set_char(x, cy, chars.vertical);
                canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
                canvas.draw_text(x + 2, cy, attr);
                canvas.set_char(x + w - 1, cy, chars.vertical);
                cy += 1;
            }
        }

        // Methods section
        if !class.methods.is_empty() {
            canvas.set_char(x, cy, chars.t_right);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
            canvas.set_char(x + w - 1, cy, chars.t_left);
            cy += 1;

            for method in &class.methods {
                canvas.set_char(x, cy, chars.vertical);
                canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
                canvas.draw_text(x + 2, cy, method);
                canvas.set_char(x + w - 1, cy, chars.vertical);
                cy += 1;
            }
        }

        // Bottom border
        canvas.set_char(x, cy, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, cy, chars.bottom_right);
    }

    /// Draw a namespace enclosure frame (double-line box with title)
    fn draw_namespace(&self, canvas: &mut AsciiCanvas, ns: &PositionedNamespace) {
        let chars = BoxChars::double(self.charset);
        let x = ns.x;
        let y = ns.y;
        let w = ns.width;
        let h = ns.height;

        // Borders
        canvas.set_char(x, y, chars.top_left);
        canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y, chars.top_right);
        for row in y + 1..y + h - 1 {
            canvas.set_char(x, row, chars.vertical);
            canvas.set_char(x + w - 1, row, chars.vertical);
        }
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);

        // Title on the top border
        let title = format!(" {} ", ns.name);
        canvas.draw_text(x + 2, y, &title);
    }

    /// Draw a note box with an optional dashed connector to its class
    fn draw_note(&self, canvas: &mut AsciiCanvas, note: &PositionedNote) {
        let chars = BoxChars::rectangle(self.charset);
        let x = note.x;
        let y = note.y;
        let w = note.width;
        let h = note.height;

        canvas.set_char(x, y, chars.top_left);
        canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y, chars.top_right);
        for (i, line) in note.lines.iter().enumerate() {
            let row = y + 1 + i;
            canvas.set_char(x, row, chars.vertical);
            canvas.draw_horizontal_line(x + 1, row, w - 2, ' ');
            canvas.draw_text(x + 2, row, line);
            canvas.set_char(x + w - 1, row, chars.vertical);
        }
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);
    }

    fn draw_note_connector(&self, canvas: &mut AsciiCanvas, note: &PositionedNote) {
        if let Some((x, top, bottom)) = note.connector {
            for row in top..bottom {
                canvas.set_char(x, row, self.dashed_v());
            }
        }
    }

    /// Draw relationship line (without arrow heads)
    fn draw_relationship_line(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let is_horizontal = rel.from_y == rel.to_y;
        let line_char = self.line_char(rel.kind.line, is_horizontal);

        if is_horizontal {
            let y = rel.from_y;
            let (left_x, right_x) = if rel.from_x < rel.to_x {
                (rel.from_x, rel.to_x)
            } else {
                (rel.to_x, rel.from_x)
            };

            for x in left_x..right_x {
                canvas.set_char(x, y, line_char);
            }
        } else {
            let x = rel.from_x;
            let (top_y, bottom_y) = if rel.from_y < rel.to_y {
                (rel.from_y, rel.to_y)
            } else {
                (rel.to_y, rel.from_y)
            };

            for y in top_y..bottom_y {
                canvas.set_char(x, y, line_char);
            }
        }
    }

    /// Draw arrow heads on both ends as dictated by the relationship kind
    fn draw_relationship_heads(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let is_horizontal = rel.from_y == rel.to_y;

        if is_horizontal {
            let y = rel.from_y;
            let from_is_left = rel.from_x < rel.to_x;
            let (left_x, right_x) = if from_is_left {
                (rel.from_x, rel.to_x)
            } else {
                (rel.to_x, rel.from_x)
            };
            let (left_head, right_head) = if from_is_left {
                (rel.kind.from_head, rel.kind.to_head)
            } else {
                (rel.kind.to_head, rel.kind.from_head)
            };

            if let Some(c) = self.head_char(left_head, HeadDirection::Left) {
                canvas.set_char(left_x, y, c);
            }
            if let Some(c) = self.head_char(right_head, HeadDirection::Right) {
                canvas.set_char(right_x.saturating_sub(1), y, c);
            }
        } else {
            let x = rel.from_x;
            let from_is_top = rel.from_y < rel.to_y;
            let (top_y, bottom_y) = if from_is_top {
                (rel.from_y, rel.to_y)
            } else {
                (rel.to_y, rel.from_y)
            };
            let (top_head, bottom_head) = if from_is_top {
                (rel.kind.from_head, rel.kind.to_head)
            } else {
                (rel.kind.to_head, rel.kind.from_head)
            };

            if let Some(c) = self.head_char(top_head, HeadDirection::Up) {
                canvas.set_char(x, top_y, c);
            }
            if let Some(c) = self.head_char(bottom_head, HeadDirection::Down) {
                canvas.set_char(x, bottom_y.saturating_sub(1), c);
            }
        }
    }

    /// Draw cardinality labels near the line endpoints
    fn draw_relationship_cardinalities(
        &self,
        canvas: &mut AsciiCanvas,
        rel: &PositionedRelationship,
    ) {
        if rel.from_cardinality.is_none() && rel.to_cardinality.is_none() {
            return;
        }
        let is_horizontal = rel.from_y == rel.to_y;

        if is_horizontal {
            let y = rel.from_y;
            let from_is_left = rel.from_x < rel.to_x;
            let (left_x, right_x) = if from_is_left {
                (rel.from_x, rel.to_x)
            } else {
                (rel.to_x, rel.from_x)
            };
            let (left_card, right_card) = if from_is_left {
                (&rel.from_cardinality, &rel.to_cardinality)
            } else {
                (&rel.to_cardinality, &rel.from_cardinality)
            };

            if let Some(card) = left_card {
                canvas.draw_text(left_x + 1, y, card);
            }
            if let Some(card) = right_card {
                let len = card.chars().count();
                let start = right_x.saturating_sub(1 + len);
                canvas.draw_text(start, y, card);
            }
        } else {
            let x = rel.from_x;
            let from_is_top = rel.from_y < rel.to_y;
            let (top_y, bottom_y) = if from_is_top {
                (rel.from_y, rel.to_y)
            } else {
                (rel.to_y, rel.from_y)
            };
            let (top_card, bottom_card) = if from_is_top {
                (&rel.from_cardinality, &rel.to_cardinality)
            } else {
                (&rel.to_cardinality, &rel.from_cardinality)
            };

            if let Some(card) = top_card {
                canvas.draw_text(x + 2, top_y, card);
            }
            if let Some(card) = bottom_card {
                canvas.draw_text(x + 2, bottom_y.saturating_sub(1), card);
            }
        }
    }

    /// Draw relationship label (drawn last so it's on top)
    fn draw_relationship_label(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        if let Some(ref label) = rel.label {
            let is_horizontal = rel.from_y == rel.to_y;

            if is_horizontal {
                let y = rel.from_y;
                let (left_x, right_x) = if rel.from_x < rel.to_x {
                    (rel.from_x, rel.to_x)
                } else {
                    (rel.to_x, rel.from_x)
                };
                let mid_x = (left_x + right_x) / 2;
                let label_start = mid_x.saturating_sub(label.chars().count() / 2);
                canvas.draw_text(label_start, y.saturating_sub(1), label);
            } else {
                // Vertical edge: draw the label beside the line at its midpoint
                let x = rel.from_x;
                let (top_y, bottom_y) = if rel.from_y < rel.to_y {
                    (rel.from_y, rel.to_y)
                } else {
                    (rel.to_y, rel.from_y)
                };
                let mid_y = (top_y + bottom_y) / 2;
                canvas.draw_text(x + 2, mid_y, label);
            }
        }
    }

    /// Render the layout to ASCII art
    pub fn render(&self, layout: &ClassLayoutResult) -> Result<String> {
        if layout.classes.is_empty() && layout.notes.is_empty() {
            return Ok(String::new());
        }

        // Add extra space for relationship lines
        let extra_height = if layout.relationships.is_empty() {
            0
        } else {
            2
        };
        let mut canvas = AsciiCanvas::new(layout.width + 1, layout.height + extra_height + 1);

        // Namespace frames behind everything else
        for ns in &layout.namespaces {
            self.draw_namespace(&mut canvas, ns);
        }

        // Relationship lines
        for rel in &layout.relationships {
            self.draw_relationship_line(&mut canvas, rel);
        }

        // Arrow heads
        for rel in &layout.relationships {
            self.draw_relationship_heads(&mut canvas, rel);
        }

        // Note connectors (before boxes so boxes overwrite crossings)
        for note in &layout.notes {
            self.draw_note_connector(&mut canvas, note);
        }

        // Class boxes on top
        for class in &layout.classes {
            self.draw_class(&mut canvas, class);
        }

        // Note boxes
        for note in &layout.notes {
            self.draw_note(&mut canvas, note);
        }

        // Cardinalities and labels last (visible on top)
        for rel in &layout.relationships {
            self.draw_relationship_cardinalities(&mut canvas, rel);
            self.draw_relationship_label(&mut canvas, rel);
        }

        Ok(canvas.to_string())
    }

    /// Convenience method to render directly from database
    pub fn render_database(&self, database: &ClassDatabase) -> Result<String> {
        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(database)?;
        self.render(&result)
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
        // Inheritance triangle points at Animal (the from/parent side, on the left)
        assert!(result.contains("│◁"));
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

        // Arrow points at Order (the to side, on the right)
        assert!(result.contains(">│"));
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

        assert!(result.contains('◁'));
        assert!(result.contains('▷'));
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

        // Both cardinalities on the line row
        let line = result.lines().find(|l| l.contains('>')).unwrap();
        assert!(line.contains('1'));
        assert!(line.contains('*'));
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
        // Dashed connector to the class
        assert!(result.contains('┆'));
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
