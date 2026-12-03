//! State diagram database implementation
//!
//! Stores states, transitions, hierarchy (composite states), notes, and
//! style/class information for state diagrams using core types.

use crate::core::{Database, EdgeData, NodeData, NodeShape, StyleDefinition};
use anyhow::Result;
use std::collections::HashMap;

/// Internal ID for start terminal
pub const START_TERMINAL: &str = "[*]_start";
/// Internal ID for end terminal
pub const END_TERMINAL: &str = "[*]_end";

/// The kind of a state (mermaid pseudo-state modifiers and composites)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateKind {
    /// Regular state box
    #[default]
    Normal,
    /// `<<choice>>` pseudo-state (rendered as a diamond)
    Choice,
    /// `<<fork>>` pseudo-state (rendered as a bar)
    Fork,
    /// `<<join>>` pseudo-state (rendered as a bar)
    Join,
    /// Composite state with nested children
    Composite,
}

/// Position of a note relative to its target state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotePosition {
    LeftOf,
    RightOf,
    Floating,
}

/// A note attached to a state (or floating)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateNote {
    /// Target state id (None for floating notes)
    pub target: Option<String>,
    pub position: NotePosition,
    pub text: String,
}

/// Where a transition endpoint id resolves relative to a scope
#[derive(Debug, Clone, PartialEq, Eq)]
enum EndpointPlacement {
    /// Declared in this scope's own state list (or a scoped terminal)
    Local,
    /// Declared inside the nested tree of the indexed composite child
    InComposite(usize),
    /// Declared inside the indexed concurrent region
    InRegion(usize),
    /// Not declared anywhere in this scope's subtree
    Unknown,
}

/// One level of the state tree: the top level, the body of a composite
/// state, or a concurrent region
#[derive(Debug, Default)]
struct Scope {
    states: Vec<NodeData>,
    /// The position of each state in `states`. Only `push_state` adds to
    /// `states`, because a scan of `states` for each transition is slow.
    state_positions: HashMap<String, usize>,
    transitions: Vec<EdgeData>,
    has_start: bool,
    has_end: bool,
    /// Pseudo-state / composite kinds keyed by state id
    kinds: HashMap<String, StateKind>,
    /// The scopes of the composite states with their ids, in declaration
    /// order
    composites: Vec<(String, usize)>,
    /// classDef name -> parsed style
    class_defs: HashMap<String, StyleDefinition>,
    /// state id -> applied class names
    state_classes: HashMap<String, Vec<String>>,
    /// Inline `style` statement styles keyed by state id
    inline_styles: HashMap<String, StyleDefinition>,
    /// The scopes of the concurrent regions (from `--` dividers inside a
    /// composite state). When non-empty, the content of this scope lives
    /// in the regions.
    regions: Vec<usize>,
    /// Notes (block, inline, floating)
    notes: Vec<StateNote>,
    /// Declared layout direction (TB/TD/BT/LR/RL)
    direction: Option<String>,
}

/// State diagram database: one list of scopes (the top level, composite
/// bodies and regions), each with the indices of its nested scopes. A
/// nested tree of databases made each recursive function a risk for the
/// stack; the list has no recursion in its structure, and a walk of the
/// tree is a loop with a stack (plan item B14).
///
/// The methods of `StateDatabase` act on the top level. `StateScope` reads
/// and `StateScopeMut` writes one nested scope.
#[derive(Debug)]
pub struct StateDatabase {
    scopes: Vec<Scope>,
    /// Diagram title (from YAML frontmatter)
    title: Option<String>,
}

impl Default for StateDatabase {
    fn default() -> Self {
        Self {
            scopes: vec![Scope::default()],
            title: None,
        }
    }
}

/// A view that reads one scope of a `StateDatabase`
#[derive(Debug, Clone, Copy)]
pub struct StateScope<'a> {
    db: &'a StateDatabase,
    at: usize,
}

/// A view that writes one scope of a `StateDatabase`
#[derive(Debug)]
pub struct StateScopeMut<'a> {
    db: &'a mut StateDatabase,
    at: usize,
}

