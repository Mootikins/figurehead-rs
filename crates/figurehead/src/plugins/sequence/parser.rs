//! Sequence diagram parser
//!
//! Parses sequence diagram syntax into the database. Line-oriented parser
//! that tolerates comments, blank lines, CRLF endings, indentation and
//! YAML frontmatter, and gracefully ignores terminal-meaningless features
//! (links, properties, accessibility statements, styling).

use super::database::{
    ArrowType, BlockKind, Message, Note, NotePosition, Participant, ParticipantBox,
    ParticipantKind, SequenceDatabase, SequenceItem,
};
use crate::core::Parser;
use anyhow::Result;
use tracing::{debug, span, trace, warn, Level};

/// Constructor for an [`ArrowType`]
type ArrowCtor = fn() -> ArrowType;

/// Arrow patterns, longest-first so a position-scan picks the right one
const ARROW_PATTERNS: &[(&str, ArrowCtor)] = &[
    ("<<-->>", ArrowType::dotted_bidirectional),
    ("<<->>", ArrowType::solid_bidirectional),
    ("-->>", ArrowType::dotted_arrow),
    ("->>", ArrowType::solid_arrow),
    ("--x", ArrowType::dotted_cross),
    ("-x", ArrowType::solid_cross),
    ("--)", ArrowType::dotted_async),
    ("-)", ArrowType::solid_async),
    ("-->", ArrowType::dotted_open),
    ("->", ArrowType::solid_open),
];

/// CSS color keywords recognized at the start of a `box` label
const BOX_COLORS: &[&str] = &[
    "transparent",
    "aqua",
    "black",
    "blue",
    "brown",
    "coral",
    "crimson",
    "cyan",
    "fuchsia",
    "gold",
    "gray",
    "green",
    "grey",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lightblue",
    "lightgreen",
    "lightgrey",
    "lightyellow",
    "lime",
    "magenta",
    "maroon",
    "navy",
    "olive",
    "orange",
    "orchid",
    "pink",
    "plum",
    "purple",
    "red",
    "salmon",
    "silver",
    "tan",
    "teal",
    "violet",
    "white",
    "yellow",
];

/// Autonumber counter state
#[derive(Debug, Clone, Copy)]
struct AutoNumber {
    next: u32,
    step: u32,
}

/// Nested `end`-terminated context (blocks vs boxes)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Context {
    Block,
    Box,
}

#[derive(Debug, Default)]
struct ParseState {
    stack: Vec<Context>,
    autonumber: Option<AutoNumber>,
    in_acc_descr: bool,
}

/// Sequence diagram parser
pub struct SequenceParser;

impl SequenceParser {
    pub fn new() -> Self {
        Self
    }

