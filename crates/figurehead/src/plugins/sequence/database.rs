//! Sequence diagram database implementation
//!
//! Stores participants, messages, notes, blocks and grouping boxes
//! for sequence diagrams.

use crate::core::Database;
use anyhow::Result;

/// Line style for message arrows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    Dotted,
}

/// Arrow head style
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowHead {
    /// Filled arrow head (>>)
    Arrow,
    /// Open arrow head ()) - async
    Open,
    /// No arrow head (>)
    None,
    /// Cross head (x) - lost/destroy message
    Cross,
    /// Filled heads at both ends (<<->> / <<-->>)
    Bidirectional,
}

/// Complete arrow type combining line and head style
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrowType {
    pub line: LineStyle,
    pub head: ArrowHead,
}

impl ArrowType {
    pub fn solid_arrow() -> Self {
        Self {
            line: LineStyle::Solid,
            head: ArrowHead::Arrow,
        }
    }

    pub fn dotted_arrow() -> Self {
        Self {
            line: LineStyle::Dotted,
            head: ArrowHead::Arrow,
        }
    }

    pub fn solid_open() -> Self {
        Self {
            line: LineStyle::Solid,
            head: ArrowHead::None,
        }
    }

    pub fn dotted_open() -> Self {
        Self {
            line: LineStyle::Dotted,
            head: ArrowHead::None,
        }
    }

    pub fn solid_async() -> Self {
        Self {
            line: LineStyle::Solid,
            head: ArrowHead::Open,
        }
    }

    pub fn dotted_async() -> Self {
        Self {
            line: LineStyle::Dotted,
            head: ArrowHead::Open,
        }
    }

    pub fn solid_cross() -> Self {
        Self {
            line: LineStyle::Solid,
            head: ArrowHead::Cross,
        }
    }

    pub fn dotted_cross() -> Self {
        Self {
            line: LineStyle::Dotted,
            head: ArrowHead::Cross,
        }
    }

    pub fn solid_bidirectional() -> Self {
        Self {
            line: LineStyle::Solid,
            head: ArrowHead::Bidirectional,
        }
    }

    pub fn dotted_bidirectional() -> Self {
        Self {
            line: LineStyle::Dotted,
            head: ArrowHead::Bidirectional,
        }
    }
}

impl Default for ArrowType {
    fn default() -> Self {
        Self::solid_arrow()
    }
}

/// Kind of participant declaration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticipantKind {
    /// Regular participant (rectangular box)
    #[default]
    Participant,
    /// Actor (stick-figure style in mermaid; decorated box here)
    Actor,
}

/// A participant in the sequence diagram
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// Unique identifier used in messages
    pub id: String,
    /// Display label (may differ from id via "as" syntax)
    pub label: String,
    /// Declaration kind (participant vs actor)
    pub kind: ParticipantKind,
}

impl Participant {
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            label: id.clone(),
            id,
            kind: ParticipantKind::default(),
        }
    }

    pub fn with_label(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: ParticipantKind::default(),
        }
    }

    pub fn with_kind(mut self, kind: ParticipantKind) -> Self {
        self.kind = kind;
        self
    }
}

/// A message between participants
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Source participant id
    pub from: String,
    /// Target participant id
    pub to: String,
    /// Message label (may contain embedded newlines from `<br/>`)
    pub label: String,
    /// Arrow style
    pub arrow: ArrowType,
    /// `->>+` suffix: activate the target on arrival
    pub activate_target: bool,
    /// `->>-` suffix: deactivate the source on departure
    pub deactivate_source: bool,
    /// Autonumber sequence number, if autonumbering is active
    pub number: Option<u32>,
}

impl Message {
    pub fn new(from: impl Into<String>, to: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            label: label.into(),
            arrow: ArrowType::default(),
            activate_target: false,
            deactivate_source: false,
            number: None,
        }
    }

    pub fn with_arrow(mut self, arrow: ArrowType) -> Self {
        self.arrow = arrow;
        self
    }

    pub fn with_number(mut self, number: u32) -> Self {
        self.number = Some(number);
        self
    }
}