/// The read methods of a scope, for `StateDatabase` (the top level) and
/// `StateScope`
macro_rules! read_methods {
    ($l:lifetime) => {
        /// Get the kind of a state
        pub fn kind_of(&self, id: &str) -> StateKind {
            self.scope().kinds.get(id).copied().unwrap_or_default()
        }

        /// The nested scopes of the composite states with their ids, in
        /// declaration order
        pub fn composites(&self) -> Vec<(&$l str, StateScope<$l>)> {
            self.scope()
                .composites
                .iter()
                .map(|(id, at)| (id.as_str(), self.view(*at)))
                .collect()
        }

        /// The nested scope of a composite state
        pub fn composite(&self, id: &str) -> Option<StateScope<$l>> {
            self.scope()
                .composites
                .iter()
                .find(|(k, _)| k == id)
                .map(|(_, at)| self.view(*at))
        }

        /// All classDef definitions
        pub fn class_defs(&self) -> &$l HashMap<String, StyleDefinition> {
            &self.scope().class_defs
        }

        /// Iterate classDef definitions as (name, style) pairs.
        ///
        /// Mirrors `FlowchartDatabase::class_definitions` so style
        /// consumers (e.g. the CLI colorizer) can treat both databases
        /// uniformly.
        pub fn class_definitions(&self) -> impl Iterator<Item = (&$l str, &$l StyleDefinition)> {
            self.scope().class_defs.iter().map(|(k, v)| (k.as_str(), v))
        }

        /// Class names applied to a state
        pub fn classes_of(&self, state_id: &str) -> &$l [String] {
            self.scope()
                .state_classes
                .get(state_id)
                .map(|v| v.as_slice())
                .unwrap_or(&[])
        }

        /// Resolved style for a state: classDef styles merged in
        /// application order, then inline styles on top
        pub fn resolved_style(&self, state_id: &str) -> Option<StyleDefinition> {
            let scope = self.scope();
            let mut style = StyleDefinition::default();
            if let Some(default_style) = scope.class_defs.get("default") {
                style.merge(default_style);
            }
            for class in self.classes_of(state_id) {
                if let Some(class_style) = scope.class_defs.get(class) {
                    style.merge(class_style);
                }
            }
            if let Some(inline) = scope.inline_styles.get(state_id) {
                style.merge(inline);
            }
            if style.is_empty() {
                None
            } else {
                Some(style)
            }
        }

        /// Concurrent regions (empty for a scope without regions)
        pub fn regions(&self) -> Vec<StateScope<$l>> {
            self.scope()
                .regions
                .iter()
                .map(|&at| self.view(at))
                .collect()
        }

        /// True when this scope is split into concurrent regions
        pub fn has_regions(&self) -> bool {
            !self.scope().regions.is_empty()
        }

        /// Find a state in this scope or its concurrent regions
        pub fn find_state(&self, id: &str) -> Option<&$l NodeData> {
            let db = self.database();
            // A walk with a stack, the first region first
            let mut stack = vec![self.at()];
            while let Some(at) = stack.pop() {
                let scope = &db.scopes[at];
                if let Some(&index) = scope.state_positions.get(id) {
                    return Some(&scope.states[index]);
                }
                stack.extend(scope.regions.iter().rev());
            }
            None
        }

        /// A state of this scope or of its concurrent regions (as
        /// `find_state`)
        pub fn get_node(&self, id: &str) -> Option<&$l NodeData> {
            self.find_state(id)
        }

        /// All notes
        pub fn notes(&self) -> &$l [StateNote] {
            &self.scope().notes
        }

        /// Declared layout direction, if any
        pub fn direction(&self) -> Option<&$l str> {
            self.scope().direction.as_deref()
        }

        /// Check if the scope has a start terminal
        pub fn has_start_terminal(&self) -> bool {
            self.scope().has_start
        }

        /// Check if the scope has an end terminal
        pub fn has_end_terminal(&self) -> bool {
            self.scope().has_end
        }

        /// Get all states
        pub fn states(&self) -> &$l [NodeData] {
            &self.scope().states
        }

        /// Get all transitions
        pub fn transitions(&self) -> &$l [EdgeData] {
            &self.scope().transitions
        }

        /// Get state count
        pub fn state_count(&self) -> usize {
            self.scope().states.len()
        }

        /// Get transition count
        pub fn transition_count(&self) -> usize {
            self.scope().transitions.len()
        }

        /// Get state index
        pub fn state_index(&self, id: &str) -> Option<usize> {
            self.scope().state_positions.get(id).copied()
        }
    };
}