    /// Case-insensitively strip a leading keyword followed by a word
    /// boundary. Returns the trimmed remainder if the keyword matches.
    fn strip_keyword<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
        // The boundary check also guards against multibyte characters
        // straddling the keyword length (split_at would panic otherwise).
        if line.len() < keyword.len() || !line.is_char_boundary(keyword.len()) {
            return None;
        }
        let (head, rest) = line.split_at(keyword.len());
        if !head.eq_ignore_ascii_case(keyword) {
            return None;
        }
        // Word boundary: end of line, whitespace, or ':' (for `title:`)
        match rest.chars().next() {
            None => Some(""),
            Some(c) if c.is_whitespace() || c == ':' => Some(rest.trim_start()),
            _ => None,
        }
    }

    /// Look up a named HTML entity (the common names mermaid documents
    /// support via `#name;` syntax)
    fn named_entity(name: &str) -> Option<char> {
        Some(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "semi" => ';',
            "colon" => ':',
            "comma" => ',',
            "nbsp" => ' ',
            "hearts" => '♥',
            "diams" => '♦',
            "clubs" => '♣',
            "spades" => '♠',
            "copy" => '©',
            "reg" => '®',
            "trade" => '™',
            "deg" => '°',
            "plusmn" => '±',
            "times" => '×',
            "divide" => '÷',
            "infin" => '∞',
            "larr" => '←',
            "rarr" => '→',
            "uarr" => '↑',
            "darr" => '↓',
            "harr" => '↔',
            "mdash" => '—',
            "ndash" => '–',
            "hellip" => '…',
            "bull" => '•',
            "middot" => '·',
            "sect" => '§',
            "para" => '¶',
            "laquo" => '«',
            "raquo" => '»',
            "euro" => '€',
            "pound" => '£',
            "cent" => '¢',
            "yen" => '¥',
            _ => return None,
        })
    }

    /// Decode HTML entity escapes: numeric (`#59;` -> `;`, `#9829;` -> `♥`)
    /// and named (`#amp;` -> `&`, `#infin;` -> `∞`)
    fn decode_entities(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c == '#' {
                // Look for an alphanumeric body followed by ';'
                let rest = &text[i + 1..];
                if let Some(end) = rest.find(';') {
                    let code = &rest[..end];
                    let decoded = if !code.is_empty() && code.chars().all(|d| d.is_ascii_digit()) {
                        code.parse::<u32>().ok().and_then(char::from_u32)
                    } else {
                        Self::named_entity(code)
                    };
                    if let Some(decoded) = decoded {
                        out.push(decoded);
                        // Skip past the entity
                        for _ in 0..end + 1 {
                            chars.next();
                        }
                        continue;
                    }
                }
            }
            out.push(c);
        }
        out
    }

    /// Normalize a message/note label: strip wrap prefixes, convert
    /// `<br/>` variants to newlines, decode entity escapes.
    fn clean_label(label: &str) -> String {
        let label = label.trim();
        let label = label
            .strip_prefix("wrap:")
            .or_else(|| label.strip_prefix("nowrap:"))
            .unwrap_or(label)
            .trim();
        let label = label
            .replace("<br/>", "\n")
            .replace("<br />", "\n")
            .replace("<br>", "\n");
        Self::decode_entities(&label)
    }

    /// Split a line into statements on ';', but keep entity escapes like
    /// `#59;` intact (their terminating ';' is part of the escape).
    fn split_statements(line: &str) -> Vec<&str> {
        let mut parts = Vec::new();
        let bytes = line.as_bytes();
        let mut start = 0;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b';' {
                // Is this ';' terminating an entity escape (#digits; / #name;)?
                let is_entity_end = {
                    let before = &line[start..i];
                    before
                        .rfind('#')
                        .map(|h| {
                            let body = &before[h + 1..];
                            !body.is_empty() && body.chars().all(|c| c.is_ascii_alphanumeric())
                        })
                        .unwrap_or(false)
                };
                if !is_entity_end {
                    parts.push(&line[start..i]);
                    start = i + 1;
                }
            }
            i += 1;
        }
        parts.push(&line[start..]);
        parts
    }

    /// Parse a message line like "Alice->>Bob: Hello".
    /// Scans left-to-right for the earliest arrow match (longest pattern
    /// wins at each position) so arrows inside labels are not mistaken
    /// for the message arrow.
    fn parse_message_line(&self, line: &str) -> Option<Message> {
        // The arrow always precedes the label colon
        let colon_pos = line.find(':')?;
        let region = &line[..colon_pos];

        let mut found: Option<(usize, &str, ArrowType)> = None;
        'outer: for pos in 0..region.len() {
            if !region.is_char_boundary(pos) {
                continue;
            }
            for (pat, ctor) in ARROW_PATTERNS {
                if region[pos..].starts_with(pat) {
                    found = Some((pos, pat, ctor()));
                    break 'outer;
                }
            }
        }
        let (arrow_pos, arrow_str, arrow) = found?;

        let mut from = line[..arrow_pos].trim();
        let mut to = line[arrow_pos + arrow_str.len()..colon_pos].trim();
        let label = line[colon_pos + 1..].trim();

        // Activation shorthand: `A->>+B:` activates B, `B-->>-A:` deactivates B
        let mut activate_target = false;
        let mut deactivate_source = false;
        if let Some(stripped) = to.strip_prefix('+') {
            activate_target = true;
            to = stripped.trim();
        } else if let Some(stripped) = to.strip_prefix('-') {
            deactivate_source = true;
            to = stripped.trim();
        }

        // Central-connection fork extension `()`: degrade to plain arrow
        if let Some(stripped) = from.strip_suffix("()") {
            from = stripped.trim();
        }
        if let Some(stripped) = to.strip_prefix("()") {
            to = stripped.trim();
        }

        if from.is_empty() || to.is_empty() {
            return None;
        }

        let mut msg = Message::new(from, to, Self::clean_label(label)).with_arrow(arrow);
        msg.activate_target = activate_target;
        msg.deactivate_source = deactivate_source;
        Some(msg)
    }

    /// Parse a participant declaration after the keyword has been
    /// stripped: `Alice`, `A as Alice`, `Alice@{ "type": "database" }`.
    fn parse_participant_decl(rest: &str, kind: ParticipantKind) -> Option<Participant> {
        let mut rest = rest.trim().to_string();
        if rest.is_empty() {
            return None;
        }

        // `@{ ... }` participant config: strip it, honoring "alias"
        let mut config_alias: Option<String> = None;
        if let Some(at_pos) = rest.find("@{") {
            if let Some(close) = rest[at_pos..].find('}') {
                let config = rest[at_pos + 2..at_pos + close].to_string();
                // Light-touch alias extraction from the JSON-ish config
                if let Some(alias_pos) = config.find("\"alias\"") {
                    let tail = &config[alias_pos + 7..];
                    if let Some(q1) = tail.find('"') {
                        if let Some(q2) = tail[q1 + 1..].find('"') {
                            config_alias = Some(tail[q1 + 1..q1 + 1 + q2].to_string());
                        }
                    }
                }
                let after_config = rest[at_pos + close + 1..].trim_start().to_string();
                rest.truncate(at_pos);
                let mut rebuilt = rest.trim_end().to_string();
                if !after_config.is_empty() {
                    rebuilt.push(' ');
                    rebuilt.push_str(&after_config);
                }
                rest = rebuilt;
            }
        }

        // Trailing `as Label` wins over config alias
        let mut explicit_label: Option<String> = None;
        if let Some(as_pos) = rest.find(" as ") {
            explicit_label = Some(clean_participant_label(rest[as_pos + 4..].trim()));
            rest.truncate(as_pos);
        }

        let id = rest.trim().to_string();
        if id.is_empty() {
            return None;
        }
        let label = explicit_label
            .or(config_alias.map(|a| clean_participant_label(&a)))
            .unwrap_or_else(|| clean_participant_label(&id));
        Some(Participant::with_label(id, label).with_kind(kind))
    }

    /// Parse a note statement after the `note` keyword:
    /// `left of A: text`, `right of A: text`, `over A[,B]: text`.
    fn parse_note(rest: &str) -> Option<Note> {
        let lower = rest.to_ascii_lowercase();
        let (position, after_kw) = if lower.starts_with("left of") {
            (NotePosition::LeftOf, rest[7..].trim_start())
        } else if lower.starts_with("right of") {
            (NotePosition::RightOf, rest[8..].trim_start())
        } else if lower.starts_with("over") {
            (NotePosition::Over, rest[4..].trim_start())
        } else {
            return None;
        };

        let colon = after_kw.find(':')?;
        let targets = after_kw[..colon].trim();
        let text = after_kw[colon + 1..].trim();

        let participants: Vec<String> = targets
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if participants.is_empty() {
            return None;
        }
        // left of / right of take a single participant
        let participants = match position {
            NotePosition::Over => participants.into_iter().take(2).collect(),
            _ => participants.into_iter().take(1).collect(),
        };

        Some(Note {
            position,
            participants,
            text: Self::clean_label(text),
        })
    }

    /// Parse a `box` header: `box Purple Alice & John`, `box transparent Aqua`.
    /// A leading `transparent` and/or color word (or rgb()/rgba()) is
    /// stripped from the label.
    fn parse_box_label(rest: &str) -> String {
        let mut rest = rest.trim();
        // strip rgb()/rgba() colors
        let lower = rest.to_ascii_lowercase();
        if lower.starts_with("rgb(") || lower.starts_with("rgba(") {
            if let Some(close) = rest.find(')') {
                rest = rest[close + 1..].trim_start();
            }
        } else {
            // strip up to two leading color words (e.g. "transparent Aqua")
            for _ in 0..2 {
                let first_word = rest.split_whitespace().next().unwrap_or("");
                if BOX_COLORS.contains(&first_word.to_ascii_lowercase().as_str()) {
                    rest = rest[first_word.len()..].trim_start();
                } else {
                    break;
                }
            }
        }
        Self::decode_entities(rest)
    }

    /// Handle a single statement. Returns Ok(()) always (lenient parser).
    fn handle_statement(
        &self,
        stmt: &str,
        database: &mut SequenceDatabase,
        state: &mut ParseState,
    ) -> Result<()> {
        let line = stmt.trim();
        if line.is_empty() || line.starts_with("%%") {
            return Ok(());
        }

        // Diagram header
        if line.to_ascii_lowercase().starts_with("sequencediagram") {
            return Ok(());
        }

        // Graceful-ignore statements (meaningless in a terminal)
        for ignored in ["link", "links", "properties", "details"] {
            if Self::strip_keyword(line, ignored).is_some() {
                trace!(statement = %line, "Ignoring terminal-meaningless statement");
                return Ok(());
            }
        }
        // Accessibility statements
        if let Some(rest) = Self::strip_keyword(line, "accDescr") {
            if rest.starts_with('{') && !rest.contains('}') {
                state.in_acc_descr = true;
            }
            return Ok(());
        }
        if Self::strip_keyword(line, "accTitle").is_some() {
            return Ok(());
        }

        // Title
        if let Some(rest) = Self::strip_keyword(line, "title") {
            let title = rest.strip_prefix(':').unwrap_or(rest).trim();
            if !title.is_empty() {
                database.set_title(Self::decode_entities(title));
            }
            return Ok(());
        }

        // Autonumber
        if let Some(rest) = Self::strip_keyword(line, "autonumber") {
            let rest = rest.trim();
            if rest.eq_ignore_ascii_case("off") {
                state.autonumber = None;
            } else {
                let mut nums = rest
                    .split_whitespace()
                    .filter_map(|w| w.parse::<u32>().ok());
                let next = nums.next().unwrap_or(1);
                let step = nums.next().unwrap_or(1);
                state.autonumber = Some(AutoNumber { next, step });
            }
            return Ok(());
        }

        // Participant / actor declarations (also `create participant ...`)
        let created = Self::strip_keyword(line, "create");
        let decl_line = created.unwrap_or(line);
        for (kw, kind) in [
            ("participant", ParticipantKind::Participant),
            ("actor", ParticipantKind::Actor),
        ] {
            if let Some(rest) = Self::strip_keyword(decl_line, kw) {
                if let Some(p) = Self::parse_participant_decl(rest, kind) {
                    let id = p.id.clone();
                    database.add_participant(p)?;
                    if state.stack.last() == Some(&Context::Box) {
                        database.add_participant_to_last_box(&id);
                    }
                    if created.is_some() {
                        database.add_item(SequenceItem::Create(id));
                    }
                } else {
                    warn!(statement = %line, "Malformed participant declaration");
                }
                return Ok(());
            }
        }
        // destroy lifecycle: terminate the lifeline at the next message
        if let Some(rest) = Self::strip_keyword(line, "destroy") {
            if !rest.is_empty() {
                database.add_item(SequenceItem::Destroy(rest.to_string()));
            }
            return Ok(());
        }

        // Notes
        if let Some(rest) = Self::strip_keyword(line, "note") {
            if let Some(note) = Self::parse_note(rest) {
                database.add_note(note)?;
            } else {
                warn!(statement = %line, "Malformed note statement");
            }
            return Ok(());
        }

        // Activations
        if let Some(rest) = Self::strip_keyword(line, "activate") {
            if !rest.is_empty() {
                database.ensure_participant(rest)?;
                database.add_item(SequenceItem::Activate(rest.to_string()));
            }
            return Ok(());
        }
        if let Some(rest) = Self::strip_keyword(line, "deactivate") {
            if !rest.is_empty() {
                database.add_item(SequenceItem::Deactivate(rest.to_string()));
            }
            return Ok(());
        }

        // Participant grouping box
        if let Some(rest) = Self::strip_keyword(line, "box") {
            database.add_box(ParticipantBox {
                label: Self::parse_box_label(rest),
                participants: Vec::new(),
            });
            state.stack.push(Context::Box);
            return Ok(());
        }

        // Blocks
        for (kw, kind) in [
            ("loop", BlockKind::Loop),
            ("alt", BlockKind::Alt),
            ("opt", BlockKind::Opt),
            ("par_over", BlockKind::Par),
            ("par", BlockKind::Par),
            ("critical", BlockKind::Critical),
            ("break", BlockKind::Break),
        ] {
            if let Some(rest) = Self::strip_keyword(line, kw) {
                database.add_item(SequenceItem::BlockStart {
                    kind,
                    label: Self::clean_label(rest),
                });
                state.stack.push(Context::Block);
                return Ok(());
            }
        }
        // rect: parse-and-frame, ignoring the color argument
        if Self::strip_keyword(line, "rect").is_some() {
            database.add_item(SequenceItem::BlockStart {
                kind: BlockKind::Rect,
                label: String::new(),
            });
            state.stack.push(Context::Block);
            return Ok(());
        }

        // Block dividers
        for kw in ["else", "and", "option"] {
            if let Some(rest) = Self::strip_keyword(line, kw) {
                if state.stack.last() == Some(&Context::Block) {
                    database.add_item(SequenceItem::BlockDivider {
                        label: Self::clean_label(rest),
                    });
                }
                return Ok(());
            }
        }

        // End of block or box
        if line.eq_ignore_ascii_case("end") {
            match state.stack.pop() {
                Some(Context::Block) => database.add_item(SequenceItem::BlockEnd),
                Some(Context::Box) => {}
                None => warn!("'end' without matching block or box"),
            }
            return Ok(());
        }

        // Messages
        if let Some(mut msg) = self.parse_message_line(line) {
            if let Some(auto) = &mut state.autonumber {
                msg.number = Some(auto.next);
                auto.next = auto.next.saturating_add(auto.step);
            }
            database.add_message(msg)?;
            return Ok(());
        }

        debug!(statement = %line, "Skipping unrecognized line");
        Ok(())
    }
}

