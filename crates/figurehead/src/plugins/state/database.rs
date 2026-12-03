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

/// Where a transition endpoint id resolves relative to a database level
#[derive(Debug, Clone, PartialEq, Eq)]
enum EndpointPlacement {
    /// Declared in this database's own state list (or a scoped terminal)
    Local,
    /// Declared inside the nested tree of the indexed composite child
    InComposite(usize),
    /// Declared inside the indexed concurrent region
    InRegion(usize),
    /// Not declared anywhere in this database's subtree
    Unknown,
}

/// One step from a database to a nested one (see `StateDatabase::scope_mut`)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScopeStep {
    /// The composite at this position in `composites`
    Composite(usize),
    /// The concurrent region at this position in `regions`
    Region(usize),
}

/// State diagram database using core NodeData and EdgeData
#[derive(Debug, Default)]
pub struct StateDatabase {
    states: Vec<NodeData>,
    /// The position of each state in `states`. Only `push_state` adds to
    /// `states`, because a scan of `states` for each transition is slow.
    state_positions: HashMap<String, usize>,
    transitions: Vec<EdgeData>,
    has_start: bool,
    has_end: bool,
    /// Pseudo-state / composite kinds keyed by state id
    kinds: HashMap<String, StateKind>,
    /// Nested databases for composite states with their ids, in declaration order
    composites: Vec<(String, StateDatabase)>,
    /// classDef name -> parsed style
    class_defs: HashMap<String, StyleDefinition>,
    /// state id -> applied class names
    state_classes: HashMap<String, Vec<String>>,
    /// Inline `style` statement styles keyed by state id
    inline_styles: HashMap<String, StyleDefinition>,
    /// Concurrent regions (from `--` dividers inside a composite state).
    /// When non-empty, this database's content lives in the regions rather
    /// than in its own state/transition lists.
    regions: Vec<StateDatabase>,
    /// Notes (block, inline, floating)
    notes: Vec<StateNote>,
    /// Declared layout direction (TB/TD/BT/LR/RL); parsed, layout support pending
    direction: Option<String>,
    /// Diagram title (from YAML frontmatter)
    title: Option<String>,
}

/// A drop with a stack, not a recursion: the nested databases of a deep
/// nest would need a deep stack.
impl Drop for StateDatabase {
    fn drop(&mut self) {
        let mut stack: Vec<StateDatabase> = std::mem::take(&mut self.regions);
        stack.extend(
            std::mem::take(&mut self.composites)
                .into_iter()
                .map(|(_, c)| c),
        );
        while let Some(mut db) = stack.pop() {
            stack.extend(std::mem::take(&mut db.regions));
            stack.extend(
                std::mem::take(&mut db.composites)
                    .into_iter()
                    .map(|(_, c)| c),
            );
        }
    }
}