/// The write methods of a scope, for `StateDatabase` (the top level) and
/// `StateScopeMut`
macro_rules! write_methods {
    () => {
        /// Add a state
        pub fn add_state(&mut self, state: NodeData) -> Result<()> {
            let at = self.at();
            self.database_mut().add_state_at(at, state)
        }

        /// Ensure a state exists by id (public helper for standalone
        /// declarations).
        ///
        /// Mermaid state ids are global and the first declaration wins
        /// placement, so a reference to a state already declared anywhere
        /// in the nested tree (e.g. inside a composite) must not create a
        /// duplicate at this level.
        pub fn ensure_state(&mut self, id: &str) -> Result<()> {
            let at = self.at();
            let db = self.database_mut();
            if db.owner(at, id).is_some() {
                return Ok(());
            }
            db.ensure_state_internal(at, id)
        }

        /// Set (or create with) a description/label for a state,
        /// resolving the id against the full nested tree
        pub fn set_state_label(&mut self, id: &str, label: &str) -> Result<()> {
            let at = self.at();
            let db = self.database_mut();
            match db.owner(at, id) {
                None => db.push_state(at, NodeData::with_shape(id, label, NodeShape::Rectangle)),
                Some(owner) => {
                    if let Some(state) = db.own_state_mut(owner, id) {
                        state.label = label.to_string();
                    }
                }
            }
            Ok(())
        }

        /// Set the kind of a state (choice/fork/join/composite), creating
        /// it if needed
        pub fn set_kind(&mut self, id: &str, kind: StateKind) -> Result<()> {
            let at = self.at();
            self.database_mut().set_kind_at(at, id, kind)
        }

        /// Get or create the nested scope of a composite state
        pub fn composite_mut(&mut self, id: &str) -> Result<StateScopeMut<'_>> {
            let at = self.at();
            let child = self.database_mut().composite_scope(at, id)?;
            Ok(StateScopeMut {
                db: self.database_mut(),
                at: child,
            })
        }

        /// Define a named class (classDef)
        pub fn add_class_def(&mut self, name: &str, style: StyleDefinition) {
            let at = self.at();
            self.database_mut().scopes[at]
                .class_defs
                .entry(name.to_string())
                .or_default()
                .merge(&style);
        }

        /// Apply a named class to a state, resolving the id against the
        /// full nested tree (a class applied outside a composite must land
        /// on the nested state instead of creating a top-level duplicate)
        pub fn apply_class(&mut self, state_id: &str, class_name: &str) -> Result<()> {
            let at = self.at();
            let db = self.database_mut();
            let owner = db.owner_or_new(at, state_id)?;
            let scope = &mut db.scopes[owner];
            let classes = scope.state_classes.entry(state_id.to_string()).or_default();
            if !classes.iter().any(|c| c == class_name) {
                classes.push(class_name.to_string());
            }
            // Mirror onto the NodeData so downstream consumers (e.g. the
            // CLI colorizer) see classes the same way the flowchart plugin
            // exposes them
            if let Some(node) = db.own_state_mut(owner, state_id) {
                if !node.classes.iter().any(|c| c == class_name) {
                    node.classes.push(class_name.to_string());
                }
            }
            Ok(())
        }

        /// Apply an inline style (from a `style` statement) to a state,
        /// resolving the id against the full nested tree
        pub fn apply_inline_style(&mut self, state_id: &str, style: StyleDefinition) -> Result<()> {
            let at = self.at();
            let db = self.database_mut();
            let owner = db.owner_or_new(at, state_id)?;
            db.scopes[owner]
                .inline_styles
                .entry(state_id.to_string())
                .or_default()
                .merge(&style);
            // Mirror onto the NodeData (flowchart-style exposure)
            if let Some(node) = db.own_state_mut(owner, state_id) {
                node.inline_style
                    .get_or_insert_with(StyleDefinition::default)
                    .merge(&style);
            }
            Ok(())
        }

        /// Append a new concurrent region and return it
        pub fn add_region(&mut self) -> StateScopeMut<'_> {
            let at = self.at();
            let region = self.database_mut().region_scope(at);
            StateScopeMut {
                db: self.database_mut(),
                at: region,
            }
        }

        /// Add a note
        ///
        /// A note on a state inside a composite state or a region goes to
        /// the scope of that state, as for a transition.
        pub fn add_note(&mut self, note: StateNote) {
            let at = self.at();
            self.database_mut().add_note_at(at, note);
        }

        /// Set the declared layout direction
        pub fn set_direction(&mut self, direction: &str) {
            let at = self.at();
            self.database_mut().scopes[at].direction = Some(direction.to_string());
        }

        /// Add a transition, handling [*] as start or end terminal.
        ///
        /// Endpoint ids are resolved against the full nested tree (mermaid
        /// state ids are global; the first declaration wins placement): a
        /// reference to a state declared inside a composite attaches to
        /// that composite instead of creating a duplicate top-level state,
        /// and a transition whose both endpoints live inside the same
        /// composite is delegated into it.
        pub fn add_transition(&mut self, transition: EdgeData) -> Result<()> {
            let at = self.at();
            self.database_mut().add_transition_at(at, transition)
        }
    };
}

