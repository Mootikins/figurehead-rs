//! ER diagram database
//!
//! Stores entities, attributes, and relationships parsed from an
//! `erDiagram` definition.

use std::collections::HashMap;

/// Cardinality of one end of a relationship
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cardinality {
    /// `|o` / `o|` — zero or one
    ZeroOrOne,
    /// `||` — exactly one
    ExactlyOne,
    /// `}o` / `o{` — zero or more
    ZeroOrMore,
    /// `}|` / `|{` — one or more
    OneOrMore,
}

impl Cardinality {
    /// Text marker used in ASCII rendering since crow's feet don't map to text
    pub fn marker(self) -> &'static str {
        match self {
            Cardinality::ZeroOrOne => "0..1",
            Cardinality::ExactlyOne => "1",
            Cardinality::ZeroOrMore => "0..N",
            Cardinality::OneOrMore => "1..N",
        }
    }
}

/// Diagram orientation from the `direction` statement
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErDirection {
    /// Top to bottom (default)
    #[default]
    TB,
    /// Bottom to top
    BT,
    /// Left to right
    LR,
    /// Right to left
    RL,
}

/// A single attribute row inside an entity block
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// Data type, e.g. `string`, `string(99)`, `string[]`, `type~T~`
    pub attr_type: String,
    /// Attribute name (may start with `*`)
    pub name: String,
    /// Key constraints: any of `PK`, `FK`, `UK`
    pub keys: Vec<String>,
    /// Optional quoted comment
    pub comment: Option<String>,
}

/// An entity (table) in the diagram
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    /// Identifier used in statements
    pub name: String,
    /// Display alias from `id[Alias]` syntax
    pub alias: Option<String>,
    /// Attribute rows
    pub attributes: Vec<Attribute>,
}

impl Entity {
    /// The name shown in the rendered diagram (alias wins over id)
    pub fn display_name(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
}

/// A relationship between two entities
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relationship {
    /// First entity (left side of the statement)
    pub from: String,
    /// Second entity (right side of the statement)
    pub to: String,
    /// Cardinality marker at the `from` end
    pub from_card: Cardinality,
    /// Cardinality marker at the `to` end
    pub to_card: Cardinality,
    /// `--` (solid line) vs `..` (dashed line)
    pub identifying: bool,
    /// Relationship label after the colon
    pub label: Option<String>,
}

/// Database of parsed ER diagram data
#[derive(Debug, Default)]
pub struct ErDatabase {
    entities: Vec<Entity>,
    index: HashMap<String, usize>,
    relationships: Vec<Relationship>,
    direction: ErDirection,
}

impl ErDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Get or create an entity by name, returning its index
    pub fn ensure_entity(&mut self, name: &str) -> usize {
        if let Some(&idx) = self.index.get(name) {
            return idx;
        }
        let idx = self.entities.len();
        self.entities.push(Entity {
            name: name.to_string(),
            alias: None,
            attributes: Vec::new(),
        });
        self.index.insert(name.to_string(), idx);
        idx
    }

    /// Set the display alias for an entity
    pub fn set_alias(&mut self, name: &str, alias: String) {
        let idx = self.ensure_entity(name);
        self.entities[idx].alias = Some(alias);
    }

    /// Append attributes to an entity
    pub fn add_attributes(&mut self, name: &str, attrs: Vec<Attribute>) {
        let idx = self.ensure_entity(name);
        self.entities[idx].attributes.extend(attrs);
    }

    /// Add a relationship, ensuring both endpoints exist
    pub fn add_relationship(&mut self, rel: Relationship) {
        self.ensure_entity(&rel.from);
        self.ensure_entity(&rel.to);
        self.relationships.push(rel);
    }

    pub fn set_direction(&mut self, direction: ErDirection) {
        self.direction = direction;
    }

    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    pub fn relationships(&self) -> &[Relationship] {
        &self.relationships
    }

    pub fn direction(&self) -> ErDirection {
        self.direction
    }

    pub fn entity_index(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ensure_entity_dedupes() {
        let mut db = ErDatabase::new();
        let a = db.ensure_entity("CUSTOMER");
        let b = db.ensure_entity("CUSTOMER");
        assert_eq!(a, b);
        assert_eq!(db.entities().len(), 1);
    }

    #[test]
    fn test_add_relationship_creates_entities() {
        let mut db = ErDatabase::new();
        db.add_relationship(Relationship {
            from: "A".into(),
            to: "B".into(),
            from_card: Cardinality::ExactlyOne,
            to_card: Cardinality::ZeroOrMore,
            identifying: true,
            label: Some("has".into()),
        });
        assert_eq!(db.entities().len(), 2);
        assert_eq!(db.relationships().len(), 1);
    }

    #[test]
    fn test_alias_display_name() {
        let mut db = ErDatabase::new();
        db.ensure_entity("p");
        db.set_alias("p", "Person".into());
        assert_eq!(db.entities()[0].display_name(), "Person");
    }

    #[test]
    fn test_attributes_merge() {
        let mut db = ErDatabase::new();
        let attr = |n: &str| Attribute {
            attr_type: "string".into(),
            name: n.into(),
            keys: vec![],
            comment: None,
        };
        db.add_attributes("A", vec![attr("x")]);
        db.add_attributes("A", vec![attr("y")]);
        assert_eq!(db.entities()[0].attributes.len(), 2);
    }

    #[test]
    fn test_cardinality_markers() {
        assert_eq!(Cardinality::ExactlyOne.marker(), "1");
        assert_eq!(Cardinality::ZeroOrOne.marker(), "0..1");
        assert_eq!(Cardinality::ZeroOrMore.marker(), "0..N");
        assert_eq!(Cardinality::OneOrMore.marker(), "1..N");
    }
}