fn clean_participant_label(label: &str) -> String {
    // Participant boxes are single-row: <br/> becomes a space
    let label = label
        .replace("<br/>", " ")
        .replace("<br />", " ")
        .replace("<br>", " ");
    SequenceParser::decode_entities(label.trim())
}

impl Default for SequenceParser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser<SequenceDatabase> for SequenceParser {
    fn parse(&self, input: &str, database: &mut SequenceDatabase) -> Result<()> {
        let parse_span = span!(Level::INFO, "parse_sequence", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting sequence parsing");

        let mut state = ParseState::default();
        let mut lines = input.lines();

        // Tolerate a YAML frontmatter block delimited by --- at the top
        let mut buffered: Vec<&str> = Vec::new();
        let mut in_frontmatter = false;
        let mut first_content_seen = false;
        for line in &mut lines {
            let trimmed = line.trim();
            if !first_content_seen {
                if trimmed.is_empty() {
                    continue;
                }
                first_content_seen = true;
                if trimmed == "---" {
                    in_frontmatter = true;
                    continue;
                }
            } else if in_frontmatter {
                if trimmed == "---" {
                    in_frontmatter = false;
                }
                continue;
            }
            buffered.push(line);
        }

        for line in buffered {
            let trimmed = line.trim();
            if state.in_acc_descr {
                if trimmed.contains('}') {
                    state.in_acc_descr = false;
                }
                continue;
            }
            if trimmed.is_empty() {
                continue;
            }
            // Comment lines are stripped whole (never split on ';')
            if trimmed.starts_with("%%") {
                continue;
            }
            for stmt in Self::split_statements(trimmed) {
                self.handle_statement(stmt, database, &mut state)?;
            }
        }

        debug!(
            participants = database.participant_count(),
            messages = database.message_count(),
            "Sequence parsing completed"
        );
        Ok(())
    }

    fn name(&self) -> &'static str {
        "sequence"
    }