impl StateDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// The top level
    fn scope(&self) -> &Scope {
        &self.scopes[0]
    }

    fn at(&self) -> usize {
        0
    }

    fn database(&self) -> &StateDatabase {
        self
    }

    fn database_mut(&mut self) -> &mut StateDatabase {
        self
    }

    fn view(&self, at: usize) -> StateScope<'_> {
        StateScope { db: self, at }
    }

    /// A view that reads the top level
    pub fn root(&self) -> StateScope<'_> {
        self.view(0)
    }

    read_methods!('_);
    write_methods!();

    /// The nested scope with this index (see `composite_scope`,
    /// `region_scope`), to write
    pub(crate) fn scope_mut(&mut self, at: usize) -> StateScopeMut<'_> {
        StateScopeMut { db: self, at }
    }

    /// Set the diagram title
    pub fn set_title(&mut self, title: &str) {
        self.title = Some(title.to_string());
    }

    /// Diagram title, if any
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Clear all data
    pub fn clear_all(&mut self) {
        *self = Self::default();
    }

    /// Add a state that is not in the scope
    fn push_state(&mut self, at: usize, state: NodeData) {
        let scope = &mut self.scopes[at];
        scope
            .state_positions
            .insert(state.id.clone(), scope.states.len());
        scope.states.push(state);
    }

    fn own_state_mut(&mut self, at: usize, id: &str) -> Option<&mut NodeData> {
        let scope = &mut self.scopes[at];
        let &index = scope.state_positions.get(id)?;
        scope.states.get_mut(index)
    }

    fn add_state_at(&mut self, at: usize, state: NodeData) -> Result<()> {
        // Don't add duplicates
        if !self.scopes[at].state_positions.contains_key(&state.id) {
            self.push_state(at, state);
        }
        Ok(())
    }

    /// Ensure a state exists in the scope (creates an implicit state if
    /// needed)
    fn ensure_state_internal(&mut self, at: usize, id: &str) -> Result<()> {
        if !self.scopes[at].state_positions.contains_key(id) {
            let shape = if id == START_TERMINAL || id == END_TERMINAL {
                NodeShape::Terminal
            } else {
                NodeShape::Rectangle
            };
            self.push_state(at, NodeData::with_shape(id, id, shape));
        }
        Ok(())
    }

    /// The scope (`at` or one nested in it) whose own state list declares
    /// `id`: the first one in the order of a walk that tests a scope, then
    /// its regions, then its composites. A loop with a stack.
    fn owner(&self, at: usize, id: &str) -> Option<usize> {
        let mut stack = vec![at];
        while let Some(at) = stack.pop() {
            let scope = &self.scopes[at];
            if scope.state_positions.contains_key(id) {
                return Some(at);
            }
            // Pushed in reverse, so that the first region is tested first
            stack.extend(scope.composites.iter().rev().map(|(_, c)| *c));
            stack.extend(scope.regions.iter().rev());
        }
        None
    }

    /// The owner of `id` (see `owner`), after a new state in `at` if no
    /// scope declares it
    fn owner_or_new(&mut self, at: usize, id: &str) -> Result<usize> {
        if let Some(owner) = self.owner(at, id) {
            return Ok(owner);
        }
        self.ensure_state_internal(at, id)?;
        Ok(at)
    }

    fn set_kind_at(&mut self, at: usize, id: &str, kind: StateKind) -> Result<()> {
        self.ensure_state_internal(at, id)?;
        if kind == StateKind::Choice {
            if let Some(state) = self.own_state_mut(at, id) {
                state.shape = NodeShape::Diamond;
            }
        }
        self.scopes[at].kinds.insert(id.to_string(), kind);
        Ok(())
    }

    /// The nested scope of a composite state in `at`, made if it is new
    pub(crate) fn composite_scope(&mut self, at: usize, id: &str) -> Result<usize> {
        self.set_kind_at(at, id, StateKind::Composite)?;
        if let Some((_, child)) = self.scopes[at].composites.iter().find(|(k, _)| k == id) {
            return Ok(*child);
        }
        let child = self.scopes.len();
        self.scopes.push(Scope::default());
        self.scopes[at].composites.push((id.to_string(), child));
        Ok(child)
    }

    /// A new concurrent region of `at`
    pub(crate) fn region_scope(&mut self, at: usize) -> usize {
        let region = self.scopes.len();
        self.scopes.push(Scope::default());
        self.scopes[at].regions.push(region);
        region
    }

    /// Where a transition endpoint lives relative to scope `at`
    fn locate_endpoint(&self, at: usize, id: &str) -> EndpointPlacement {
        // Terminal ids are always scoped to the current level; composites
        // have their own scoped terminals with the same internal ids, so
        // they must never be resolved into a nested scope.
        if id == START_TERMINAL || id == END_TERMINAL {
            return EndpointPlacement::Local;
        }
        let scope = &self.scopes[at];
        if scope.state_positions.contains_key(id) {
            return EndpointPlacement::Local;
        }
        if let Some(k) = scope
            .regions
            .iter()
            .position(|&r| self.owner(r, id).is_some())
        {
            return EndpointPlacement::InRegion(k);
        }
        if let Some(k) = scope
            .composites
            .iter()
            .position(|(_, c)| self.owner(*c, id).is_some())
        {
            return EndpointPlacement::InComposite(k);
        }
        EndpointPlacement::Unknown
    }

    fn add_note_at(&mut self, mut at: usize, note: StateNote) {
        // Down the nest in a loop
        loop {
            let placement = note
                .target
                .as_deref()
                .map_or(EndpointPlacement::Local, |id| self.locate_endpoint(at, id));
            at = match placement {
                EndpointPlacement::InComposite(k) => self.scopes[at].composites[k].1,
                EndpointPlacement::InRegion(k) => self.scopes[at].regions[k],
                EndpointPlacement::Local | EndpointPlacement::Unknown => {
                    self.scopes[at].notes.push(note);
                    return;
                }
            };
        }
    }

    fn add_transition_at(&mut self, mut at: usize, transition: EdgeData) -> Result<()> {
        // Handle [*] specially - first as source = start, as target = end
        let from = if transition.from == "[*]" {
            self.scopes[at].has_start = true;
            START_TERMINAL.to_string()
        } else {
            transition.from.clone()
        };
        let to = if transition.to == "[*]" {
            self.scopes[at].has_end = true;
            END_TERMINAL.to_string()
        } else {
            transition.to.clone()
        };
        // Down the nest while both endpoints live inside the same nested
        // scope: the transition belongs there
        let (mut from_loc, mut to_loc);
        loop {
            from_loc = self.locate_endpoint(at, &from);
            to_loc = self.locate_endpoint(at, &to);
            at = match (&from_loc, &to_loc) {
                (EndpointPlacement::InComposite(f), EndpointPlacement::InComposite(t))
                    if f == t =>
                {
                    self.scopes[at].composites[*f].1
                }
                (EndpointPlacement::InRegion(f), EndpointPlacement::InRegion(t)) if f == t => {
                    self.scopes[at].regions[*f]
                }
                _ => break,
            };
        }
        // Otherwise the transition renders at this level; endpoints inside
        // a composite attach to their composite ancestor
        let from = match from_loc {
            EndpointPlacement::InComposite(k) => self.scopes[at].composites[k].0.clone(),
            _ => from,
        };
        let to = match to_loc {
            EndpointPlacement::InComposite(k) => self.scopes[at].composites[k].0.clone(),
            _ => to,
        };
        self.ensure_state_internal(at, &from)?;
        self.ensure_state_internal(at, &to)?;
        self.scopes[at].transitions.push(EdgeData {
            from,
            to,
            edge_type: transition.edge_type,
            label: transition.label,
            style: transition.style,
        });
        Ok(())
    }
}

