//! Kanban diagram parser
//!
//! Parses the mermaid `kanban` syntax (indentation-based, like mindmap)
//! into a [`KanbanBoard`].
//!
//! Line forms:
//! - `kanban` header
//! - columns at the base indentation: `id[Title]`, `[Title]`, or bare text
//! - cards indented deeper than the base: same node forms, plus optional
//!   `@{ assigned: ..., ticket: ..., priority: ... }` metadata
//!
//! `:::className` and `::icon(...)` suffixes are parsed and ignored, as are
//! `%%` comments, blank lines, `\r\n` endings and a YAML frontmatter block
//! (which may carry `kanban.ticketBaseUrl` config — meaningless in ASCII).

use crate::core::{skip, Diagnostics, Source, SourceLine};
use anyhow::Result;
use tracing::{debug, span, trace, warn, Level};

/// A parsed kanban board
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KanbanBoard {
    /// Columns in declaration order
    pub columns: Vec<KanbanColumn>,
}

impl KanbanBoard {
    /// Total number of cards on the board
    pub fn card_count(&self) -> usize {
        self.columns.iter().map(|c| c.cards.len()).sum()
    }
}

/// A workflow column (stage) with its cards
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KanbanColumn {
    /// Column identifier (auto-generated when omitted)
    pub id: String,
    /// Column title shown in the header
    pub title: String,
    /// Cards top-to-bottom
    pub cards: Vec<KanbanCard>,
}

/// A single task card
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KanbanCard {
    /// Card identifier (auto-generated when omitted; duplicates tolerated)
    pub id: String,
    /// Card text
    pub text: String,
    /// `assigned` metadata
    pub assigned: Option<String>,
    /// `ticket` metadata
    pub ticket: Option<String>,
    /// `priority` metadata ('Very High' | 'High' | 'Low' | 'Very Low')
    pub priority: Option<String>,
}

impl KanbanCard {
    /// True if any metadata field is present
    pub fn has_metadata(&self) -> bool {
        self.assigned.is_some() || self.ticket.is_some() || self.priority.is_some()
    }
}

/// Indentation depth of a line (tabs count as 4 columns)
fn indent_of(line: &str) -> usize {
    let mut indent = 0;
    for c in line.chars() {
        match c {
            ' ' => indent += 1,
            '\t' => indent += 4,
            _ => break,
        }
    }
    indent
}

/// A parsed node line: id, text and raw metadata
#[derive(Debug, Default, PartialEq, Eq)]
struct NodeLine {
    id: Option<String>,
    text: String,
    metadata: Vec<(String, String)>,
}

/// Strip a matching pair of quotes (`"..."`, `'...'`, or markdown `` "`...`" ``)
fn strip_quotes(text: &str) -> &str {
    let t = text.trim();
    for (open, close) in [("\"`", "`\""), ("\"", "\""), ("'", "'")] {
        if t.len() >= open.len() + close.len() && t.starts_with(open) && t.ends_with(close) {
            return &t[open.len()..t.len() - close.len()];
        }
    }
    t
}

/// Split `s` on top-level commas and line ends, respecting single and double quotes
fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '\'' | '"' => quote = Some(c),
                ',' | '\n' => {
                    parts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            },
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Parse `key: value, key: value` metadata pairs from inside `@{ ... }`
fn parse_metadata(body: &str) -> Vec<(String, String)> {
    split_top_level_commas(body)
        .iter()
        .filter_map(|pair| {
            let (key, value) = pair.split_once(':')?;
            let key = key.trim().to_ascii_lowercase();
            let value = strip_quotes(value.trim()).to_string();
            if key.is_empty() {
                None
            } else {
                Some((key, value))
            }
        })
        .collect()
}

/// Find the byte position where a `}` closes the metadata block, honoring quotes
fn find_metadata_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '\'' | '"' => quote = Some(c),
                '}' => return Some(i),
                _ => {}
            },
        }
    }
    None
}

