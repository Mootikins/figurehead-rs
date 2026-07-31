//! Requirement diagram database
//!
//! Stores requirements, elements, relationships and diagram direction parsed
//! from mermaid `requirementDiagram` markup.

/// The SysML requirement type used in a requirement block header
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequirementKind {
    Requirement,
    FunctionalRequirement,
    InterfaceRequirement,
    PerformanceRequirement,
    PhysicalRequirement,
    DesignConstraint,
}

impl RequirementKind {
    /// Canonical mermaid keyword for this requirement type
    pub fn label(&self) -> &'static str {
        match self {
            RequirementKind::Requirement => "requirement",
            RequirementKind::FunctionalRequirement => "functionalRequirement",
            RequirementKind::InterfaceRequirement => "interfaceRequirement",
            RequirementKind::PerformanceRequirement => "performanceRequirement",
            RequirementKind::PhysicalRequirement => "physicalRequirement",
            RequirementKind::DesignConstraint => "designConstraint",
        }
    }

    /// Parse a (case-insensitive) requirement type keyword
    pub fn from_keyword(word: &str) -> Option<Self> {
        let all = [
            RequirementKind::Requirement,
            RequirementKind::FunctionalRequirement,
            RequirementKind::InterfaceRequirement,
            RequirementKind::PerformanceRequirement,
            RequirementKind::PhysicalRequirement,
            RequirementKind::DesignConstraint,
        ];
        all.into_iter()
            .find(|kind| kind.label().eq_ignore_ascii_case(word))
    }
}

/// SysML risk level enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

impl RiskLevel {
    pub fn label(&self) -> &'static str {
        match self {
            RiskLevel::Low => "low",
            RiskLevel::Medium => "medium",
            RiskLevel::High => "high",
        }
    }

    pub fn from_keyword(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "low" => Some(RiskLevel::Low),
            "medium" | "med" => Some(RiskLevel::Medium),
            "high" => Some(RiskLevel::High),
            _ => None,
        }
    }
}

/// SysML verification method enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyMethod {
    Analysis,
    Inspection,
    Test,
    Demonstration,
}

impl VerifyMethod {
    pub fn label(&self) -> &'static str {
        match self {
            VerifyMethod::Analysis => "analysis",
            VerifyMethod::Inspection => "inspection",
            VerifyMethod::Test => "test",
            VerifyMethod::Demonstration => "demonstration",
        }
    }

    pub fn from_keyword(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "analysis" => Some(VerifyMethod::Analysis),
            "inspection" => Some(VerifyMethod::Inspection),
            "test" => Some(VerifyMethod::Test),
            "demonstration" => Some(VerifyMethod::Demonstration),
            _ => None,
        }
    }
}

/// A parsed requirement block
#[derive(Debug, Clone, PartialEq)]
pub struct Requirement {
    pub name: String,
    pub kind: RequirementKind,
    pub req_id: Option<String>,
    pub text: Option<String>,
    pub risk: Option<RiskLevel>,
    pub verify_method: Option<VerifyMethod>,
}

impl Requirement {
    pub fn new(name: impl Into<String>, kind: RequirementKind) -> Self {
        Self {
            name: name.into(),
            kind,
            req_id: None,
            text: None,
            risk: None,
            verify_method: None,
        }
    }
}

/// A parsed element block
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub element_type: Option<String>,
    pub doc_ref: Option<String>,
}

impl Element {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            element_type: None,
            doc_ref: None,
        }
    }
}

/// Relationship type between requirement/element nodes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationshipKind {
    Contains,
    Copies,
    Derives,
    Satisfies,
    Verifies,
    Refines,
    Traces,
}

impl RelationshipKind {
    pub fn label(&self) -> &'static str {
        match self {
            RelationshipKind::Contains => "contains",
            RelationshipKind::Copies => "copies",
            RelationshipKind::Derives => "derives",
            RelationshipKind::Satisfies => "satisfies",
            RelationshipKind::Verifies => "verifies",
            RelationshipKind::Refines => "refines",
            RelationshipKind::Traces => "traces",
        }
    }

    pub fn from_keyword(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "contains" => Some(RelationshipKind::Contains),
            "copies" => Some(RelationshipKind::Copies),
            "derives" => Some(RelationshipKind::Derives),
            "satisfies" => Some(RelationshipKind::Satisfies),
            "verifies" => Some(RelationshipKind::Verifies),
            "refines" => Some(RelationshipKind::Refines),
            "traces" => Some(RelationshipKind::Traces),
            _ => None,
        }
    }
}