impl<'a> StateScope<'a> {
    fn scope(&self) -> &'a Scope {
        &self.db.scopes[self.at]
    }

    fn at(&self) -> usize {
        self.at
    }

    fn database(&self) -> &'a StateDatabase {
        self.db
    }

    fn view(&self, at: usize) -> StateScope<'a> {
        StateScope { db: self.db, at }
    }

    read_methods!('a);
}

impl StateScopeMut<'_> {
    fn at(&self) -> usize {
        self.at
    }

    /// The index of this scope (see `StateDatabase::scope_mut`)
    pub(crate) fn scope(&self) -> usize {
        self.at
    }

    /// Another scope of the same database, to write
    pub(crate) fn scope_in(&mut self, at: usize) -> StateScopeMut<'_> {
        StateScopeMut { db: self.db, at }
    }

    fn database_mut(&mut self) -> &mut StateDatabase {
        self.db
    }

    write_methods!();
}

impl Database for StateDatabase {
    type Node = NodeData;
    type Edge = EdgeData;

    fn add_node(&mut self, node: Self::Node) -> Result<()> {
        self.add_state(node)
    }

    fn add_edge(&mut self, edge: Self::Edge) -> Result<()> {
        self.add_transition(edge)
    }

    fn get_node(&self, id: &str) -> Option<&Self::Node> {
        self.find_state(id)
    }