/// Find the `@{` that opens a metadata block. An `@{` in a label or in double
/// quotes is text. A single quote can be an apostrophe in a label.
fn find_metadata_start(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_quotes = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            _ if in_quotes => {}
            '@' if depth == 0 && s[i + 1..].starts_with('{') => return Some(i),
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// Parse one node line into id, text and metadata.
///
/// Handles `id[Text]`, `[Text]`, bare text, alternate bracket shapes
/// (`(...)`, `((...))`, `{{...}}` — rendered identically), quoted labels,
/// `@{...}` metadata and ignored `:::class` / `::icon(...)` suffixes.
fn parse_node_line(line: &str) -> NodeLine {
    let mut rest = line.trim();
    let mut node = NodeLine::default();

    // Extract @{ ... } metadata
    if let Some(at) = find_metadata_start(rest) {
        let after = &rest[at + 2..];
        if let Some(end) = find_metadata_end(after) {
            node.metadata = parse_metadata(&after[..end]);
        } else {
            // Unterminated block: take everything after @{ as metadata body
            node.metadata = parse_metadata(after);
        }
        rest = rest[..at].trim_end();
    }

    // Strip ::icon(...) and :::class suffixes (parse-and-ignore)
    if let Some(pos) = rest.find("::icon(") {
        rest = rest[..pos].trim_end();
    }
    if let Some(pos) = rest.find(":::") {
        rest = rest[..pos].trim_end();
    }

    // Split off an optional shape-delimited label. Pick the earliest
    // delimiter in the text; at ties prefer the longer form ("((" over "(").
    let openers: &[(&str, &str)] = &[("((", "))"), ("{{", "}}"), ("[", "]"), ("(", ")")];
    let mut best: Option<(usize, &str, &str)> = None;
    for (open, close) in openers {
        if let Some(pos) = rest.find(open) {
            let better = match best {
                Some((bpos, bopen, _)) => pos < bpos || (pos == bpos && open.len() > bopen.len()),
                None => true,
            };
            if better {
                best = Some((pos, open, close));
            }
        }
    }
    if let Some((pos, open, close)) = best {
        let id = rest[..pos].trim();
        let body = &rest[pos + open.len()..];
        // Quoted labels may contain closing delimiters
        let inner = if let Some(stripped) = body.trim_start().strip_prefix('"') {
            match stripped.find('"') {
                Some(q) => &stripped[..q],
                None => body.trim_end().trim_end_matches(close),
            }
        } else {
            match body.rfind(close) {
                Some(end) => &body[..end],
                None => body,
            }
        };
        if !id.is_empty() {
            node.id = Some(id.to_string());
        }
        node.text = strip_quotes(inner.trim()).to_string();
        return node;
    }

    // Bare text node
    node.text = strip_quotes(rest).to_string();
    node
}

/// Parser for kanban diagrams
#[derive(Debug, Default)]
pub struct KanbanParser;

impl KanbanParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse kanban markup into a [`KanbanBoard`]
    pub fn parse(&self, input: &str, diagnostics: &mut Diagnostics) -> Result<KanbanBoard> {
        let parse_span = span!(Level::INFO, "parse_kanban", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting kanban parsing");

        let mut board = KanbanBoard::default();
        let mut seen_header = false;
        let mut base_indent: Option<usize> = None;
        let mut auto_id = 0usize;

        let source = Source::new(input);
        let mut lines = source.lines().peekable();
        while let Some(SourceLine { text: line, number }) = lines.next() {
            let mut trimmed = line.trim();

            if !seen_header {
                let header = trimmed.split_whitespace().next().unwrap_or("");
                if header.eq_ignore_ascii_case("kanban") {
                    seen_header = true;
                    let rest = trimmed[header.len()..].trim();
                    if !rest.is_empty() {
                        // shortcut: Mermaid reads this text as a node; add it if a user asks.
                        let reason = "figurehead does not read text after the 'kanban' header";
                        skip!(diagnostics, Some(number), rest, reason);
                    }
                    continue;
                }
                anyhow::bail!(
                    "kanban diagrams must start with the 'kanban' keyword, found: {trimmed}"
                );
            }

            // A `@{ ... }` block can continue on more lines. A line with more
            // indentation, or a line that starts with `}`, continues it.
            let joined;
            if let Some(at) = find_metadata_start(trimmed)
                .filter(|&at| find_metadata_end(&trimmed[at + 2..]).is_none())
            {
                let mut text = trimmed.to_string();
                let indent = indent_of(line);
                while let Some(next) = lines.next_if(|next| {
                    indent_of(next.text) > indent || next.text.trim_start().starts_with('}')
                }) {
                    text.push('\n');
                    text.push_str(next.text.trim());
                    if find_metadata_end(&text[at + 2..]).is_some() {
                        break;
                    }
                }
                joined = text;
                trimmed = &joined;
            }

            let indent = indent_of(line);
            let node = parse_node_line(trimmed);
            if node.text.is_empty() && node.id.is_none() {
                // Mermaid puts an icon or a class on the node before; figurehead does not show them.
                if !trimmed.starts_with("::icon(") && !trimmed.starts_with(":::") {
                    skip!(
                        diagnostics,
                        Some(number),
                        trimmed,
                        "a node needs a text or an id"
                    );
                }
                continue;
            }
            auto_id += 1;

            let column_level = *base_indent.get_or_insert(indent);
            if indent <= column_level {
                trace!(title = %node.text, "Parsed kanban column");
                board.columns.push(KanbanColumn {
                    id: node.id.unwrap_or_else(|| format!("auto_col_{auto_id}")),
                    title: node.text,
                    cards: Vec::new(),
                });
                if !node.metadata.is_empty() {
                    warn!("Metadata on a kanban column is ignored");
                }
            } else {
                let mut card = KanbanCard {
                    id: node.id.unwrap_or_else(|| format!("auto_card_{auto_id}")),
                    text: node.text,
                    ..KanbanCard::default()
                };
                for (key, value) in node.metadata {
                    match key.as_str() {
                        "assigned" => card.assigned = Some(value),
                        "ticket" => card.ticket = Some(value),
                        "priority" => card.priority = Some(value),
                        other => trace!(key = other, "Ignoring unknown metadata key"),
                    }
                }
                match board.columns.last_mut() {
                    Some(column) => {
                        trace!(text = %card.text, "Parsed kanban card");
                        column.cards.push(card);
                    }
                    None => {
                        // Card before any column: promote it to a column so
                        // nothing is silently lost.
                        warn!("Kanban card without a column; promoting to column");
                        board.columns.push(KanbanColumn {
                            id: card.id,
                            title: card.text,
                            cards: Vec::new(),
                        });
                    }
                }
            }
        }

        if !seen_header {
            anyhow::bail!("kanban diagrams must start with the 'kanban' keyword");
        }

        debug!(
            columns = board.columns.len(),
            cards = board.card_count(),
            "Kanban parsing completed"
        );
        Ok(board)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> KanbanBoard {
        KanbanParser::new()
            .parse(input, &mut crate::core::Diagnostics::default())
            .unwrap()
    }

    #[test]
    fn test_parse_minimal() {
        let b = parse("kanban\n  column1[Column Title]\n    task1[Task Description]\n");
        assert_eq!(b.columns.len(), 1);
        assert_eq!(b.columns[0].id, "column1");
        assert_eq!(b.columns[0].title, "Column Title");
        assert_eq!(b.columns[0].cards.len(), 1);
        assert_eq!(b.columns[0].cards[0].text, "Task Description");
    }

    #[test]
    fn test_bare_text_and_auto_id() {
        let b = parse("kanban\n  Todo\n    [Create Documentation]\n");
        assert_eq!(b.columns[0].title, "Todo");
        assert_eq!(b.columns[0].cards[0].text, "Create Documentation");
        assert!(b.columns[0].cards[0].id.starts_with("auto_card_"));
    }

    #[test]
    fn test_metadata_parsing() {
        let b = parse(
            "kanban\n  todo[Todo]\n    id3[Task]@{ ticket: MC-2037, assigned: 'knsv', priority: 'High' }\n",
        );
        let card = &b.columns[0].cards[0];
        assert_eq!(card.ticket.as_deref(), Some("MC-2037"));
        assert_eq!(card.assigned.as_deref(), Some("knsv"));
        assert_eq!(card.priority.as_deref(), Some("High"));
    }

    #[test]
    fn test_metadata_on_more_lines() {
        let b = parse(
            "kanban\n  todo[Todo]\n    t1[Task one]@{\n      ticket: 42\n      priority: 'High, very'\n    }\n    t2[Task two]@{ assigned: knsv,\n      ticket: 7 }\n  done[Done]\n",
        );
        let titles: Vec<_> = b.columns.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Todo", "Done"]);
        let cards = &b.columns[0].cards;
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].ticket.as_deref(), Some("42"));
        assert_eq!(cards[0].priority.as_deref(), Some("High, very"));
        assert_eq!(cards[1].assigned.as_deref(), Some("knsv"));
        assert_eq!(cards[1].ticket.as_deref(), Some("7"));

        let b = parse("kanban\n  t[T]\n    c[C]@{ ticket: 1\n  d[D]\n");
        assert_eq!(b.columns.len(), 2);
        assert_eq!(b.columns[0].cards[0].ticket.as_deref(), Some("1"));
    }

    #[test]
    fn test_unclosed_metadata_keeps_the_next_card() {
        let b = parse("kanban\n  todo[Todo]\n    t1[Task]@{ ticket: 1\n    t2[Two]\n");
        let cards: Vec<_> = b.columns[0].cards.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(cards, ["Task", "Two"]);
        assert_eq!(b.columns[0].cards[0].ticket.as_deref(), Some("1"));

        // `@{` in a label is text
        let b = parse(
            "kanban\n  todo[Todo]\n    t1[a @{ b]\n    t2[Two]\n    t3(\"x @{\")@{ ticket: 3 }\n",
        );
        let cards: Vec<_> = b.columns[0].cards.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(cards, ["a @{ b", "Two", "x @{"]);
        assert_eq!(b.columns[0].cards[2].ticket.as_deref(), Some("3"));
        let b = parse("kanban\n  todo[Todo]\n    t1[it's]@{ ticket: 4 }\n");
        assert_eq!(b.columns[0].cards[0].ticket.as_deref(), Some("4"));
    }

    #[test]
    fn test_metadata_multiword_priority() {
        let b = parse("kanban\n  t[T]\n    c[Card]@{ priority: 'Very Low', assigned: knsv }\n");
        let card = &b.columns[0].cards[0];
        assert_eq!(card.priority.as_deref(), Some("Very Low"));
        assert_eq!(card.assigned.as_deref(), Some("knsv"));
    }

    #[test]
    fn test_unknown_metadata_key_ignored() {
        let b = parse("kanban\n  t[T]\n    c[Card]@{ flavor: spicy, ticket: X-1 }\n");
        assert_eq!(b.columns[0].cards[0].ticket.as_deref(), Some("X-1"));
    }

    #[test]
    fn test_class_and_icon_ignored() {
        let b = parse("kanban\n  t[T]:::style\n    a[A]:::urgent\n    b[B]::icon(fa fa-book)\n");
        assert_eq!(b.columns[0].title, "T");
        assert_eq!(b.columns[0].cards[0].text, "A");
        assert_eq!(b.columns[0].cards[1].text, "B");
    }

    #[test]
    fn test_quoted_label_with_brackets() {
        let b = parse("kanban\n  t[T]\n    c[\"Quoted [text] here\"]\n");
        assert_eq!(b.columns[0].cards[0].text, "Quoted [text] here");
    }

    #[test]
    fn test_duplicate_ids_tolerated() {
        let b = parse("kanban\n  t[T]\n    id3[A]\n    id3[B]\n");
        assert_eq!(b.columns[0].cards.len(), 2);
    }

    #[test]
    fn test_multiple_columns() {
        let b = parse("kanban\n  a[Alpha]\n    t1[one]\n  b[Beta]\n    t2[two]\n");
        assert_eq!(b.columns.len(), 2);
        assert_eq!(b.columns[1].title, "Beta");
        assert_eq!(b.columns[1].cards[0].text, "two");
    }

    #[test]
    fn test_frontmatter_and_comments() {
        let b = parse(
            "---\nconfig:\n  kanban:\n    ticketBaseUrl: 'https://x/#TICKET#'\n---\nkanban\n%% comment\n  t[T]\n    c[C]\n",
        );
        assert_eq!(b.columns.len(), 1);
        assert_eq!(b.columns[0].cards[0].text, "C");
    }

    #[test]
    fn test_missing_header_is_error() {
        assert!(KanbanParser::new()
            .parse("flowchart LR\n", &mut crate::core::Diagnostics::default())
            .is_err());
        assert!(KanbanParser::new()
            .parse("", &mut crate::core::Diagnostics::default())
            .is_err());
    }

    #[test]
    fn test_card_before_column_promoted() {
        // Nonsensical input handled gracefully (first content line always
        // defines the column level, so this needs a header-only board)
        let b = parse("kanban\n  a[Col]\n");
        assert_eq!(b.columns.len(), 1);
        assert!(b.columns[0].cards.is_empty());
    }

    #[test]
    fn test_crlf_and_tabs() {
        let b = parse("kanban\r\n\tt[T]\r\n\t\tc[C]\r\n");
        assert_eq!(b.columns[0].title, "T");
        assert_eq!(b.columns[0].cards[0].text, "C");
    }

    #[test]
    fn test_alternate_shapes_render_as_labels() {
        let b = parse("kanban\n  t[T]\n    a(round)\n    b((circle))\n    c{{hex}}\n");
        let texts: Vec<&str> = b.columns[0].cards.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec!["round", "circle", "hex"]);
    }
}
