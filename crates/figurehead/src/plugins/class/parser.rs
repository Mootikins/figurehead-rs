//! Class diagram parser
//!
//! Parses class diagram syntax into the database using chumsky.

use super::chumsky_parser::{ChumskyClassParser, ParsedMember, Statement};
use super::database::{ClassDatabase, ClassDirection, Member, Note, Relationship};
use crate::core::Parser;
use anyhow::Result;
use tracing::warn;

/// Class diagram parser using chumsky
pub struct ClassParser {
    chumsky: ChumskyClassParser,
}

impl ClassParser {
    pub fn new() -> Self {
        Self {
            chumsky: ChumskyClassParser::new(),
        }
    }

    fn to_db_member(member: ParsedMember) -> Member {
        Member {
            visibility: member.visibility,
            name: member.name,
            params: member.params,
            member_type: member.member_type,
            classifier: member.classifier,
            is_method: member.is_method,
        }
    }

    /// Split note text on `<br>` variants into separate lines
    fn split_note_lines(text: &str) -> Vec<String> {
        text.replace("<br/>", "\n")
            .replace("<br />", "\n")
            .replace("<br>", "\n")
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    fn apply_statements(
        statements: Vec<Statement>,
        database: &mut ClassDatabase,
        namespace: Option<&str>,
    ) -> Result<()> {
        for statement in statements {
            match statement {
                Statement::Class(parsed_class) => {
                    // Duplicate class statements merge into a single class
                    let class = database.get_or_create_class(&parsed_class.name);
                    if let Some(label) = parsed_class.label {
                        class.label = Some(label);
                    }
                    if let Some(annotation) = parsed_class.annotation {
                        class.annotation = Some(annotation);
                    }
                    for member in parsed_class.members {
                        let db_member = Self::to_db_member(member);
                        if db_member.is_method {
                            class.add_method(db_member);
                        } else {
                            class.add_attribute(db_member);
                        }
                    }
                    if let Some(ns) = namespace {
                        database.add_class_to_namespace(ns, &parsed_class.name);
                    }
                }
                Statement::Relationship(parsed_rel) => {
                    database.get_or_create_class(&parsed_rel.from);
                    database.get_or_create_class(&parsed_rel.to);

                    let mut rel =
                        Relationship::new(parsed_rel.from, parsed_rel.to, parsed_rel.kind);
                    if let Some(label) = parsed_rel.label {
                        rel = rel.with_label(label);
                    }
                    if let Some(card) = parsed_rel.from_cardinality {
                        rel = rel.with_from_cardinality(card);
                    }
                    if let Some(card) = parsed_rel.to_cardinality {
                        rel = rel.with_to_cardinality(card);
                    }
                    database.add_relationship(rel)?;
                }
                Statement::Member { class, member } => {
                    let db_member = Self::to_db_member(member);
                    let class = database.get_or_create_class(&class);
                    if db_member.is_method {
                        class.add_method(db_member);
                    } else {
                        class.add_attribute(db_member);
                    }
                }
                Statement::Annotation { class, text } => {
                    database.get_or_create_class(&class).annotation = Some(text);
                }
                Statement::Note(note) => {
                    database.add_note(Note {
                        lines: Self::split_note_lines(&note.text),
                        for_class: note.for_class,
                    });
                }
                Statement::Direction(dir) => match ClassDirection::parse(&dir) {
                    Some(direction) => database.set_direction(direction),
                    None => warn!(direction = %dir, "Ignoring unknown direction"),
                },
                Statement::Namespace { name, statements } => {
                    database.ensure_namespace(&name);
                    Self::apply_statements(statements, database, Some(&name))?;
                }
                Statement::Ignored => {}
            }
        }
        Ok(())
    }
}

impl Default for ClassParser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser<ClassDatabase> for ClassParser {
    fn parse(&self, input: &str, database: &mut ClassDatabase) -> Result<()> {
        let statements = self.chumsky.parse_diagram(input)?;
        Self::apply_statements(statements, database, None)
    }

    fn name(&self) -> &'static str {
        "class"
    }

