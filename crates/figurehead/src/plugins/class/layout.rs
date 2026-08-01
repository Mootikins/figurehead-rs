//! Class diagram layout algorithm
//!
//! Calculates positions for class boxes in a grid layout, honoring an
//! optional direction statement, namespace groupings and notes.

use anyhow::Result;
use std::collections::HashMap;
use unicode_width::UnicodeWidthStr;

use super::database::{Class, ClassDatabase, ClassDirection, Member};

/// Positioned class box for rendering
#[derive(Debug, Clone)]
pub struct PositionedClass {
    /// Class id (used for relationship lookup)
    pub name: String,
    /// Text shown in the name compartment (label or id)
    pub display_name: String,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub annotation: Option<String>,
    pub attributes: Vec<String>,
    pub methods: Vec<String>,
}

/// Positioned relationship for rendering.
///
/// `from_*`/`to_*` are the coordinates of the connection points at the
/// `from` and `to` class respectively, so the renderer can place arrowheads
/// and cardinalities on the correct end.
#[derive(Debug, Clone)]
pub struct PositionedRelationship {
    pub from_class: String,
    pub to_class: String,
    pub kind: super::database::RelationshipKind,
    pub label: Option<String>,
    pub from_cardinality: Option<String>,
    pub to_cardinality: Option<String>,
    pub from_x: usize,
    pub from_y: usize,
    pub to_x: usize,
    pub to_y: usize,
}

/// Positioned namespace frame
#[derive(Debug, Clone)]
pub struct PositionedNamespace {
    pub name: String,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Positioned note box
#[derive(Debug, Clone)]
pub struct PositionedNote {
    pub lines: Vec<String>,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    /// Dashed connector to the attached class: (x, y_top, y_bottom)
    pub connector: Option<(usize, usize, usize)>,
}

/// Layout result containing all positioned elements
#[derive(Debug)]
pub struct ClassLayoutResult {
    pub classes: Vec<PositionedClass>,
    pub relationships: Vec<PositionedRelationship>,
    pub namespaces: Vec<PositionedNamespace>,
    pub notes: Vec<PositionedNote>,
    pub width: usize,
    pub height: usize,
}

/// Translate mermaid `~T~` generic syntax to `<T>` for display.
///
/// Port of mermaid's `parseGenericTypes` (common.ts): handles nested
/// generics (`List~List~int~~` -> `List<List<int>>`) and comma-separated
/// type parameters (`Map~K, V~` -> `Map<K, V>`).
pub fn translate_generics(input: &str) -> String {
    // Split on commas, keeping the commas as separate items
    let mut sets: Vec<String> = Vec::new();
    for (i, part) in input.split(',').enumerate() {
        if i > 0 {
            sets.push(",".to_string());
        }
        sets.push(part.to_string());
    }

    let tilde_count = |s: &str| s.matches('~').count();

    let mut output: Vec<String> = Vec::new();
    let mut i = 0;
    while i < sets.len() {
        let mut this_set = sets[i].clone();
        if this_set == "," && i > 0 && i + 1 < sets.len() {
            let previous = &sets[i - 1];
            let next = &sets[i + 1];
            if tilde_count(previous) == 1 && tilde_count(next) == 1 {
                this_set = format!("{},{}", previous, next);
                i += 1; // skip the next set since we combined it
                output.pop();
            }
        }
        output.push(process_generic_set(&this_set));
        i += 1;
    }
    output.join("")
}

fn process_generic_set(input: &str) -> String {
    let tilde_count = input.matches('~').count();
    if tilde_count <= 1 {
        return input.to_string();
    }

    let mut s = input;
    let mut has_starting_tilde = false;
    if !tilde_count.is_multiple_of(2) && s.starts_with('~') {
        s = &s[1..];
        has_starting_tilde = true;
    }

    let mut chars: Vec<char> = s.chars().collect();
    loop {
        let first = chars.iter().position(|c| *c == '~');
        let last = chars.iter().rposition(|c| *c == '~');
        match (first, last) {
            (Some(f), Some(l)) if f != l => {
                chars[f] = '<';
                chars[l] = '>';
            }
            _ => break,
        }
    }

    let mut out: String = chars.into_iter().collect();
    if has_starting_tilde {
        out.insert(0, '~');
    }
    out
}

/// Class diagram layout algorithm
pub struct ClassLayoutAlgorithm {
    box_padding: usize,
    box_spacing: usize,
    max_classes_per_row: usize,
}

struct ClassInfo<'a> {
    class: &'a Class,
    width: usize,
    height: usize,
    display_name: String,
    attrs: Vec<String>,
    methods: Vec<String>,
}