/// Note placement relative to lifelines
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotePosition {
    LeftOf,
    RightOf,
    Over,
}

/// A note attached to one or two lifelines
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub position: NotePosition,
    /// One participant (left of/right of/over) or two (over A,B)
    pub participants: Vec<String>,
    /// Note text (may contain embedded newlines from `<br/>`)
    pub text: String,
}

/// Block kind for framed sections (loop/alt/opt/par/critical/break/rect)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Loop,
    Alt,
    Opt,
    Par,
    Critical,
    Break,
    Rect,
}

impl BlockKind {
    /// The keyword shown in the frame label
    pub fn keyword(&self) -> &'static str {
        match self {
            BlockKind::Loop => "loop",
            BlockKind::Alt => "alt",
            BlockKind::Opt => "opt",
            BlockKind::Par => "par",
            BlockKind::Critical => "critical",
            BlockKind::Break => "break",
            BlockKind::Rect => "",
        }
    }
}

/// Sequence item - a message, note, block marker, or activation change,
/// in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SequenceItem {
    Message(Message),
    Note(Note),
    BlockStart {
        kind: BlockKind,
        label: String,
    },
    /// Section divider inside a block (else / and / option)
    BlockDivider {
        label: String,
    },
    BlockEnd,
    Activate(String),
    Deactivate(String),
    /// `create participant X` — X's lifeline starts at the next message
    /// involving it
    Create(String),
    /// `destroy X` — X's lifeline ends (with an ✕) at the next message
    /// involving it
    Destroy(String),
}

/// A `box`..`end` grouping of participants (rendered around headers)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipantBox {
    pub label: String,
    pub participants: Vec<String>,
}

/// Sequence diagram database
#[derive(Debug, Default)]
pub struct SequenceDatabase {
    participants: Vec<Participant>,
    items: Vec<SequenceItem>,
    boxes: Vec<ParticipantBox>,
    title: Option<String>,
}

impl SequenceDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a participant (maintains order)
    pub fn add_participant(&mut self, participant: Participant) -> Result<()> {
        // Don't add duplicates
        if !self.participants.iter().any(|p| p.id == participant.id) {
            self.participants.push(participant);
        }
        Ok(())
    }

    /// Add a participant by id only (creates implicit participant)
    pub fn ensure_participant(&mut self, id: &str) -> Result<()> {
        if !self.participants.iter().any(|p| p.id == id) {
            self.participants.push(Participant::new(id));
        }
        Ok(())
    }

    /// Add a message
    pub fn add_message(&mut self, message: Message) -> Result<()> {
        // Ensure participants exist
        self.ensure_participant(&message.from)?;
        self.ensure_participant(&message.to)?;
        self.items.push(SequenceItem::Message(message));
        Ok(())
    }

    /// Add a note
    pub fn add_note(&mut self, note: Note) -> Result<()> {
        for p in &note.participants {
            self.ensure_participant(p)?;
        }
        self.items.push(SequenceItem::Note(note));
        Ok(())
    }

    /// Add any sequence item
    pub fn add_item(&mut self, item: SequenceItem) {
        self.items.push(item);
    }

    /// Add a participant grouping box
    pub fn add_box(&mut self, participant_box: ParticipantBox) {
        self.boxes.push(participant_box);
    }

    /// Register a participant into the most recently added box
    pub fn add_participant_to_last_box(&mut self, id: &str) {
        if let Some(b) = self.boxes.last_mut() {
            if !b.participants.iter().any(|p| p == id) {
                b.participants.push(id.to_string());
            }
        }
    }

    /// Set the diagram title
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }

    /// Get the diagram title, if any
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Get all participants in order
    pub fn participants(&self) -> &[Participant] {
        &self.participants
    }

    /// Get all items (messages, notes and block markers)
    pub fn items(&self) -> &[SequenceItem] {
        &self.items
    }

    /// Get all participant grouping boxes
    pub fn boxes(&self) -> &[ParticipantBox] {
        &self.boxes
    }

    /// Get only messages (filtering out other items)
    pub fn messages(&self) -> impl Iterator<Item = &Message> {
        self.items.iter().filter_map(|item| match item {
            SequenceItem::Message(m) => Some(m),
            _ => None,
        })
    }

    /// Get participant count
    pub fn participant_count(&self) -> usize {
        self.participants.len()
    }

    /// Get message count
    pub fn message_count(&self) -> usize {
        self.messages().count()
    }

    /// Get participant index (for layout)
    pub fn participant_index(&self, id: &str) -> Option<usize> {
        self.participants.iter().position(|p| p.id == id)
    }

    /// Clear all data
    pub fn clear_all(&mut self) {
        self.participants.clear();
        self.items.clear();
        self.boxes.clear();
        self.title = None;
    }
}

