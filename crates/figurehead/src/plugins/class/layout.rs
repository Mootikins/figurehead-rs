//! Class diagram layout
//!
//! Builds a graph of the class boxes, the notes, the namespaces and the
//! relationships for the graph core. The core places the boxes, routes the
//! lines and places the multiplicities and the labels.

use tracing::debug;

use super::database::{Class, ClassDatabase, ClassDirection, HeadKind, LineStyle, Member};
use crate::core::graph::{
    self, End, Graph, Group, GroupFlow, GroupId, Item, MarkKind, Marks, NodeId, Route, Side, Sides,
    Size, Spacing, StyleClass,
};
use crate::core::{text_cells, Direction, Rect};

/// The space between a box border and its text
const BOX_PADDING: usize = 1;

/// The gaps between boxes. A label that needs more room makes its gap grow.
const SPACING: Spacing = Spacing {
    node_gap: 4,
    rank_gap: 4,
    padding: 1,
};

/// The line style keys of the core: a solid line, a dashed line, and the
/// dashed connector of a note
const SOLID: StyleClass = StyleClass(0);
const DASHED: StyleClass = StyleClass(1);
const NOTE_LINK: StyleClass = StyleClass(2);

/// Positioned class box for rendering
#[derive(Debug, Clone)]
pub(crate) struct PositionedClass {
    pub display_name: String,
    pub rect: Rect,
    pub annotation: Option<String>,
    pub attributes: Vec<String>,
    pub methods: Vec<String>,
}

/// A positioned namespace frame
#[derive(Debug, Clone)]
pub(crate) struct PositionedNamespace {
    pub name: String,
    pub rect: Rect,
    /// The cells of the title, on the top border
    pub title: Rect,
}

/// A positioned note box
#[derive(Debug, Clone)]
pub(crate) struct PositionedNote {
    pub lines: Vec<String>,
    pub rect: Rect,
}

/// A routed edge: a relationship or the connector of a note
#[derive(Debug, Clone)]
pub(crate) struct PositionedEdge {
    pub route: Option<Route>,
    pub line: LineStyle,
    pub heads: (HeadKind, HeadKind),
}