impl StateDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a state that is not in `states`
    fn push_state(&mut self, state: NodeData) {
        self.state_positions
            .insert(state.id.clone(), self.states.len());
        self.states.push(state);
    }

    fn own_state_mut(&mut self, id: &str) -> Option<&mut NodeData> {
        let &index = self.state_positions.get(id)?;
        self.states.get_mut(index)
    }

    /// Add a state
    pub fn add_state(&mut self, state: NodeData) -> Result<()> {
        // Don't add duplicates
        if self.state_index(&state.id).is_none() {
            self.push_state(state);
        }
        Ok(())
    }

    /// Ensure a state exists (creates implicit state if needed)
    fn ensure_state_internal(&mut self, id: &str) -> Result<()> {
        if self.state_index(id).is_none() {
            let shape = if id == START_TERMINAL || id == END_TERMINAL {
                NodeShape::Terminal
            } else {
                NodeShape::Rectangle
            };
            self.push_state(NodeData::with_shape(id, id, shape));
        }
        Ok(())
    }

    /// Ensure a state exists by id (public helper for standalone declarations).
    ///
    /// Mermaid state ids are global and the first declaration wins placement,
    /// so a reference to a state already declared anywhere in the nested tree
    /// (e.g. inside a composite) must not create a duplicate at this level.
    pub fn ensure_state(&mut self, id: &str) -> Result<()> {
        if self.subtree_contains(id) {
            return Ok(());
        }
        self.ensure_state_internal(id)
    }

    /// True when `id` is declared in this database's own state list or
    /// anywhere in its nested tree (concurrent regions and composites)
    fn subtree_contains(&self, id: &str) -> bool {
        self.owner_path(id).is_some()
    }

    /// The path to the database (this one or a nested one) whose own state
    /// list declares `id`: the first one in the order of a walk that tests
    /// a database, then its regions, then its composites. A loop with a
    /// stack, not a recursion, so a deep nest needs no deep stack.
    fn owner_path(&self, id: &str) -> Option<Vec<ScopeStep>> {
        let mut stack: Vec<(&StateDatabase, Vec<ScopeStep>)> = vec![(self, Vec::new())];
        while let Some((db, path)) = stack.pop() {
            if db.state_index(id).is_some() {
                return Some(path);
            }
            // Pushed in reverse, so that the first region is tested first
            let composites = db
                .composites
                .iter()
                .enumerate()
                .rev()
                .map(|(k, (_, c))| (c, ScopeStep::Composite(k)));
            let regions = db
                .regions
                .iter()
                .enumerate()
                .rev()
                .map(|(k, r)| (r, ScopeStep::Region(k)));
            for (child, step) in composites.chain(regions) {
                let mut next = path.clone();
                next.push(step);
                stack.push((child, next));
            }
        }
        None
    }

    /// Mutable access to the database (this one or a nested one) whose own
    /// state list declares `id`; `None` when `id` is undeclared in the
    /// subtree
    fn owning_db_mut(&mut self, id: &str) -> Option<&mut StateDatabase> {
        let path = self.owner_path(id)?;
        Some(self.scope_mut(&path))
    }

    /// Set (or create with) a description/label for a state, resolving the
    /// id against the full nested tree
    pub fn set_state_label(&mut self, id: &str, label: &str) -> Result<()> {
        if !self.subtree_contains(id) {
            self.push_state(NodeData::with_shape(id, label, NodeShape::Rectangle));
            return Ok(());
        }
        let db = self.owning_db_mut(id).expect("state exists in subtree");
        if let Some(state) = db.own_state_mut(id) {
            state.label = label.to_string();
        }
        Ok(())
    }

    /// Set the kind of a state (choice/fork/join/composite), creating it if needed
    pub fn set_kind(&mut self, id: &str, kind: StateKind) -> Result<()> {
        self.ensure_state_internal(id)?;
        if kind == StateKind::Choice {
            if let Some(state) = self.own_state_mut(id) {
                state.shape = NodeShape::Diamond;
            }
        }
        self.kinds.insert(id.to_string(), kind);
        Ok(())
    }

    /// Get the kind of a state
    pub fn kind_of(&self, id: &str) -> StateKind {
        self.kinds.get(id).copied().unwrap_or_default()
    }

    /// Get or create the nested database for a composite state
    pub fn composite_mut(&mut self, id: &str) -> Result<&mut StateDatabase> {
        let index = self.composite_index(id)?;
        Ok(&mut self.composites[index].1)
    }

    /// The position of the nested database of a composite state in
    /// `composites`, made if it is new
    pub(crate) fn composite_index(&mut self, id: &str) -> Result<usize> {
        self.set_kind(id, StateKind::Composite)?;
        Ok(match self.composites.iter().position(|(k, _)| k == id) {
            Some(index) => index,
            None => {
                self.composites.push((id.to_string(), Self::default()));
                self.composites.len() - 1
            }
        })
    }

    /// The nested database at `path` from this one: each step is the
    /// position of a composite or of a concurrent region. A loop, not a
    /// recursion, so a deep nest needs no deep stack.
    pub(crate) fn scope_mut(&mut self, path: &[ScopeStep]) -> &mut StateDatabase {
        let mut at = self;
        for step in path {
            at = match *step {
                ScopeStep::Composite(k) => &mut at.composites[k].1,
                ScopeStep::Region(k) => &mut at.regions[k],
            };
        }
        at
    }

    /// Nested composite databases with their ids, in declaration order
    pub fn composites(&self) -> &[(String, StateDatabase)] {
        &self.composites
    }

    /// Get the nested database for a composite state
    pub fn composite(&self, id: &str) -> Option<&StateDatabase> {
        self.composites
            .iter()
            .find(|(k, _)| k == id)
            .map(|(_, c)| c)
    }

    /// Define a named class (classDef)
    pub fn add_class_def(&mut self, name: &str, style: StyleDefinition) {
        self.class_defs
            .entry(name.to_string())
            .or_default()
            .merge(&style);
    }

    /// Apply a named class to a state, resolving the id against the full
    /// nested tree (a class applied outside a composite must land on the
    /// nested state instead of creating a top-level duplicate)
    pub fn apply_class(&mut self, state_id: &str, class_name: &str) -> Result<()> {
        if !self.subtree_contains(state_id) {
            self.ensure_state_internal(state_id)?;
        }
        let db = self.owning_db_mut(state_id).expect("state ensured above");
        let classes = db.state_classes.entry(state_id.to_string()).or_default();
        if !classes.iter().any(|c| c == class_name) {
            classes.push(class_name.to_string());
        }
        // Mirror onto the NodeData so downstream consumers (e.g. the CLI
        // colorizer) see classes the same way the flowchart plugin exposes
        // them
        if let Some(node) = db.own_state_mut(state_id) {
            if !node.classes.iter().any(|c| c == class_name) {
                node.classes.push(class_name.to_string());
            }
        }
        Ok(())
    }

    /// Apply an inline style (from a `style` statement) to a state,
    /// resolving the id against the full nested tree
    pub fn apply_inline_style(&mut self, state_id: &str, style: StyleDefinition) -> Result<()> {
        if !self.subtree_contains(state_id) {
            self.ensure_state_internal(state_id)?;
        }
        let db = self.owning_db_mut(state_id).expect("state ensured above");
        db.inline_styles
            .entry(state_id.to_string())
            .or_default()
            .merge(&style);
        // Mirror onto the NodeData (flowchart-style exposure)
        if let Some(node) = db.own_state_mut(state_id) {
            node.inline_style
                .get_or_insert_with(StyleDefinition::default)
                .merge(&style);
        }
        Ok(())
    }

    /// All classDef definitions
    pub fn class_defs(&self) -> &HashMap<String, StyleDefinition> {
        &self.class_defs
    }

    /// Iterate classDef definitions as (name, style) pairs.
    ///
    /// Mirrors `FlowchartDatabase::class_definitions` so style consumers
    /// (e.g. the CLI colorizer) can treat both databases uniformly.
    pub fn class_definitions(&self) -> impl Iterator<Item = (&str, &StyleDefinition)> {
        self.class_defs.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Class names applied to a state
    pub fn classes_of(&self, state_id: &str) -> &[String] {
        self.state_classes
            .get(state_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Resolved style for a state: classDef styles merged in application
    /// order, then inline styles on top
    pub fn resolved_style(&self, state_id: &str) -> Option<StyleDefinition> {
        let mut style = StyleDefinition::default();
        if let Some(default_style) = self.class_defs.get("default") {
            style.merge(default_style);
        }
        for class in self.classes_of(state_id) {
            if let Some(class_style) = self.class_defs.get(class) {
                style.merge(class_style);
            }
        }
        if let Some(inline) = self.inline_styles.get(state_id) {
            style.merge(inline);
        }
        if style.is_empty() {
            None
        } else {
            Some(style)
        }
    }

    /// Append a new concurrent region and return it
    pub fn add_region(&mut self) -> &mut StateDatabase {
        self.regions.push(StateDatabase::new());
        self.regions.last_mut().expect("region just pushed")
    }

    /// Concurrent regions (empty for non-concurrent databases)
    pub fn regions(&self) -> &[StateDatabase] {
        &self.regions
    }

    /// True when this database is split into concurrent regions
    pub fn has_regions(&self) -> bool {
        !self.regions.is_empty()
    }

    /// Find a state in this database or (recursively) its concurrent regions
    pub fn find_state(&self, id: &str) -> Option<&NodeData> {
        // A walk with a stack, the first region first
        let mut stack = vec![self];
        while let Some(db) = stack.pop() {
            if let Some(&index) = db.state_positions.get(id) {
                return Some(&db.states[index]);
            }
            stack.extend(db.regions.iter().rev());
        }
        None
    }

    /// Add a note
    ///
    /// A note on a state inside a composite state or a region goes to the
    /// database of that state, as for a transition.
    pub fn add_note(&mut self, note: StateNote) {
        let mut at = self;
        loop {
            let placement = note
                .target
                .as_deref()
                .map_or(EndpointPlacement::Local, |id| at.locate_endpoint(id));
            at = match placement {
                EndpointPlacement::InComposite(idx) => &mut at.composites[idx].1,
                EndpointPlacement::InRegion(idx) => &mut at.regions[idx],
                EndpointPlacement::Local | EndpointPlacement::Unknown => {
                    at.notes.push(note);
                    return;
                }
            };
        }
    }

    /// All notes
    pub fn notes(&self) -> &[StateNote] {
        &self.notes
    }

    /// Set the declared layout direction
    pub fn set_direction(&mut self, direction: &str) {
        self.direction = Some(direction.to_string());
    }

    /// Declared layout direction, if any
    pub fn direction(&self) -> Option<&str> {
        self.direction.as_deref()
    }

    /// Set the diagram title
    pub fn set_title(&mut self, title: &str) {
        self.title = Some(title.to_string());
    }

    /// Diagram title, if any
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Where a transition endpoint lives relative to this database
    fn locate_endpoint(&self, id: &str) -> EndpointPlacement {
        // Terminal ids are always scoped to the current level; composites
        // have their own scoped terminals with the same internal ids, so
        // they must never be resolved into a nested database.
        if id == START_TERMINAL || id == END_TERMINAL {
            return EndpointPlacement::Local;
        }
        if self.state_index(id).is_some() {
            return EndpointPlacement::Local;
        }
        if let Some(idx) = self.regions.iter().position(|r| r.subtree_contains(id)) {
            return EndpointPlacement::InRegion(idx);
        }
        if let Some(idx) = self
            .composites
            .iter()
            .position(|(_, c)| c.subtree_contains(id))
        {
            return EndpointPlacement::InComposite(idx);
        }
        EndpointPlacement::Unknown
    }

    /// Add a transition, handling [*] as start or end terminal.
    ///
    /// Endpoint ids are resolved against the full nested tree (mermaid state
    /// ids are global; the first declaration wins placement): a reference to
    /// a state declared inside a composite attaches to that composite instead
    /// of creating a duplicate top-level state, and a transition whose both
    /// endpoints live inside the same composite is delegated into it.
    pub fn add_transition(&mut self, transition: EdgeData) -> Result<()> {
        // The database that takes the transition: a loop down the nest,
        // not a recursion
        let mut at = self;
        let mut transition = transition;
        loop {
            match at.place_transition(transition)? {
                Some((step, next)) => {
                    at = match step {
                        ScopeStep::Composite(k) => &mut at.composites[k].1,
                        ScopeStep::Region(k) => &mut at.regions[k],
                    };
                    transition = next;
                }
                None => return Ok(()),
            }
        }
    }

    /// Add a transition at this level, or give the nested database that
    /// takes it (both ends inside it) with the transition for it
    fn place_transition(&mut self, transition: EdgeData) -> Result<Option<(ScopeStep, EdgeData)>> {
        // Handle [*] specially - first as source = start, as target = end
        let from = if transition.from == "[*]" {
            self.has_start = true;
            START_TERMINAL.to_string()
        } else {
            transition.from.clone()
        };

        let to = if transition.to == "[*]" {
            self.has_end = true;
            END_TERMINAL.to_string()
        } else {
            transition.to.clone()
        };

        let from_loc = self.locate_endpoint(&from);
        let to_loc = self.locate_endpoint(&to);

        // Both endpoints live inside the same nested database: the
        // transition belongs there
        match (&from_loc, &to_loc) {
            (EndpointPlacement::InComposite(f), EndpointPlacement::InComposite(t)) if f == t => {
                let next = EdgeData {
                    from,
                    to,
                    edge_type: transition.edge_type,
                    label: transition.label,
                    style: transition.style,
                };
                return Ok(Some((ScopeStep::Composite(*f), next)));
            }
            (EndpointPlacement::InRegion(f), EndpointPlacement::InRegion(t)) if f == t => {
                let next = EdgeData {
                    from,
                    to,
                    edge_type: transition.edge_type,
                    label: transition.label,
                    style: transition.style,
                };
                return Ok(Some((ScopeStep::Region(*f), next)));
            }
            _ => {}
        }

        // Otherwise the transition renders at this level; endpoints inside a
        // composite attach to their composite ancestor
        let from = match from_loc {
            EndpointPlacement::InComposite(idx) => self.composites[idx].0.clone(),
            _ => from,
        };
        let to = match to_loc {
            EndpointPlacement::InComposite(idx) => self.composites[idx].0.clone(),
            _ => to,
        };

        // Ensure states exist
        self.ensure_state_internal(&from)?;
        self.ensure_state_internal(&to)?;

        // Create modified transition with internal IDs
        let modified = EdgeData {
            from,
            to,
            edge_type: transition.edge_type,
            label: transition.label,
            style: transition.style.clone(),
        };
        self.transitions.push(modified);
        Ok(None)
    }

    /// Check if diagram has a start terminal
    pub fn has_start_terminal(&self) -> bool {
        self.has_start
    }

    /// Check if diagram has an end terminal
    pub fn has_end_terminal(&self) -> bool {
        self.has_end
    }

    /// Get all states
    pub fn states(&self) -> &[NodeData] {
        &self.states
    }

    /// Get all transitions
    pub fn transitions(&self) -> &[EdgeData] {
        &self.transitions
    }

    /// Get state count
    pub fn state_count(&self) -> usize {
        self.states.len()
    }

    /// Get transition count
    pub fn transition_count(&self) -> usize {
        self.transitions.len()
    }

    /// Get state index (for layout)
    pub fn state_index(&self, id: &str) -> Option<usize> {
        self.state_positions.get(id).copied()
    }

    /// Clear all data
    pub fn clear_all(&mut self) {
        self.states.clear();
        self.state_positions.clear();
        self.transitions.clear();
        self.kinds.clear();
        self.composites.clear();
        self.class_defs.clear();
        self.state_classes.clear();
        self.inline_styles.clear();
        self.regions.clear();
        self.notes.clear();
        self.direction = None;
        self.title = None;
    }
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
        self.states.iter()
    }

    fn edges(&self) -> impl Iterator<Item = &Self::Edge> {
        self.transitions.iter()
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
            let child = db.composite_mut("First").unwrap();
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