    fn version(&self) -> &'static str {
        "0.3.0" // Bumped for mermaid parity work
    }

    fn can_parse(&self, input: &str) -> bool {
        let lower = input.to_lowercase();
        lower.contains("classdiagram") || lower.contains("class ")
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{Classifier, HeadKind, LineStyle, RelationshipKind, Visibility};
    use super::*;

    #[test]
    fn test_parse_empty_class() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    class Animal", &mut db)
            .unwrap();

        assert_eq!(db.class_count(), 1);
        assert_eq!(db.classes()[0].name, "Animal");
    }

    #[test]
    fn test_parse_class_with_body() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Animal {
        +name: string
        -age: int
    }"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.class_count(), 1);
        let class = &db.classes()[0];
        assert_eq!(class.name, "Animal");
        assert_eq!(class.attributes.len(), 2);
        assert_eq!(class.attributes[0].name, "name");
        assert_eq!(class.attributes[0].visibility, Some(Visibility::Public));
        assert_eq!(class.attributes[0].member_type, Some("string".to_string()));
    }

    #[test]
    fn test_parse_methods() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Animal {
        +eat()
        +sleep(): void
        #digest()*
    }"#;

        parser.parse(input, &mut db).unwrap();

        let class = &db.classes()[0];
        assert_eq!(class.methods.len(), 3);
        assert_eq!(class.methods[0].name, "eat");
        assert!(class.methods[0].is_method);
        assert_eq!(class.methods[1].member_type, Some("void".to_string()));
        assert_eq!(class.methods[2].classifier, Some(Classifier::Abstract));
    }

    #[test]
    fn test_parse_method_params() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = "classDiagram\n    class Account {\n        +deposit(amount)\n    }";
        parser.parse(input, &mut db).unwrap();

        let method = &db.classes()[0].methods[0];
        assert_eq!(method.params, Some("amount".to_string()));
    }

    #[test]
    fn test_parse_space_form_return_type_no_phantom_attribute() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = "classDiagram\n    class Account {\n        +deposit(amount) bool\n    }";
        parser.parse(input, &mut db).unwrap();

        let class = &db.classes()[0];
        assert!(class.attributes.is_empty(), "no phantom attribute");
        assert_eq!(class.methods.len(), 1);
        assert_eq!(class.methods[0].member_type, Some("bool".to_string()));
    }

    #[test]
    fn test_parse_all_visibility() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Test {
        +public
        -private
        #protected
        ~package
    }"#;

        parser.parse(input, &mut db).unwrap();

        let attrs = &db.classes()[0].attributes;
        assert_eq!(attrs[0].visibility, Some(Visibility::Public));
        assert_eq!(attrs[1].visibility, Some(Visibility::Private));
        assert_eq!(attrs[2].visibility, Some(Visibility::Protected));
        assert_eq!(attrs[3].visibility, Some(Visibility::Package));
    }

    #[test]
    fn test_parse_static_method() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Util {
        +getInstance()$
    }"#;

        parser.parse(input, &mut db).unwrap();

        let method = &db.classes()[0].methods[0];
        assert_eq!(method.classifier, Some(Classifier::Static));
    }

    #[test]
    fn test_parse_multiple_classes() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Animal {
        +name
    }
    class Dog {
        +breed
    }"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.class_count(), 2);
        assert_eq!(db.classes()[0].name, "Animal");
        assert_eq!(db.classes()[1].name, "Dog");
    }

    #[test]
    fn test_duplicate_class_statements_merge() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Animal
    Animal <|-- Dog
    class Animal {
        +age
    }"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.class_count(), 2);
        let animal = db.get_class("Animal").unwrap();
        assert_eq!(animal.attributes.len(), 1);
    }

    #[test]
    fn test_colon_member_statements() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = "classDiagram\n    Animal : +int age\n    Animal : +isMammal()";
        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.class_count(), 1);
        let animal = db.get_class("Animal").unwrap();
        assert_eq!(animal.attributes.len(), 1);
        assert_eq!(animal.methods.len(), 1);
    }

    #[test]
    fn test_parse_note_statements() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = "classDiagram\n    class Duck\n    note for Duck \"can fly<br>can swim\"\n    note \"general note\"";
        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.notes().len(), 2);
        assert_eq!(db.notes()[0].lines, vec!["can fly", "can swim"]);
        assert_eq!(db.notes()[0].for_class, Some("Duck".to_string()));
        assert!(db.notes()[1].for_class.is_none());
    }

    #[test]
    fn test_parse_direction_statement() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    direction RL\n    class A", &mut db)
            .unwrap();

        assert_eq!(db.direction(), Some(ClassDirection::RL));
    }

    #[test]
    fn test_parse_namespace_statement() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    namespace BaseShapes {
        class Triangle
        class Rectangle {
            double width
        }
    }"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.class_count(), 2);
        assert_eq!(db.namespaces().len(), 1);
        assert_eq!(db.namespaces()[0].classes.len(), 2);
        let rect = db.get_class("Rectangle").unwrap();
        assert_eq!(rect.attributes.len(), 1);
    }

    // =========================================================================
    // Relationship parsing tests
    // =========================================================================

    #[test]
    fn test_parse_inheritance() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Animal <|-- Dog", &mut db)
            .unwrap();

        assert_eq!(db.class_count(), 2);
        assert_eq!(db.relationship_count(), 1);
        let rel = &db.relationships()[0];
        assert_eq!(rel.from, "Animal");
        assert_eq!(rel.to, "Dog");
        assert_eq!(rel.kind, RelationshipKind::INHERITANCE);
    }

    #[test]
    fn test_parse_composition() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Person *-- Heart", &mut db)
            .unwrap();

        assert_eq!(db.relationship_count(), 1);
        let rel = &db.relationships()[0];
        assert_eq!(rel.kind, RelationshipKind::COMPOSITION);
    }

    #[test]
    fn test_parse_aggregation() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Library o-- Book", &mut db)
            .unwrap();

        let rel = &db.relationships()[0];
        assert_eq!(rel.kind, RelationshipKind::AGGREGATION);
    }

    #[test]
    fn test_parse_association() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Student --> Course", &mut db)
            .unwrap();

        let rel = &db.relationships()[0];
        assert_eq!(rel.kind, RelationshipKind::ASSOCIATION);
    }

    #[test]
    fn test_parse_dependency() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Client ..> Service", &mut db)
            .unwrap();

        let rel = &db.relationships()[0];
        assert_eq!(rel.kind, RelationshipKind::DEPENDENCY);
    }

    #[test]
    fn test_parse_realization() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Shape ..|> Drawable", &mut db)
            .unwrap();

        let rel = &db.relationships()[0];
        assert_eq!(rel.kind, RelationshipKind::REALIZATION);
    }

    #[test]
    fn test_parse_reversed_relationships() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    classA --|> classB
    classG <-- classH"#;
        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.relationship_count(), 2);
        assert_eq!(db.relationships()[0].kind.to_head, HeadKind::Triangle);
        assert_eq!(db.relationships()[1].kind.from_head, HeadKind::Arrow);
        assert_eq!(db.relationships()[1].kind.line, LineStyle::Solid);
    }

    #[test]
    fn test_parse_cardinalities() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse(
                "classDiagram\n    Student \"1\" --> \"1..*\" Course : enrolls",
                &mut db,
            )
            .unwrap();

        let rel = &db.relationships()[0];
        assert_eq!(rel.from_cardinality, Some("1".to_string()));
        assert_eq!(rel.to_cardinality, Some("1..*".to_string()));
        assert_eq!(rel.label, Some("enrolls".to_string()));
    }

    #[test]
    fn test_parse_relationship_with_label() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        parser
            .parse("classDiagram\n    Customer --> Order : places", &mut db)
            .unwrap();

        let rel = &db.relationships()[0];
        assert_eq!(rel.label, Some("places".to_string()));
    }

    #[test]
    fn test_parse_mixed_classes_and_relationships() {
        let parser = ClassParser::new();
        let mut db = ClassDatabase::new();

        let input = r#"classDiagram
    class Animal {
        +name: string
    }
    class Dog {
        +breed: string
    }
    Animal <|-- Dog"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.class_count(), 2);
        assert_eq!(db.relationship_count(), 1);
    }
}