    fn nodes(&self) -> impl Iterator<Item = &Self::Node> {
        self.scope().states.iter()
    }

    fn edges(&self) -> impl Iterator<Item = &Self::Edge> {
        self.scope().transitions.iter()
    }

    fn clear(&mut self) {
        self.clear_all()
    }

    fn node_count(&self) -> usize {
        self.state_count()
    }

    fn edge_count(&self) -> usize {
        self.transition_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::EdgeType;

    #[test]
    fn test_add_state() {
        let mut db = StateDatabase::new();
        db.add_state(NodeData::new("Idle", "Idle")).unwrap();
        db.add_state(NodeData::new("Running", "Running")).unwrap();
        assert_eq!(db.state_count(), 2);
    }

    #[test]
    fn test_no_duplicate_states() {
        let mut db = StateDatabase::new();
        db.add_state(NodeData::new("Idle", "Idle")).unwrap();
        db.add_state(NodeData::new("Idle", "Idle")).unwrap();
        assert_eq!(db.state_count(), 1);
    }

    #[test]
    fn each_way_to_add_a_state_finds_it_again() {
        let mut db = StateDatabase::new();
        for round in 0..2 {
            db.add_state(NodeData::new("A", "A")).unwrap();
            db.ensure_state("B").unwrap();
            db.set_state_label("C", "first").unwrap();
            db.set_state_label("C", "second").unwrap();
            db.add_transition(EdgeData::new("A", "D")).unwrap();
            db.add_transition(EdgeData::new("D", "B")).unwrap();
            db.apply_class("D", "k").unwrap();
            let ids: Vec<&str> = db.states().iter().map(|s| s.id.as_str()).collect();
            assert_eq!(ids, ["A", "B", "C", "D"], "round {round}");
            assert_eq!(db.state_index("D"), Some(3));
            assert_eq!(db.find_state("C").unwrap().label, "second");
            assert_eq!(db.find_state("D").unwrap().classes, ["k"]);
            db.clear_all();
            assert_eq!(db.state_index("A"), None);
        }
    }

    #[test]
    fn test_add_transition_creates_implicit_states() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("Idle", "Running")).unwrap();
        assert_eq!(db.state_count(), 2);
        assert_eq!(db.transition_count(), 1);
    }

    #[test]
    fn test_start_terminal_converted() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Idle")).unwrap();

        // [*] as source should become [*]_start
        assert!(db.has_start_terminal());
        assert!(db.get_node(START_TERMINAL).is_some());
        assert_eq!(
            db.get_node(START_TERMINAL).unwrap().shape,
            NodeShape::Terminal
        );
    }

    #[test]
    fn test_end_terminal_converted() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("Done", "[*]")).unwrap();

        // [*] as target should become [*]_end
        assert!(db.has_end_terminal());
        assert!(db.get_node(END_TERMINAL).is_some());
        assert_eq!(
            db.get_node(END_TERMINAL).unwrap().shape,
            NodeShape::Terminal
        );
    }

    #[test]
    fn test_both_terminals_separate() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Idle")).unwrap();
        db.add_transition(EdgeData::new("Idle", "[*]")).unwrap();

        // Should have 3 states: start, Idle, end
        assert_eq!(db.state_count(), 3);
        assert!(db.has_start_terminal());
        assert!(db.has_end_terminal());
        assert!(db.get_node(START_TERMINAL).is_some());
        assert!(db.get_node(END_TERMINAL).is_some());
    }

    #[test]
    fn test_transition_with_label() {
        let mut db = StateDatabase::new();
        let edge = EdgeData::with_label("Idle", "Running", EdgeType::Arrow, "start");
        db.add_transition(edge).unwrap();

        let transition = &db.transitions()[0];
        assert_eq!(transition.label, Some("start".to_string()));
    }

    #[test]
    fn test_set_state_label_updates_existing() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("A", "B")).unwrap();
        db.set_state_label("A", "State A").unwrap();
        assert_eq!(db.get_node("A").unwrap().label, "State A");
        assert_eq!(db.state_count(), 2);
    }

    #[test]
    fn test_set_state_label_creates_state() {
        let mut db = StateDatabase::new();
        db.set_state_label("s2", "This is a state description")
            .unwrap();
        assert_eq!(
            db.get_node("s2").unwrap().label,
            "This is a state description"
        );
    }

    #[test]
    fn test_set_kind_choice_uses_diamond_shape() {
        let mut db = StateDatabase::new();
        db.set_kind("if_state", StateKind::Choice).unwrap();
        assert_eq!(db.kind_of("if_state"), StateKind::Choice);
        assert_eq!(db.get_node("if_state").unwrap().shape, NodeShape::Diamond);
    }

    #[test]
    fn test_composite_scoped_terminals() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "First")).unwrap();
        {
            let mut child = db.composite_mut("First").unwrap();
            child
                .add_transition(EdgeData::new("[*]", "second"))
                .unwrap();
            child
                .add_transition(EdgeData::new("second", "[*]"))
                .unwrap();
        }
        // Parent has its own start terminal, child has separate scoped ones
        assert!(db.has_start_terminal());
        assert!(!db.has_end_terminal());
        let child = db.composite("First").unwrap();
        assert!(child.has_start_terminal());
        assert!(child.has_end_terminal());
        assert_eq!(db.kind_of("First"), StateKind::Composite);
    }

    #[test]
    fn test_classes_mirrored_onto_node_data() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("Still", "Moving")).unwrap();
        db.apply_class("Moving", "movement").unwrap();
        db.apply_class("Moving", "movement").unwrap(); // no duplicates
        let node = db.get_node("Moving").unwrap();
        assert_eq!(node.classes, vec!["movement".to_string()]);
    }

    #[test]
    fn test_inline_style_mirrored_onto_node_data() {
        let mut db = StateDatabase::new();
        db.apply_inline_style("A", StyleDefinition::parse("fill:#f9f,stroke:#333"))
            .unwrap();
        let node = db.get_node("A").unwrap();
        let style = node.inline_style.as_ref().expect("inline style on node");
        assert!(style.fill.is_some());
    }

    #[test]
    fn test_class_definitions_iterator() {
        let mut db = StateDatabase::new();
        db.add_class_def("bad", StyleDefinition::parse("fill:#f00"));
        db.add_class_def("good", StyleDefinition::parse("fill:#0f0"));
        let defs: Vec<(&str, &StyleDefinition)> = db.class_definitions().collect();
        assert_eq!(defs.len(), 2);
        assert!(defs
            .iter()
            .any(|(name, s)| *name == "bad" && s.fill.is_some()));
    }

    #[test]
    fn test_resolved_style_from_class_def() {
        let mut db = StateDatabase::new();
        db.add_class_def("bad", StyleDefinition::parse("fill:#f00,color:white"));
        db.apply_class("Crash", "bad").unwrap();
        let style = db.resolved_style("Crash").unwrap();
        assert!(style.fill.is_some());
        assert!(style.text_color.is_some());
        assert!(db.resolved_style("Other").is_none());
    }
}