impl ClassLayoutAlgorithm {
    pub fn new() -> Self {
        Self {
            box_padding: 1,
            box_spacing: 2,
            max_classes_per_row: 3,
        }
    }

    /// Format a class member for display (mermaid-style)
    pub fn format_member(member: &Member) -> String {
        let vis = member.visibility.map(|v| v.to_char()).unwrap_or(' ');
        let suffix = member
            .classifier
            .map(|c| c.to_char().to_string())
            .unwrap_or_default();
        let name = translate_generics(&member.name);

        if member.is_method {
            let params = member
                .params
                .as_deref()
                .map(translate_generics)
                .unwrap_or_default();
            match member.member_type.as_deref() {
                Some(t) => format!(
                    "{}{}({}) : {}{}",
                    vis,
                    name,
                    params,
                    translate_generics(t),
                    suffix
                ),
                None => format!("{}{}({}){}", vis, name, params, suffix),
            }
        } else {
            match member.member_type.as_deref() {
                Some(t) => format!("{}{}: {}{}", vis, name, translate_generics(t), suffix),
                None => format!("{}{}{}", vis, name, suffix),
            }
        }
    }

    fn class_info<'a>(&self, class: &'a Class) -> ClassInfo<'a> {
        let display_name = translate_generics(class.display_name());
        let mut max_width = UnicodeWidthStr::width(display_name.as_str());

        if let Some(annotation) = &class.annotation {
            // «annotation» adds 2 characters
            max_width = max_width.max(UnicodeWidthStr::width(annotation.as_str()) + 2);
        }

        let attrs: Vec<String> = class.attributes.iter().map(Self::format_member).collect();
        let methods: Vec<String> = class.methods.iter().map(Self::format_member).collect();

        for line in attrs.iter().chain(methods.iter()) {
            max_width = max_width.max(UnicodeWidthStr::width(line.as_str()));
        }

        let width = max_width + self.box_padding * 2 + 2; // +2 for borders

        // top border + name + bottom border, plus annotation line and member sections
        let mut height = 3;
        if class.annotation.is_some() {
            height += 1;
        }
        if !class.attributes.is_empty() {
            height += 1 + class.attributes.len();
        }
        if !class.methods.is_empty() {
            height += 1 + class.methods.len();
        }

        ClassInfo {
            class,
            width,
            height,
            display_name,
            attrs,
            methods,
        }
    }

    /// Place a group of classes in a grid starting at (origin_x, origin_y)
    fn place_grid(
        &self,
        infos: Vec<ClassInfo<'_>>,
        origin_x: usize,
        origin_y: usize,
        per_row: usize,
        spacing: usize,
    ) -> Vec<PositionedClass> {
        let mut positioned = Vec::new();
        let mut x = origin_x;
        let mut y = origin_y;
        let mut row_height = 0;
        let mut classes_in_row = 0;

        for info in infos {
            if classes_in_row >= per_row {
                y += row_height + self.box_spacing;
                x = origin_x;
                row_height = 0;
                classes_in_row = 0;
            }

            positioned.push(PositionedClass {
                name: info.class.name.clone(),
                display_name: info.display_name,
                x,
                y,
                width: info.width,
                height: info.height,
                annotation: info.class.annotation.clone(),
                attributes: info.attrs,
                methods: info.methods,
            });

            x += info.width + spacing;
            row_height = row_height.max(info.height);
            classes_in_row += 1;
        }

        positioned
    }

    /// Layout the diagram
    pub fn layout(&self, database: &ClassDatabase) -> Result<ClassLayoutResult> {
        let classes = database.classes();

        if classes.is_empty() && database.notes().is_empty() {
            return Ok(ClassLayoutResult {
                classes: Vec::new(),
                relationships: Vec::new(),
                namespaces: Vec::new(),
                notes: Vec::new(),
                width: 0,
                height: 0,
            });
        }

        // Horizontal spacing between boxes must fit cardinality and edge labels
        let mut spacing = self.box_spacing;
        for rel in database.relationships() {
            let from_len = rel
                .from_cardinality
                .as_deref()
                .map(|c| c.chars().count())
                .unwrap_or(0);
            let to_len = rel
                .to_cardinality
                .as_deref()
                .map(|c| c.chars().count())
                .unwrap_or(0);
            if from_len + to_len > 0 {
                spacing = spacing.max(from_len + to_len + 4);
            }
            if let Some(label) = &rel.label {
                spacing = spacing.max(label.chars().count() + 2);
            }
        }

        // Direction handling: LR/RL flow in one row, TB/BT in one column.
        // Default remains the compact 3-per-row grid.
        let direction = database.direction();
        let per_row = match direction {
            Some(ClassDirection::LR) | Some(ClassDirection::RL) => usize::MAX,
            Some(ClassDirection::TB) | Some(ClassDirection::BT) => 1,
            None => self.max_classes_per_row,
        };
        let reversed = matches!(
            direction,
            Some(ClassDirection::RL) | Some(ClassDirection::BT)
        );

        // Group classes: ungrouped first, then one group per namespace
        let mut ns_of: HashMap<&str, usize> = HashMap::new();
        for (idx, ns) in database.namespaces().iter().enumerate() {
            for class in &ns.classes {
                ns_of.insert(class.as_str(), idx);
            }
        }

        let mut positioned: Vec<PositionedClass> = Vec::new();
        let mut ns_boxes: Vec<PositionedNamespace> = Vec::new();
        let mut y_cursor = 0usize;
        let mut total_width = 0usize;
        let mut placed_any = false;

        let place_group = |group: Vec<&Class>,
                           ns_name: Option<&str>,
                           y_cursor: &mut usize,
                           total_width: &mut usize,
                           placed_any: &mut bool,
                           positioned: &mut Vec<PositionedClass>,
                           ns_boxes: &mut Vec<PositionedNamespace>| {
            if group.is_empty() {
                return;
            }
            let mut infos: Vec<ClassInfo> = group.iter().map(|c| self.class_info(c)).collect();
            if reversed {
                infos.reverse();
            }

            let (origin_x, origin_y) = if ns_name.is_some() {
                (2, *y_cursor + 1)
            } else {
                (0, *y_cursor)
            };

            let placed = self.place_grid(infos, origin_x, origin_y, per_row, spacing);
            let max_x_end = placed.iter().map(|c| c.x + c.width).max().unwrap_or(0);
            let max_y_end = placed.iter().map(|c| c.y + c.height).max().unwrap_or(0);

            if let Some(name) = ns_name {
                let title_width = UnicodeWidthStr::width(name) + 6;
                let frame_width = (max_x_end + 2).max(title_width);
                let frame_height = max_y_end - *y_cursor + 1;
                ns_boxes.push(PositionedNamespace {
                    name: name.to_string(),
                    x: 0,
                    y: *y_cursor,
                    width: frame_width,
                    height: frame_height,
                });
                *total_width = (*total_width).max(frame_width);
                *y_cursor = *y_cursor + frame_height + self.box_spacing;
            } else {
                *total_width = (*total_width).max(max_x_end);
                *y_cursor = max_y_end + self.box_spacing;
            }
            *placed_any = true;
            positioned.extend(placed);
        };

        let ungrouped: Vec<&Class> = classes
            .iter()
            .filter(|c| !ns_of.contains_key(c.name.as_str()))
            .collect();
        place_group(
            ungrouped,
            None,
            &mut y_cursor,
            &mut total_width,
            &mut placed_any,
            &mut positioned,
            &mut ns_boxes,
        );

        for ns in database.namespaces() {
            let members: Vec<&Class> = ns
                .classes
                .iter()
                .filter_map(|name| database.get_class(name))
                .collect();
            place_group(
                members,
                Some(ns.name.as_str()),
                &mut y_cursor,
                &mut total_width,
                &mut placed_any,
                &mut positioned,
                &mut ns_boxes,
            );
        }

        let mut total_height = if placed_any {
            y_cursor.saturating_sub(self.box_spacing)
        } else {
            0
        };

        // Position relationships between classes
        let mut positioned_relationships = Vec::new();
        for rel in database.relationships() {
            let from_class = positioned.iter().find(|c| c.name == rel.from);
            let to_class = positioned.iter().find(|c| c.name == rel.to);

            if let (Some(from), Some(to)) = (from_class, to_class) {
                let same_row = from.y == to.y;

                let (from_pt, to_pt) = if same_row && from.name != to.name {
                    // Horizontal: connect facing edges
                    let (left, right) = if from.x < to.x {
                        (from, to)
                    } else {
                        (to, from)
                    };
                    let y = left.y + left.height / 2;
                    let left_pt = (left.x + left.width, y);
                    let right_pt = (right.x, y);
                    if from.x < to.x {
                        (left_pt, right_pt)
                    } else {
                        (right_pt, left_pt)
                    }
                } else {
                    // Vertical: connect bottom of top class to top of bottom class
                    let (top, bottom) = if from.y < to.y {
                        (from, to)
                    } else {
                        (to, from)
                    };
                    let x = top.x + top.width / 2;
                    let top_pt = (x, top.y + top.height);
                    let bottom_pt = (x, bottom.y);
                    if from.y < to.y {
                        (top_pt, bottom_pt)
                    } else {
                        (bottom_pt, top_pt)
                    }
                };

                positioned_relationships.push(PositionedRelationship {
                    from_class: rel.from.clone(),
                    to_class: rel.to.clone(),
                    kind: rel.kind,
                    label: rel.label.clone(),
                    from_cardinality: rel.from_cardinality.clone(),
                    to_cardinality: rel.to_cardinality.clone(),
                    from_x: from_pt.0,
                    from_y: from_pt.1,
                    to_x: to_pt.0,
                    to_y: to_pt.1,
                });
            }
        }

        // Position notes in a band below the diagram
        let mut positioned_notes = Vec::new();
        if !database.notes().is_empty() {
            let base_y = if total_height > 0 {
                total_height + 2
            } else {
                0
            };
            let mut x_cursor = 0usize;
            let mut max_note_height = 0usize;

            for note in database.notes() {
                let text_width = note
                    .lines
                    .iter()
                    .map(|l| UnicodeWidthStr::width(l.as_str()))
                    .max()
                    .unwrap_or(0);
                let width = text_width + self.box_padding * 2 + 2;
                let height = note.lines.len() + 2;

                let mut x = x_cursor;
                let mut connector = None;
                if let Some(target) = note
                    .for_class
                    .as_deref()
                    .and_then(|name| positioned.iter().find(|c| c.name == name))
                {
                    x = x_cursor.max(target.x);
                    let cx = (target.x + target.width / 2).clamp(x + 1, x + width - 2);
                    connector = Some((cx, target.y + target.height, base_y));
                }

                positioned_notes.push(PositionedNote {
                    lines: note.lines.clone(),
                    x,
                    y: base_y,
                    width,
                    height,
                    connector,
                });

                x_cursor = x + width + self.box_spacing;
                max_note_height = max_note_height.max(height);
                total_width = total_width.max(x + width);
            }

            total_height = base_y + max_note_height;
        }

        Ok(ClassLayoutResult {
            classes: positioned,
            relationships: positioned_relationships,
            namespaces: ns_boxes,
            notes: positioned_notes,
            width: total_width,
            height: total_height,
        })
    }
}