    fn version(&self) -> &'static str {
        "0.2.0"
    }

    fn can_parse(&self, input: &str) -> bool {
        let lower = input.to_lowercase();
        lower.contains("sequencediagram") || lower.contains("->>")
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{ArrowHead, LineStyle};
    use super::*;

    #[test]
    fn test_parse_simple_message() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse("sequenceDiagram\n    Alice->>Bob: Hello", &mut db)
            .unwrap();

        assert_eq!(db.participant_count(), 2);
        assert_eq!(db.message_count(), 1);

        let msg = db.messages().next().unwrap();
        assert_eq!(msg.from, "Alice");
        assert_eq!(msg.to, "Bob");
        assert_eq!(msg.label, "Hello");
        assert_eq!(msg.arrow.line, LineStyle::Solid);
        assert_eq!(msg.arrow.head, ArrowHead::Arrow);
    }

    #[test]
    fn test_parse_dotted_arrow() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse("sequenceDiagram\n    Bob-->>Alice: Response", &mut db)
            .unwrap();

        let msg = db.messages().next().unwrap();
        assert_eq!(msg.arrow.line, LineStyle::Dotted);
        assert_eq!(msg.arrow.head, ArrowHead::Arrow);
    }

    #[test]
    fn test_parse_open_arrows() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    A->B: No head\n    C-->D: Dotted no head",
                &mut db,
            )
            .unwrap();

        let messages: Vec<_> = db.messages().collect();
        assert_eq!(messages[0].arrow.head, ArrowHead::None);
        assert_eq!(messages[0].arrow.line, LineStyle::Solid);
        assert_eq!(messages[1].arrow.head, ArrowHead::None);
        assert_eq!(messages[1].arrow.line, LineStyle::Dotted);
    }

    #[test]
    fn test_parse_explicit_participant() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    participant Alice\n    participant Bob\n    Bob->>Alice: Hi",
                &mut db,
            )
            .unwrap();

        // Explicit participants come first
        let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(names, vec!["Alice", "Bob"]);
    }

    #[test]
    fn test_parse_participant_alias() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser.parse("sequenceDiagram\n    participant A as Alice\n    participant B as Bob\n    A->>B: Hello", &mut db).unwrap();

        assert_eq!(db.participants()[0].id, "A");
        assert_eq!(db.participants()[0].label, "Alice");
        assert_eq!(db.participants()[1].id, "B");
        assert_eq!(db.participants()[1].label, "Bob");
    }

    #[test]
    fn test_parse_actor_keyword() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    actor User\n    User->>System: Request",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.participant_count(), 2);
        assert_eq!(db.participants()[0].id, "User");
        assert_eq!(db.participants()[0].kind, ParticipantKind::Actor);
        assert_eq!(db.participants()[1].kind, ParticipantKind::Participant);
    }

    #[test]
    fn test_parse_multiple_messages() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        let input = r#"sequenceDiagram
            Alice->>Bob: Hello
            Bob-->>Alice: Hi there
            Alice->>Bob: How are you?"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.message_count(), 3);
    }

    #[test]
    fn test_parse_async_arrow() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse("sequenceDiagram\n    A-)B: Async message", &mut db)
            .unwrap();

        let msg = db.messages().next().unwrap();
        assert_eq!(msg.arrow.line, LineStyle::Solid);
        assert_eq!(msg.arrow.head, ArrowHead::Open);
    }

    #[test]
    fn test_parse_cross_arrows() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    A-xB: lost\n    B--xA: also lost",
                &mut db,
            )
            .unwrap();

        let messages: Vec<_> = db.messages().collect();
        assert_eq!(messages[0].arrow.head, ArrowHead::Cross);
        assert_eq!(messages[0].arrow.line, LineStyle::Solid);
        assert_eq!(messages[1].arrow.head, ArrowHead::Cross);
        assert_eq!(messages[1].arrow.line, LineStyle::Dotted);
    }

    #[test]
    fn test_parse_bidirectional_arrows() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    Alice<<->>John: Hi\n    Alice<<-->>John: Bye",
                &mut db,
            )
            .unwrap();

        let messages: Vec<_> = db.messages().collect();
        assert_eq!(messages[0].from, "Alice");
        assert_eq!(messages[0].to, "John");
        assert_eq!(messages[0].arrow.head, ArrowHead::Bidirectional);
        assert_eq!(messages[0].arrow.line, LineStyle::Solid);
        assert_eq!(messages[1].arrow.line, LineStyle::Dotted);
    }

    #[test]
    fn test_comment_with_arrow_not_parsed() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    %% Alice->>Bob: old msg\n    Alice->>Bob: real",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.participant_count(), 2);
        assert_eq!(db.message_count(), 1);
        assert_eq!(db.messages().next().unwrap().label, "real");
    }

    #[test]
    fn test_activation_suffix_not_in_participant_id() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    Alice->>+John: Hello\n    John-->>-Alice: Great!",
                &mut db,
            )
            .unwrap();

        let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(names, vec!["Alice", "John"]);
        let msgs: Vec<_> = db.messages().collect();
        assert!(msgs[0].activate_target);
        assert!(msgs[1].deactivate_source);
    }

    #[test]
    fn test_loop_block_items() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    loop Every minute\n        John-->Alice: Great!\n    end",
                &mut db,
            )
            .unwrap();

        let items = db.items();
        assert!(matches!(
            &items[0],
            SequenceItem::BlockStart {
                kind: BlockKind::Loop,
                label
            } if label == "Every minute"
        ));
        assert!(matches!(&items[1], SequenceItem::Message(_)));
        assert!(matches!(&items[2], SequenceItem::BlockEnd));
    }

    #[test]
    fn test_note_parsing() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    Note over Alice,John: A typical interaction\n    Note right of John: hmm",
                &mut db,
            )
            .unwrap();

        let notes: Vec<_> = db
            .items()
            .iter()
            .filter_map(|i| match i {
                SequenceItem::Note(n) => Some(n),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].position, NotePosition::Over);
        assert_eq!(notes[0].participants, vec!["Alice", "John"]);
        assert_eq!(notes[0].text, "A typical interaction");
        assert_eq!(notes[1].position, NotePosition::RightOf);
    }

    #[test]
    fn test_autonumber() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    autonumber\n    A->>B: one\n    B->>A: two\n    autonumber off\n    A->>B: three",
                &mut db,
            )
            .unwrap();

        let numbers: Vec<_> = db.messages().map(|m| m.number).collect();
        assert_eq!(numbers, vec![Some(1), Some(2), None]);
    }

    #[test]
    fn test_autonumber_start_step() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    autonumber 10 10\n    A->>B: one\n    B->>A: two",
                &mut db,
            )
            .unwrap();

        let numbers: Vec<_> = db.messages().map(|m| m.number).collect();
        assert_eq!(numbers, vec![Some(10), Some(20)]);
    }

    #[test]
    fn test_title_statement() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    title Animal Sounds\n    A->>B: moo",
                &mut db,
            )
            .unwrap();
        assert_eq!(db.title(), Some("Animal Sounds"));

        let mut db2 = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    title: Animal Sounds\n    A->>B: moo",
                &mut db2,
            )
            .unwrap();
        assert_eq!(db2.title(), Some("Animal Sounds"));
    }

    #[test]
    fn test_box_grouping() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    box Purple Alice & John\n    participant A\n    participant J\n    end\n    A->>J: Hi",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.boxes().len(), 1);
        assert_eq!(db.boxes()[0].label, "Alice & John");
        assert_eq!(db.boxes()[0].participants, vec!["A", "J"]);
        // The box's `end` must not emit a BlockEnd
        assert!(!db
            .items()
            .iter()
            .any(|i| matches!(i, SequenceItem::BlockEnd)));
    }

    #[test]
    fn test_frontmatter_tolerated() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "---\ntitle: Order flow\nconfig:\n  theme: forest\n---\nsequenceDiagram\n    A->>B: Hi",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.message_count(), 1);
        // Frontmatter keys must not leak into participants
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_case_insensitive_keywords() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "SequenceDiagram\n    Participant Alice\n    Loop every minute\n    Alice->>Bob: hi\n    End",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.participants()[0].id, "Alice");
        assert!(matches!(db.items()[0], SequenceItem::BlockStart { .. }));
        assert!(matches!(db.items().last().unwrap(), SequenceItem::BlockEnd));
    }

    #[test]
    fn test_entity_codes_decoded() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    A->>B: I #9829; you#59; truly",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.messages().next().unwrap().label, "I ♥ you; truly");
    }

    #[test]
    fn test_semicolon_statement_separator() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse("sequenceDiagram;Alice->>Bob: Hi;Bob-->>Alice: Yo", &mut db)
            .unwrap();

        assert_eq!(db.message_count(), 2);
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_graceful_ignore_links_and_acc() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\naccTitle: My title\naccDescr {\n  multi\n  line\n}\nlink Alice: Dashboard @ https://a.example/x\nlinks John: {\"Home\": \"https://j.example\"}\nproperties Alice: {\"class\":\"internal\"}\ndetails Alice: some text\nAlice->>John: Hello",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.message_count(), 1);
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_participant_type_config_stripped() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();

        parser
            .parse(
                "sequenceDiagram\n    participant Alice@{ \"type\": \"database\" }\n    participant API@{ \"type\": \"boundary\", \"alias\": \"Public API\" }\n    Alice->>API: q",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.participants()[0].id, "Alice");
        assert_eq!(db.participants()[0].label, "Alice");
        assert_eq!(db.participants()[1].id, "API");
        assert_eq!(db.participants()[1].label, "Public API");
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_wrap_prefix_stripped() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse("sequenceDiagram\n    A->>B:wrap:This is long", &mut db)
            .unwrap();
        assert_eq!(db.messages().next().unwrap().label, "This is long");
    }

    #[test]
    fn test_br_becomes_newline() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    A->>B: Hello,<br/>how are you?",
                &mut db,
            )
            .unwrap();
        assert_eq!(db.messages().next().unwrap().label, "Hello,\nhow are you?");
    }

    #[test]
    fn test_central_connection_degraded() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    Alice->>()John: Hello\n    John()->>Alice: back",
                &mut db,
            )
            .unwrap();
        let names: Vec<_> = db.participants().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(names, vec!["Alice", "John"]);
    }

    #[test]
    fn test_create_emits_item_and_participant() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    A->>B: hi\n    create participant C\n    A->>C: welcome\n    create actor D as Donald\n    C->>D: yo",
                &mut db,
            )
            .unwrap();
        assert_eq!(db.participant_count(), 4);
        let creates: Vec<_> = db
            .items()
            .iter()
            .filter_map(|i| match i {
                SequenceItem::Create(id) => Some(id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(creates, vec!["C", "D"]);
        assert_eq!(db.participants()[3].label, "Donald");
        assert_eq!(db.participants()[3].kind, ParticipantKind::Actor);
    }

    #[test]
    fn test_destroy_emits_item() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    A->>B: hi\n    destroy B\n    A-xB: bye",
                &mut db,
            )
            .unwrap();
        assert!(db
            .items()
            .iter()
            .any(|i| matches!(i, SequenceItem::Destroy(id) if id == "B")));
        // destroy must not add a new participant
        assert_eq!(db.participant_count(), 2);
    }

    #[test]
    fn test_named_entities_decoded() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    A->>B: x #lt; y #amp; y #gt; z #infin;",
                &mut db,
            )
            .unwrap();
        assert_eq!(db.messages().next().unwrap().label, "x < y & y > z ∞");
    }

    #[test]
    fn test_unknown_named_entity_verbatim() {
        assert_eq!(
            SequenceParser::decode_entities("keep #bogusname; intact"),
            "keep #bogusname; intact"
        );
    }

    #[test]
    fn test_multibyte_participants_no_panic() {
        // Regression: strip_keyword used byte-indexed split_at and panicked
        // on lines starting with multibyte characters (e.g. CJK ids).
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    participant 客户端\n    participant 服务器\n    客户端->>服务器: 请求数据",
                &mut db,
            )
            .unwrap();

        assert_eq!(db.participant_count(), 2);
        assert_eq!(db.message_count(), 1);
        let msg = db.messages().next().unwrap();
        assert_eq!(msg.from, "客户端");
        assert_eq!(msg.to, "服务器");
        assert_eq!(msg.label, "请求数据");
    }

    #[test]
    fn test_multibyte_statements_no_panic() {
        // Every statement form that goes through keyword stripping must
        // tolerate multibyte identifiers and labels.
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse(
                "sequenceDiagram\n    actor 用户\n    箱->>用户: ホ\n    Note over 用户: 注意\n    activate 用户\n    deactivate 用户\n    loop 每分钟\n    用户->>箱: 你好#59;世界\n    end",
                &mut db,
            )
            .unwrap();
        assert_eq!(db.participant_count(), 2);
        assert_eq!(db.message_count(), 2);
        let labels: Vec<_> = db.messages().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, vec!["ホ", "你好;世界"]);
    }

    #[test]
    fn test_arrow_inside_label_not_matched() {
        let parser = SequenceParser::new();
        let mut db = SequenceDatabase::new();
        parser
            .parse("sequenceDiagram\n    A-->B: go -> stop", &mut db)
            .unwrap();
        let msg = db.messages().next().unwrap();
        assert_eq!(msg.from, "A");
        assert_eq!(msg.to, "B");
        assert_eq!(msg.label, "go -> stop");
    }
}
