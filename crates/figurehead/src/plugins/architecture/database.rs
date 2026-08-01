//! Data model for architecture diagrams
//!
//! Stores groups, services, junctions, and edges parsed from
//! `architecture-beta` markup.

use std::collections::HashMap;

/// Side of a node an edge attaches to (`T`, `B`, `L`, `R` in markup)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    /// Outward unit vector on the grid for this side (x right, y down)
    pub fn vector(self) -> (i32, i32) {
        match self {
            Side::Top => (0, -1),
            Side::Bottom => (0, 1),
            Side::Left => (-1, 0),
            Side::Right => (1, 0),
        }
    }

    /// Whether the side is on the left or right (horizontal exit)
    pub fn is_horizontal(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// A group declaration: `group id(icon)[Title] in parent`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub icon: Option<String>,
    pub title: Option<String>,
    pub parent: Option<String>,
}

/// A service declaration: `service id(icon)[Title] in parent`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub id: String,
    /// Icon name from `(name)` syntax (e.g. `database`, `logos:aws-s3`)
    pub icon: Option<String>,
    /// Literal icon text from `"..."` syntax
    pub icon_text: Option<String>,
    pub title: Option<String>,
    pub parent: Option<String>,
}

/// A junction declaration: `junction id in parent`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Junction {
    pub id: String,
    pub parent: Option<String>,
}

/// An edge: `lhs{group}?:L <?-- >? R:rhs{group}?`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub lhs_id: String,
    pub lhs_side: Side,
    /// `{group}` modifier: attach to the enclosing group border
    pub lhs_group: bool,
    /// `<` arrowhead pointing into the lhs node
    pub lhs_arrow: bool,
    pub rhs_id: String,
    pub rhs_side: Side,
    pub rhs_group: bool,
    /// `>` arrowhead pointing into the rhs node
    pub rhs_arrow: bool,
    /// Optional edge label from `-[Label]-` syntax
    pub title: Option<String>,
}

/// Database of all parsed architecture elements
#[derive(Debug, Clone, Default)]
pub struct ArchDatabase {
    groups: Vec<Group>,
    services: Vec<Service>,
    junctions: Vec<Junction>,
    edges: Vec<Edge>,
    group_index: HashMap<String, usize>,
}

impl ArchDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_group(&mut self, group: Group) {
        if !self.group_index.contains_key(&group.id) {
            self.group_index.insert(group.id.clone(), self.groups.len());
            self.groups.push(group);
        }
    }

    pub fn add_service(&mut self, service: Service) {
        if !self.services.iter().any(|s| s.id == service.id) {
            self.services.push(service);
        }
    }

    pub fn add_junction(&mut self, junction: Junction) {
        if !self.junctions.iter().any(|j| j.id == junction.id) {
            self.junctions.push(junction);
        }
    }

    pub fn add_edge(&mut self, edge: Edge) {
        self.edges.push(edge);
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn services(&self) -> &[Service] {
        &self.services
    }

    pub fn junctions(&self) -> &[Junction] {
        &self.junctions
    }

    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.group_index.get(id).map(|&i| &self.groups[i])
    }

    /// Whether `id` names a declared service or junction
    pub fn has_node(&self, id: &str) -> bool {
        self.services.iter().any(|s| s.id == id) || self.junctions.iter().any(|j| j.id == id)
    }

    /// Nesting depth of a group (0 for top-level groups)
    pub fn group_depth(&self, id: &str) -> usize {
        let mut depth = 0;
        let mut current = self.group(id).and_then(|g| g.parent.as_deref());
        while let Some(parent) = current {
            depth += 1;
            if depth > self.groups.len() {
                break; // cycle guard
            }
            current = self.group(parent).and_then(|g| g.parent.as_deref());
        }
        depth
    }

    /// Deepest group nesting level in the diagram (0 if no groups)
    pub fn max_group_depth(&self) -> usize {
        self.groups
            .iter()
            .map(|g| self.group_depth(&g.id) + 1)
            .max()
            .unwrap_or(0)
    }
}

/// Short text tag rendered in place of an icon, e.g. `(db)`.
///
/// Builtin mermaid architecture icons map to compact tags; unknown or
/// icon-pack icons are omitted (terminal-meaningless).
pub fn icon_tag(icon: &str) -> Option<&'static str> {
    match icon {
        "cloud" => Some("cloud"),
        "database" => Some("db"),
        "disk" => Some("disk"),
        "internet" => Some("net"),
        "server" => Some("srv"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, parent: Option<&str>) -> Group {
        Group {
            id: id.to_string(),
            icon: None,
            title: None,
            parent: parent.map(str::to_string),
        }
    }

    #[test]
    fn test_group_depth() {
        let mut db = ArchDatabase::new();
        db.add_group(group("a", None));
        db.add_group(group("b", Some("a")));
        db.add_group(group("c", Some("b")));
        assert_eq!(db.group_depth("a"), 0);
        assert_eq!(db.group_depth("b"), 1);
        assert_eq!(db.group_depth("c"), 2);
        assert_eq!(db.max_group_depth(), 3);
    }

    #[test]
    fn test_group_depth_cycle_terminates() {
        let mut db = ArchDatabase::new();
        db.add_group(group("a", Some("b")));
        db.add_group(group("b", Some("a")));
        // Must not loop forever
        let _ = db.group_depth("a");
    }

    #[test]
    fn test_has_node() {
        let mut db = ArchDatabase::new();
        db.add_service(Service {
            id: "db1".into(),
            icon: None,
            icon_text: None,
            title: None,
            parent: None,
        });
        db.add_junction(Junction {
            id: "j1".into(),
            parent: None,
        });
        assert!(db.has_node("db1"));
        assert!(db.has_node("j1"));
        assert!(!db.has_node("nope"));
    }

    #[test]
    fn test_duplicate_ids_ignored() {
        let mut db = ArchDatabase::new();
        db.add_service(Service {
            id: "s".into(),
            icon: None,
            icon_text: None,
            title: Some("First".into()),
            parent: None,
        });
        db.add_service(Service {
            id: "s".into(),
            icon: None,
            icon_text: None,
            title: Some("Second".into()),
            parent: None,
        });
        assert_eq!(db.services().len(), 1);
        assert_eq!(db.services()[0].title.as_deref(), Some("First"));
    }

    #[test]
    fn test_icon_tags() {
        assert_eq!(icon_tag("database"), Some("db"));
        assert_eq!(icon_tag("cloud"), Some("cloud"));
        assert_eq!(icon_tag("logos:aws-s3"), None);
    }

    #[test]
    fn test_side_vectors() {
        assert_eq!(Side::Top.vector(), (0, -1));
        assert_eq!(Side::Bottom.vector(), (0, 1));
        assert_eq!(Side::Left.vector(), (-1, 0));
        assert_eq!(Side::Right.vector(), (1, 0));
        assert!(Side::Left.is_horizontal());
        assert!(!Side::Top.is_horizontal());
    }
}