/// Complete layout result
#[derive(Debug, Clone)]
pub(crate) struct ClassLayoutResult {
    pub classes: Vec<PositionedClass>,
    pub namespaces: Vec<PositionedNamespace>,
    pub notes: Vec<PositionedNote>,
    pub edges: Vec<PositionedEdge>,
    /// The labels to draw, with the cells of their first characters
    pub texts: Vec<(String, usize, usize)>,
    /// The labels that stand in a list below the drawing: `[n] text`
    pub footnotes: Vec<String>,
    /// Each layout failure: the part and the reason
    pub problems: Vec<(String, String)>,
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

/// Format a class member for display (mermaid-style)
pub(crate) fn format_member(member: &Member) -> String {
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

/// The display name, the member lines and the size of a class box
fn class_box(class: &Class) -> (String, Vec<String>, Vec<String>, Size) {
    let display_name = translate_generics(class.display_name());
    let mut max_width = text_cells(display_name.as_str());
    if let Some(annotation) = &class.annotation {
        // «annotation» adds 2 characters
        max_width = max_width.max(text_cells(annotation.as_str()) + 2);
    }
    let attrs: Vec<String> = class.attributes.iter().map(format_member).collect();
    let methods: Vec<String> = class.methods.iter().map(format_member).collect();
    for line in attrs.iter().chain(methods.iter()) {
        max_width = max_width.max(text_cells(line.as_str()));
    }
    let width = max_width + BOX_PADDING * 2 + 2;
    // Top border + name + bottom border, plus annotation line and member sections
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
    (display_name, attrs, methods, Size::new(width, height))
}

/// The ports on the left and the right side of a class box of height `h`:
/// the largest section between the divider rows, so that a line does not
/// meet the border on a divider (`┼`). The rows that a box grows go to its
/// last section.
fn side_span(class: &Class, h: usize) -> graph::Span {
    let header = 2 + usize::from(class.annotation.is_some());
    let mut dividers = Vec::new();
    if !class.attributes.is_empty() || !class.methods.is_empty() {
        dividers.push(header);
    }
    if !class.attributes.is_empty() && !class.methods.is_empty() {
        dividers.push(header + 1 + class.attributes.len());
    }
    // The sections between the top border, the dividers and the bottom
    // border; the largest one, one cell away from a corner if it can be.
    let bounds: Vec<usize> = std::iter::once(0)
        .chain(dividers)
        .chain(std::iter::once(h.saturating_sub(1)))
        .collect();
    let (start, end) = bounds
        .windows(2)
        .map(|w| (w[0] + 1, w[1]))
        .max_by_key(|&(a, b)| (b.saturating_sub(a), a))
        .unwrap_or((1, h.saturating_sub(1)));
    let (inner_start, inner_end) = (start.max(2), end.min(h.saturating_sub(2)));
    if inner_end > inner_start {
        graph::Span {
            start: inner_start,
            end: inner_end,
        }
    } else {
        graph::Span { start, end }
    }
}

/// The mark kind of a head: each kind of head has its own, so that two
/// routes share a mark cell only with the same head
fn mark(head: HeadKind) -> Option<MarkKind> {
    match head {
        HeadKind::None => None,
        HeadKind::Arrow => Some(MarkKind(1)),
        HeadKind::Triangle => Some(MarkKind(2)),
        HeadKind::FilledDiamond => Some(MarkKind(3)),
        HeadKind::OpenDiamond => Some(MarkKind(4)),
        HeadKind::Lollipop => Some(MarkKind(5)),
    }
}

/// The size of a label of one line, with one space at each side
fn text_size(text: &str) -> Size {
    Size::new(text_cells(text) + 2, 1)
}

/// Lay out a class diagram on the graph core
pub(crate) fn layout(database: &ClassDatabase) -> ClassLayoutResult {
    let classes = database.classes();
    let notes = database.notes();
    let boxes: Vec<_> = classes.iter().map(class_box).collect();
    let note_size = |lines: &[String]| {
        let w = lines
            .iter()
            .map(|l| text_cells(l.as_str()))
            .max()
            .unwrap_or(0);
        Size::new(w + BOX_PADDING * 2 + 2, lines.len() + 2)
    };
    let class_index = |name: &str| classes.iter().position(|c| c.name == name);
    // The namespace of each class: the first one that names it
    let group_of = |name: &str| {
        database
            .namespaces()
            .iter()
            .position(|ns| ns.classes.iter().any(|c| c == name))
            .map(GroupId)
    };

    let direction = match database.direction() {
        None | Some(ClassDirection::TB) => Direction::TopDown,
        Some(ClassDirection::BT) => Direction::BottomUp,
        Some(ClassDirection::LR) => Direction::LeftRight,
        Some(ClassDirection::RL) => Direction::RightLeft,
    };
    // A class with a note also has ports on the side of the note, so that
    // the connector goes straight to the note.
    let noted: Vec<bool> = classes
        .iter()
        .map(|c| {
            notes
                .iter()
                .any(|n| n.for_class.as_deref() == Some(c.name.as_str()))
        })
        .collect();
    // A class with a self relationship also has ports on its other
    // sides: a self loop has no other rank.
    let looped: Vec<bool> = classes
        .iter()
        .map(|c| {
            database
                .relationships()
                .iter()
                .any(|r| r.from == c.name && r.to == c.name)
        })
        .collect();
    let class_ports = |v: usize, size: Size| {
        let mut ports = if looped[v] {
            Sides::off_corners(size)
        } else {
            Sides::rank_sides(size, direction)
        };
        let side = side_span(&classes[v], size.h);
        if ports.left.end > ports.left.start {
            (ports.left, ports.right) = (side, side);
        }
        if noted.get(v).copied().unwrap_or(false) {
            ports.right = side;
        }
        ports
    };
    let mut nodes: Vec<graph::Node> = boxes
        .iter()
        .zip(classes)
        .enumerate()
        .map(|(v, ((_, _, _, size), class))| graph::Node {
            size: *size,
            group: group_of(&class.name),
            ports: class_ports(v, *size),
            beside: None,
        })
        .collect();
    let mut edges = Vec::new();
    let mut kinds = Vec::new();
    let mut texts = Vec::new();
    let mut names = Vec::new();
    for rel in database.relationships() {
        let (Some(from), Some(to)) = (class_index(&rel.from), class_index(&rel.to)) else {
            continue;
        };
        let label = rel.label.clone().filter(|l| !l.is_empty());
        let labels = graph::EdgeLabels {
            start: rel.from_cardinality.clone(),
            middle: label,
            end: rel.to_cardinality.clone(),
        };
        let heads = (rel.kind.from_head, rel.kind.to_head);
        // Inheritance edges into one parent share one line (the UML tree).
        let tree = heads.0 == HeadKind::Triangle || heads.1 == HeadKind::Triangle;
        edges.push(graph::Edge {
            from: End::Node(NodeId(from)),
            to: End::Node(NodeId(to)),
            labels: graph::EdgeLabels {
                start: labels.start.as_deref().map(text_size),
                middle: labels.middle.as_deref().map(text_size),
                end: labels.end.as_deref().map(text_size),
            },
            style: if rel.kind.line == LineStyle::Dashed {
                DASHED
            } else {
                SOLID
            },
            marks: Marks {
                start: mark(heads.0),
                end: mark(heads.1),
            },
            visible: true,
            alone: !tree,
        });
        kinds.push((rel.kind.line, heads));
        texts.push(labels);
        names.push(format!("{} to {}", rel.from, rel.to));
    }
    // A note of a class stands beside it, with a dashed connector.
    for note in notes {
        let target = note.for_class.as_deref().and_then(class_index);
        let v = nodes.len();
        nodes.push(graph::Node {
            size: note_size(&note.lines),
            group: target.and_then(|t| nodes[t].group),
            // The connector leaves the side that faces the class.
            ports: match target {
                Some(_) => Sides {
                    left: Sides::inside_corners(note_size(&note.lines)).left,
                    ..Sides::splat(graph::Span { start: 0, end: 0 })
                },
                None => Sides::inside_corners(note_size(&note.lines)),
            },
            beside: target.map(|t| (End::Node(NodeId(t)), Side::Right)),
        });
        if let Some(t) = target {
            edges.push(graph::Edge {
                from: End::Node(NodeId(v)),
                to: End::Node(NodeId(t)),
                labels: graph::EdgeLabels::default(),
                style: NOTE_LINK,
                marks: Marks::default(),
                visible: true,
                alone: true,
            });
            kinds.push((LineStyle::Dashed, (HeadKind::None, HeadKind::None)));
            texts.push(graph::EdgeLabels::default());
            names.push(format!("note of {}", classes[t].name));
        }
    }
    let graph = Graph {
        direction,
        nodes,
        groups: database
            .namespaces()
            .iter()
            .map(|ns| Group {
                parent: None,
                title: text_size(&ns.name),
                flow: GroupFlow::Shared,
            })
            .collect(),
        edges,
        spacing: SPACING,
    };
    let mut graph = graph;
    let out = graph::layout_widened(&mut graph, |v, size| {
        if v < classes.len() {
            class_ports(v, size)
        } else {
            Sides::inside_corners(size)
        }
    });
    graph::debug_assert_sound(&graph, &out);
    debug!(
        width = out.size.w,
        height = out.size.h,
        violations = out.violations.len(),
        "class layout done"
    );

    // Each label is padded with one space at each side.
    let placed = graph::label_texts(&out, &texts, 1);
    let node_name = |v: usize| match classes.get(v) {
        Some(c) => c.name.clone(),
        None => "a note".to_string(),
    };
    let problems = graph::problems(&out, &placed, |item| match item {
        Item::Edge(e) => names[e.0].clone(),
        Item::Node(n) => node_name(n.0),
        Item::Group(g) => format!("namespace {}", database.namespaces()[g.0].name),
    });
    let positioned = boxes
        .into_iter()
        .zip(classes)
        .zip(&out.nodes)
        .map(
            |(((display_name, attributes, methods, _), class), &rect)| PositionedClass {
                display_name,
                rect,
                annotation: class.annotation.clone(),
                attributes,
                methods,
            },
        )
        .collect();
    let positioned_notes = notes
        .iter()
        .zip(&out.nodes[classes.len()..])
        .map(|(note, &rect)| PositionedNote {
            lines: note.lines.clone(),
            rect,
        })
        .collect();
    let namespaces = database
        .namespaces()
        .iter()
        .zip(&out.groups)
        .map(|(ns, b)| PositionedNamespace {
            name: ns.name.clone(),
            rect: b.rect,
            title: b.title,
        })
        .collect();
    let edges = out
        .edges
        .into_iter()
        .zip(kinds)
        .map(|(route, (line, heads))| PositionedEdge { route, line, heads })
        .collect();
    ClassLayoutResult {
        classes: positioned,
        namespaces,
        notes: positioned_notes,
        edges,
        texts: placed.texts.into_iter().flatten().collect(),
        footnotes: placed.footnotes,
        problems,
        width: out.size.w,
        height: out.size.h,
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::Visibility;
    use super::super::database::{Classifier, Note, Relationship, RelationshipKind};
    use super::*;

    #[test]
    fn test_empty_layout() {
        let result = layout(&ClassDatabase::new());
        assert!(result.classes.is_empty());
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
        let result = layout(&db);
        assert_eq!(result.classes[0].attributes, ["+name: string"]);
        assert_eq!(result.classes[0].methods, ["+greet()"]);
        // borders, name, two dividers, two members
        assert_eq!(result.classes[0].rect.h, 7);
    }

    #[test]
    fn test_format_member() {
        let member = Member::attribute("count")
            .with_visibility(Visibility::Private)
            .with_type("int")
            .with_classifier(Classifier::Static);
        assert_eq!(format_member(&member), "-count: int$");
        let formatted = format_member(
            &Member::attribute("name")
                .with_visibility(Visibility::Public)
                .with_type("string"),
        );
        assert_eq!(formatted, "+name: string");
        let method = format_member(
            &Member::method("calc")
                .with_visibility(Visibility::Private)
                .with_params("")
                .with_classifier(Classifier::Abstract),
        );
        assert_eq!(method, "-calc()*");
    }

    #[test]
    fn test_format_member_with_params_and_return() {
        let method = format_member(
            &Member::method("deposit")
                .with_visibility(Visibility::Public)
                .with_params("amount")
                .with_type("bool"),
        );
        assert_eq!(method, "+deposit(amount) : bool");
    }

    #[test]
    fn test_class_width_accommodates_members() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("X");
        class.add_attribute(
            Member::attribute("veryLongAttributeName").with_type("VeryLongTypeName"),
        );
        db.add_class(class).unwrap();
        let result = layout(&db);
        // " veryLongAttributeName: VeryLongTypeName" (a space for the missing
        // visibility), the padding and the borders
        assert_eq!(result.classes[0].rect.w, 40 + 4);
    }

    #[test]
    fn test_translate_generics() {
        assert_eq!(translate_generics("List~int~"), "List<int>");
        assert_eq!(translate_generics("List~List~int~~"), "List<List<int>>");
        assert_eq!(translate_generics("Map~K, V~"), "Map<K, V>");
        assert_eq!(translate_generics("plain"), "plain");
    }

    fn two(direction: Option<ClassDirection>) -> ClassLayoutResult {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        if let Some(d) = direction {
            db.set_direction(d);
        }
        db.add_relationship(
            Relationship::new("A", "B", RelationshipKind::ASSOCIATION).with_label("uses"),
        )
        .unwrap();
        layout(&db)
    }

    #[test]
    fn test_directions_place_the_target_after_the_source() {
        let ab = |r: &ClassLayoutResult| (r.classes[0].rect, r.classes[1].rect);
        let (a, b) = ab(&two(None));
        assert!(b.y > a.y);
        let (a, b) = ab(&two(Some(ClassDirection::LR)));
        assert!(b.x > a.x);
        let (a, b) = ab(&two(Some(ClassDirection::BT)));
        assert!(b.y < a.y);
        let (a, b) = ab(&two(Some(ClassDirection::RL)));
        assert!(b.x < a.x);
    }

    #[test]
    fn test_relationship_has_a_route_and_a_label() {
        let result = two(None);
        assert!(result.edges[0].route.is_some());
        assert_eq!(result.texts.len(), 1);
        assert_eq!(result.texts[0].0, "uses");
        assert!(result.problems.is_empty());
    }

    #[test]
    fn test_namespace_holds_its_classes() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_class_to_namespace("Shapes", "A");
        let result = layout(&db);
        let frame = result.namespaces[0].rect;
        let a = result.classes[0].rect;
        assert!(frame.x < a.x && a.right() < frame.right());
        assert!(frame.y < a.y && a.bottom() < frame.bottom());
        assert_eq!(result.namespaces[0].title.w, "Shapes".len() + 2);
    }

    #[test]
    fn test_note_stands_beside_its_class() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_note(Note {
            lines: vec!["a note".to_string()],
            for_class: Some("A".to_string()),
        });
        let result = layout(&db);
        assert_eq!(result.notes.len(), 1);
        assert!(result.notes[0].rect.x > result.classes[0].rect.right());
        // The connector of the note
        assert!(result.edges[0].route.is_some());
    }

    /// Twenty self associations with multiplicities at both ends: the box
    /// grows for the loop ends. The limit is 1 s in a release build.
    #[test]
    fn twenty_self_associations_are_fast() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        for k in 0..20 {
            let mut rel = Relationship::new("A", "A", RelationshipKind::ASSOCIATION)
                .with_label(format!("self association {k}"));
            rel.from_cardinality = Some("1".to_string());
            rel.to_cardinality = Some("0..*".to_string());
            db.add_relationship(rel).unwrap();
        }
        let t = std::time::Instant::now();
        let result = layout(&db);
        let limit = if cfg!(debug_assertions) { 30.0 } else { 1.0 };
        assert!(t.elapsed().as_secs_f64() < limit, "{:?}", t.elapsed());
        assert!(result.edges.iter().all(|e| e.route.is_some()));
    }
}