/// Database trait implementation for SequenceDatabase
///
/// Maps Participant to Node and Message to Edge for trait compatibility.
impl Database for SequenceDatabase {
    type Node = Participant;
    type Edge = Message;

    fn add_node(&mut self, node: Self::Node) -> Result<()> {
        self.add_participant(node)
    }

    fn add_edge(&mut self, edge: Self::Edge) -> Result<()> {
        self.add_message(edge)
    }

    fn get_node(&self, id: &str) -> Option<&Self::Node> {
        self.participants.iter().find(|p| p.id == id)
    }

    fn nodes(&self) -> impl Iterator<Item = &Self::Node> {
        self.participants.iter()
    }

    fn edges(&self) -> impl Iterator<Item = &Self::Edge> {
        self.messages()
    }

    fn clear(&mut self) {
        self.clear_all()
    }

    fn node_count(&self) -> usize {
        self.participant_count()
    }

    fn edge_count(&self) -> usize {
        self.message_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_add_participant() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::new("Alice")).unwrap();
        db.add_participant(Participant::new("Bob")).unwrap();
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_no_duplicate_participants() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::new("Alice")).unwrap();
        db.add_participant(Participant::new("Alice")).unwrap();
        assert_eq!(db.participant_count(), 1);
    }

    #[test]
    fn test_add_message_creates_implicit_participants() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("Alice", "Bob", "Hello"))
            .unwrap();
        assert_eq!(db.participant_count(), 2);
        assert_eq!(db.message_count(), 1);
    }

    #[test]
    fn test_participant_order_preserved() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::new("Charlie")).unwrap();
        db.add_message(Message::new("Alice", "Bob", "Hi")).unwrap();

        let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(names, vec!["Charlie", "Alice", "Bob"]);
    }

    #[test]
    fn test_participant_with_alias() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::with_label("A", "Alice"))
            .unwrap();
        assert_eq!(db.participants()[0].id, "A");
        assert_eq!(db.participants()[0].label, "Alice");
    }

    #[test]
    fn test_participant_kind() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::new("User").with_kind(ParticipantKind::Actor))
            .unwrap();
        assert_eq!(db.participants()[0].kind, ParticipantKind::Actor);
        // Implicit participants default to Participant kind
        db.ensure_participant("Sys").unwrap();
        assert_eq!(db.participants()[1].kind, ParticipantKind::Participant);
    }

    #[test]
    fn test_note_ensures_participants() {
        let mut db = SequenceDatabase::new();
        db.add_note(Note {
            position: NotePosition::Over,
            participants: vec!["Alice".into(), "Bob".into()],
            text: "hi".into(),
        })
        .unwrap();
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_boxes() {
        let mut db = SequenceDatabase::new();
        db.add_box(ParticipantBox {
            label: "Group".into(),
            participants: vec![],
        });
        db.add_participant_to_last_box("Alice");
        db.add_participant_to_last_box("Alice");
        assert_eq!(db.boxes().len(), 1);
        assert_eq!(db.boxes()[0].participants, vec!["Alice"]);
    }
}