impl Default for ClassLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{Class, Classifier};
    use super::super::database::{Member, Visibility};
    use super::*;

    #[test]
    fn test_empty_layout() {
        let db = ClassDatabase::new();
        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.classes.len(), 0);
        assert_eq!(result.width, 0);
        assert_eq!(result.height, 0);
    }

    #[test]
    fn test_single_class() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.classes.len(), 1);
        assert_eq!(result.classes[0].name, "Animal");
        assert_eq!(result.classes[0].x, 0);
        assert_eq!(result.classes[0].y, 0);
    }

    #[test]
    fn test_class_with_members() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("Person");
        class.add_attribute(
            Member::attribute("name")
                .with_visibility(Visibility::Public)
                .with_type("string"),
        );
        class.add_method(Member::method("greet").with_visibility(Visibility::Public));
        db.add_class(class).unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.classes.len(), 1);
        assert_eq!(result.classes[0].attributes.len(), 1);
        assert_eq!(result.classes[0].methods.len(), 1);
    }

    #[test]
    fn test_multiple_classes_grid() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_class(Class::new("C")).unwrap();
        db.add_class(Class::new("D")).unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.classes.len(), 4);
        // First 3 on first row
        assert_eq!(result.classes[0].y, result.classes[1].y);
        assert_eq!(result.classes[1].y, result.classes[2].y);
        // 4th on second row
        assert!(result.classes[3].y > result.classes[0].y);
    }

    #[test]
    fn test_direction_lr_single_row() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_class(Class::new("C")).unwrap();
        db.add_class(Class::new("D")).unwrap();
        db.set_direction(ClassDirection::LR);

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        // All classes on one row
        assert!(result.classes.iter().all(|c| c.y == result.classes[0].y));
    }

    #[test]
    fn test_direction_tb_single_column() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.set_direction(ClassDirection::TB);

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.classes[0].x, result.classes[1].x);
        assert!(result.classes[1].y > result.classes[0].y);
    }

    #[test]
    fn test_class_width_accommodates_members() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("X");
        class.add_attribute(
            Member::attribute("veryLongAttributeName").with_type("VeryLongTypeName"),
        );
        db.add_class(class).unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert!(result.classes[0].width > 20);
    }

    #[test]
    fn test_format_member() {
        let formatted = ClassLayoutAlgorithm::format_member(
            &Member::attribute("name")
                .with_visibility(Visibility::Public)
                .with_type("string"),
        );
        assert_eq!(formatted, "+name: string");

        let method = ClassLayoutAlgorithm::format_member(
            &Member::method("calc")
                .with_visibility(Visibility::Private)
                .with_params("")
                .with_classifier(Classifier::Abstract),
        );
        assert_eq!(method, "-calc()*");
    }

    #[test]
    fn test_format_member_with_params_and_return() {
        let method = ClassLayoutAlgorithm::format_member(
            &Member::method("deposit")
                .with_visibility(Visibility::Public)
                .with_params("amount")
                .with_type("bool"),
        );
        assert_eq!(method, "+deposit(amount) : bool");
    }

    #[test]
    fn test_translate_generics() {
        assert_eq!(translate_generics("List~int~"), "List<int>");
        assert_eq!(translate_generics("List~List~int~~"), "List<List<int>>");
        assert_eq!(translate_generics("Map~K, V~"), "Map<K, V>");
        assert_eq!(translate_generics("plain"), "plain");
    }

    #[test]
    fn test_namespace_frame() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Triangle")).unwrap();
        db.add_class(Class::new("Other")).unwrap();
        db.add_class_to_namespace("BaseShapes", "Triangle");

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.namespaces.len(), 1);
        let frame = &result.namespaces[0];
        let triangle = result
            .classes
            .iter()
            .find(|c| c.name == "Triangle")
            .unwrap();
        // Class is inside frame bounds
        assert!(triangle.x > frame.x);
        assert!(triangle.y > frame.y);
        assert!(triangle.x + triangle.width < frame.x + frame.width);
        assert!(triangle.y + triangle.height <= frame.y + frame.height);
    }

    #[test]
    fn test_note_layout() {
        use super::super::database::Note;

        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Duck")).unwrap();
        db.add_note(Note {
            lines: vec!["can fly".to_string(), "can swim".to_string()],
            for_class: Some("Duck".to_string()),
        });

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.notes.len(), 1);
        let note = &result.notes[0];
        assert!(note.connector.is_some());
        assert_eq!(note.height, 4);
    }

    // =========================================================================
    // Relationship layout tests
    // =========================================================================

    #[test]
    fn test_relationship_positioning() {
        use super::super::database::{Relationship, RelationshipKind};

        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();
        db.add_class(Class::new("Dog")).unwrap();
        db.add_relationship(Relationship::new(
            "Animal",
            "Dog",
            RelationshipKind::INHERITANCE,
        ))
        .unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.relationships.len(), 1);
        let rel = &result.relationships[0];
        assert_eq!(rel.from_class, "Animal");
        assert_eq!(rel.to_class, "Dog");
        assert_eq!(rel.kind, RelationshipKind::INHERITANCE);
    }

    #[test]
    fn test_relationship_coordinates() {
        use super::super::database::{Relationship, RelationshipKind};

        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_relationship(Relationship::new("A", "B", RelationshipKind::ASSOCIATION))
            .unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        let rel = &result.relationships[0];
        let class_a = result.classes.iter().find(|c| c.name == "A").unwrap();
        let class_b = result.classes.iter().find(|c| c.name == "B").unwrap();

        // Same row: from-end at right edge of A, to-end at left edge of B
        assert_eq!(rel.from_x, class_a.x + class_a.width);
        assert_eq!(rel.from_y, class_a.y + class_a.height / 2);
        assert_eq!(rel.to_x, class_b.x);
        assert_eq!(rel.to_y, class_b.y + class_b.height / 2);
    }

    #[test]
    fn test_relationship_with_label() {
        use super::super::database::{Relationship, RelationshipKind};

        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Order")).unwrap();
        db.add_relationship(
            Relationship::new("Customer", "Order", RelationshipKind::ASSOCIATION)
                .with_label("places"),
        )
        .unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.relationships[0].label, Some("places".to_string()));
    }

    #[test]
    fn test_cardinality_widens_spacing() {
        use super::super::database::{Relationship, RelationshipKind};

        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Student")).unwrap();
        db.add_class(Class::new("Course")).unwrap();
        db.add_relationship(
            Relationship::new("Student", "Course", RelationshipKind::ASSOCIATION)
                .with_from_cardinality("1")
                .with_to_cardinality("1..*"),
        )
        .unwrap();

        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        let student = result.classes.iter().find(|c| c.name == "Student").unwrap();
        let course = result.classes.iter().find(|c| c.name == "Course").unwrap();
        // Gap must fit "1" + "1..*" + line/arrow chars
        assert!(course.x - (student.x + student.width) >= 9);
    }
}