/// A directed relationship: `source - kind -> target`
#[derive(Debug, Clone, PartialEq)]
pub struct Relationship {
    pub source: String,
    pub target: String,
    pub kind: RelationshipKind,
}

/// Diagram flow direction
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    TopBottom,
    BottomTop,
    LeftRight,
    RightLeft,
}

impl Direction {
    pub fn from_keyword(word: &str) -> Option<Self> {
        match word.trim().to_ascii_uppercase().as_str() {
            "TB" | "TD" => Some(Direction::TopBottom),
            "BT" => Some(Direction::BottomTop),
            "LR" => Some(Direction::LeftRight),
            "RL" => Some(Direction::RightLeft),
            _ => None,
        }
    }
}

/// A node in declaration order (requirement or element)
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Requirement(Requirement),
    Element(Element),
}

impl Node {
    pub fn name(&self) -> &str {
        match self {
            Node::Requirement(r) => &r.name,
            Node::Element(e) => &e.name,
        }
    }
}

/// Database for a requirement diagram
#[derive(Debug, Default)]
pub struct RequirementDatabase {
    nodes: Vec<Node>,
    relationships: Vec<Relationship>,
    direction: Direction,
}

impl RequirementDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a requirement node (first declaration wins, matching mermaid)
    pub fn add_requirement(&mut self, requirement: Requirement) {
        if !self.contains_node(&requirement.name) {
            self.nodes.push(Node::Requirement(requirement));
        }
    }

    /// Add an element node (first declaration wins, matching mermaid)
    pub fn add_element(&mut self, element: Element) {
        if !self.contains_node(&element.name) {
            self.nodes.push(Node::Element(element));
        }
    }

    pub fn add_relationship(&mut self, relationship: Relationship) {
        self.relationships.push(relationship);
    }

    pub fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn relationships(&self) -> &[Relationship] {
        &self.relationships
    }

    pub fn contains_node(&self, name: &str) -> bool {
        self.nodes.iter().any(|n| n.name() == name)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn relationship_count(&self) -> usize {
        self.relationships.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_requirement_kind_keywords() {
        assert_eq!(
            RequirementKind::from_keyword("requirement"),
            Some(RequirementKind::Requirement)
        );
        assert_eq!(
            RequirementKind::from_keyword("functionalrequirement"),
            Some(RequirementKind::FunctionalRequirement)
        );
        assert_eq!(
            RequirementKind::from_keyword("designConstraint"),
            Some(RequirementKind::DesignConstraint)
        );
        assert_eq!(RequirementKind::from_keyword("nonsense"), None);
    }

    #[test]
    fn test_risk_and_verify_keywords() {
        assert_eq!(RiskLevel::from_keyword("High"), Some(RiskLevel::High));
        assert_eq!(RiskLevel::from_keyword("bogus"), None);
        assert_eq!(
            VerifyMethod::from_keyword("Demonstration"),
            Some(VerifyMethod::Demonstration)
        );
        assert_eq!(VerifyMethod::from_keyword("bogus"), None);
    }

    #[test]
    fn test_relationship_keywords() {
        for word in [
            "contains",
            "copies",
            "derives",
            "satisfies",
            "verifies",
            "refines",
            "traces",
        ] {
            assert!(RelationshipKind::from_keyword(word).is_some());
        }
        assert_eq!(RelationshipKind::from_keyword("links"), None);
    }

    #[test]
    fn test_duplicate_nodes_first_wins() {
        let mut db = RequirementDatabase::new();
        let mut first = Requirement::new("req", RequirementKind::Requirement);
        first.req_id = Some("1".to_string());
        db.add_requirement(first);
        db.add_requirement(Requirement::new("req", RequirementKind::DesignConstraint));
        assert_eq!(db.node_count(), 1);
        match &db.nodes()[0] {
            Node::Requirement(r) => assert_eq!(r.req_id.as_deref(), Some("1")),
            _ => panic!("expected requirement"),
        }
    }

    #[test]
    fn test_direction_parsing() {
        assert_eq!(Direction::from_keyword("TB"), Some(Direction::TopBottom));
        assert_eq!(Direction::from_keyword("bt"), Some(Direction::BottomTop));
        assert_eq!(Direction::from_keyword("LR"), Some(Direction::LeftRight));
        assert_eq!(Direction::from_keyword("RL"), Some(Direction::RightLeft));
        assert_eq!(Direction::from_keyword("XX"), None);
    }
}
