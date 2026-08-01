//! C4 diagram data model
//!
//! Holds the parsed representation of a C4 diagram: the diagram variant,
//! optional title, a tree of boundaries/elements, and a flat list of
//! relationships (relationships are global in mermaid's C4 model, no matter
//! where they appear in the source).

/// Which of the five C4 chart variants is being drawn
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum C4Type {
    #[default]
    Context,
    Container,
    Component,
    Dynamic,
    Deployment,
}

impl C4Type {
    /// Map a diagram header keyword to a C4 type
    pub fn from_keyword(word: &str) -> Option<Self> {
        match word {
            "C4Context" => Some(C4Type::Context),
            "C4Container" => Some(C4Type::Container),
            "C4Component" => Some(C4Type::Component),
            "C4Dynamic" => Some(C4Type::Dynamic),
            "C4Deployment" => Some(C4Type::Deployment),
            _ => None,
        }
    }
}

/// Base class of a C4 element
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementClass {
    Person,
    System,
    Container,
    Component,
}

impl ElementClass {
    /// True if the element type takes a `techn` positional argument
    /// (Container/Component families: `(alias, label, ?techn, ?descr)`).
    pub fn has_techn(&self) -> bool {
        matches!(self, ElementClass::Container | ElementClass::Component)
    }

    fn as_str(&self) -> &'static str {
        match self {
            ElementClass::Person => "person",
            ElementClass::System => "system",
            ElementClass::Container => "container",
            ElementClass::Component => "component",
        }
    }
}

/// Db/Queue flavor of an element
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ElementVariant {
    #[default]
    Plain,
    Db,
    Queue,
}

/// A C4 element (Person, System, Container, Component and their variants)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct C4Element {
    pub alias: String,
    pub label: String,
    pub techn: Option<String>,
    pub descr: Option<String>,
    pub class: ElementClass,
    pub variant: ElementVariant,
    pub external: bool,
}

impl C4Element {
    /// The `<<type>>` marker text shown inside the element box,
    /// e.g. `<<person>>`, `<<external system db>>`, `<<container: Java>>`.
    pub fn type_marker(&self) -> String {
        let mut name = String::new();
        if self.external {
            name.push_str("external ");
        }
        name.push_str(self.class.as_str());
        match self.variant {
            ElementVariant::Plain => {}
            ElementVariant::Db => name.push_str(" db"),
            ElementVariant::Queue => name.push_str(" queue"),
        }
        match &self.techn {
            Some(t) if !t.is_empty() => format!("<<{}: {}>>", name, t),
            _ => format!("<<{}>>", name),
        }
    }
}

/// Kind of a boundary/grouping construct
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryKind {
    /// `Boundary(alias, label, ?type)`
    Generic,
    /// `Enterprise_Boundary(alias, label)`
    Enterprise,
    /// `System_Boundary(alias, label)`
    System,
    /// `Container_Boundary(alias, label)`
    Container,
    /// `Deployment_Node`/`Node`/`Node_L`/`Node_R` `(alias, label, ?type, ?descr)`
    Node,
}

/// A boundary (or deployment node) enclosing child items
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct C4Boundary {
    pub alias: String,
    pub label: String,
    /// Explicit type argument (generic boundaries, deployment nodes)
    pub boundary_type: Option<String>,
    pub kind: BoundaryKind,
    pub children: Vec<C4Item>,
}

impl C4Boundary {
    /// Caption shown in the boundary frame, e.g. `BankBoundary0 [enterprise]`
    pub fn caption(&self) -> String {
        let type_text = match (&self.boundary_type, self.kind) {
            (Some(t), _) if !t.is_empty() => Some(t.clone()),
            (_, BoundaryKind::Enterprise) => Some("enterprise".to_string()),
            (_, BoundaryKind::System) => Some("system".to_string()),
            (_, BoundaryKind::Container) => Some("container".to_string()),
            _ => None,
        };
        match type_text {
            Some(t) => format!("{} [{}]", self.label, t),
            None => self.label.clone(),
        }
    }
}

/// One node in the boundary/element tree
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum C4Item {
    Element(C4Element),
    Boundary(C4Boundary),
}

/// A relationship between two elements
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct C4Rel {
    pub from: String,
    pub to: String,
    pub label: String,
    pub techn: Option<String>,
    pub bidirectional: bool,
}

impl C4Rel {
    /// Display text for the relationship label: `label [techn]`
    pub fn display_label(&self) -> String {
        match &self.techn {
            Some(t) if !t.is_empty() => format!("{} [{}]", self.label, t),
            _ => self.label.clone(),
        }
    }
}

/// Complete parsed C4 diagram
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct C4Diagram {
    pub c4_type: C4Type,
    pub title: Option<String>,
    pub items: Vec<C4Item>,
    pub rels: Vec<C4Rel>,
}

impl C4Diagram {
    /// Total number of elements in the tree (for logging/tests)
    pub fn element_count(&self) -> usize {
        fn count(items: &[C4Item]) -> usize {
            items
                .iter()
                .map(|item| match item {
                    C4Item::Element(_) => 1,
                    C4Item::Boundary(b) => count(&b.children),
                })
                .sum()
        }
        count(&self.items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(class: ElementClass, variant: ElementVariant, external: bool) -> C4Element {
        C4Element {
            alias: "a".into(),
            label: "A".into(),
            techn: None,
            descr: None,
            class,
            variant,
            external,
        }
    }

    #[test]
    fn type_marker_basic() {
        let el = element(ElementClass::Person, ElementVariant::Plain, false);
        assert_eq!(el.type_marker(), "<<person>>");
    }

    #[test]
    fn type_marker_external_db() {
        let el = element(ElementClass::System, ElementVariant::Db, true);
        assert_eq!(el.type_marker(), "<<external system db>>");
    }

    #[test]
    fn type_marker_with_techn() {
        let mut el = element(ElementClass::Container, ElementVariant::Plain, false);
        el.techn = Some("Java, Spring MVC".into());
        assert_eq!(el.type_marker(), "<<container: Java, Spring MVC>>");
    }

    #[test]
    fn boundary_caption() {
        let b = C4Boundary {
            alias: "b0".into(),
            label: "BankBoundary0".into(),
            boundary_type: None,
            kind: BoundaryKind::Enterprise,
            children: vec![],
        };
        assert_eq!(b.caption(), "BankBoundary0 [enterprise]");

        let node = C4Boundary {
            alias: "dn".into(),
            label: "bigbank-db01".into(),
            boundary_type: Some("Ubuntu 16.04 LTS".into()),
            kind: BoundaryKind::Node,
            children: vec![],
        };
        assert_eq!(node.caption(), "bigbank-db01 [Ubuntu 16.04 LTS]");
    }

    #[test]
    fn rel_display_label() {
        let rel = C4Rel {
            from: "a".into(),
            to: "b".into(),
            label: "Uses".into(),
            techn: Some("SMTP".into()),
            bidirectional: false,
        };
        assert_eq!(rel.display_label(), "Uses [SMTP]");
    }

    #[test]
    fn element_count_recursive() {
        let diagram = C4Diagram {
            items: vec![
                C4Item::Element(element(ElementClass::Person, ElementVariant::Plain, false)),
                C4Item::Boundary(C4Boundary {
                    alias: "b".into(),
                    label: "B".into(),
                    boundary_type: None,
                    kind: BoundaryKind::System,
                    children: vec![C4Item::Element(element(
                        ElementClass::System,
                        ElementVariant::Plain,
                        false,
                    ))],
                }),
            ],
            ..Default::default()
        };
        assert_eq!(diagram.element_count(), 2);
    }
}
