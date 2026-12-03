//! State diagram parser using chumsky
//!
//! Parses state diagram syntax into the database, including composite
//! (nested) states, pseudo-states (choice/fork/join), notes, class/style
//! statements, and description statements.

use super::database::{NotePosition, StateDatabase, StateKind, StateNote, StateScopeMut};
use crate::core::{
    invalid_statement, preprocess, skip, Diagnostics, EdgeData, EdgeType, NodeData, NodeShape,
    Parser as CoreParser, StyleDefinition,
};
use anyhow::Result;
use chumsky::prelude::*;
use tracing::{debug, info, span, trace, warn, Level};

/// Parsed state diagram statement
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// State declaration: `state "description" as id`, `state id <<kind>>`,
    /// or bare `state id`
    StateDecl {
        id: String,
        label: Option<String>,
        kind: StateKind,
    },
    /// Description statement: `s1 : description text`
    Description { id: String, label: String },
    /// Bare identifier on its own line: `stateId`
    Bare(String),
    /// Transition: `from --> to` or `from --> to : label`, with optional
    /// `:::class` suffixes on either endpoint
    Transition {
        from: String,
        to: String,
        label: Option<String>,
        from_class: Option<String>,
        to_class: Option<String>,
    },
    /// `direction TB|TD|BT|LR|RL`
    Direction(String),
    /// `classDef name prop:val,prop:val`
    ClassDef { name: String, style: String },
    /// `class s1, s2 className`
    ApplyClass {
        states: Vec<String>,
        class_name: String,
    },
    /// `style s1,s2 prop:val,...`
    Style { states: Vec<String>, style: String },
    /// Inline note: `note right of X : text`
    NoteInline {
        position: NotePosition,
        target: String,
        text: String,
    },
    /// Floating note: `note "text" as id`
    NoteFloating { text: String },
    /// Statement recognized but intentionally ignored (click, scale, ...)
    Ignored,
}

/// State diagram parser
pub struct StateParser;

/// Characters allowed in a state identifier.
///
/// Mermaid's lexer is roughly `[^:\n\s\-\{]+`; we exclude a few more
/// characters that carry structural meaning in figurehead's statement
/// grammar (brackets, quotes, angle brackets, percent).
fn is_ident_char(c: char) -> bool {
    !c.is_whitespace()
        && !matches!(
            c,
            ':' | '-' | '{' | '}' | '"' | '[' | ']' | '<' | '>' | '%' | ';' | ','
        )
}

/// True if every char of `s` is a valid identifier char and `s` is non-empty
fn is_valid_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident_char)
}

/// Strip a trailing `%% comment` from a statement line, respecting quotes.
fn strip_trailing_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quote = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_quote = !in_quote,
            b'%' if !in_quote && i + 1 < bytes.len() && bytes[i + 1] == b'%' => {
                return line[..i].trim_end();
            }
            _ => {}
        }
        i += 1;
    }
    line
}

/// Parse `<<choice>>`/`<<fork>>/<<join>>` (and the undocumented
/// `[[choice]]`/`[[fork]]`/`[[join]]` variants) into a StateKind
fn parse_modifier(token: &str) -> Option<StateKind> {
    match token.to_ascii_lowercase().as_str() {
        "<<choice>>" | "[[choice]]" => Some(StateKind::Choice),
        "<<fork>>" | "[[fork]]" => Some(StateKind::Fork),
        "<<join>>" | "[[join]]" => Some(StateKind::Join),
        _ => None,
    }
}

impl StateParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a terminal state [*]
    fn terminal_parser<'src>(
    ) -> impl chumsky::Parser<'src, &'src str, String, extra::Err<Rich<'src, char>>> + Clone {
        just("[*]").to("[*]".to_string())
    }

    /// Parse an identifier (state name)
    fn identifier<'src>(
    ) -> impl chumsky::Parser<'src, &'src str, String, extra::Err<Rich<'src, char>>> + Clone {
        any()
            .filter(|c: &char| is_ident_char(*c))
            .repeated()
            .at_least(1)
            .collect::<String>()
    }

    /// Parse a state reference (either [*] or identifier)
    fn state_ref<'src>(
    ) -> impl chumsky::Parser<'src, &'src str, String, extra::Err<Rich<'src, char>>> + Clone {
        Self::terminal_parser().or(Self::identifier())
    }

    /// Parse a state reference with an optional `:::className` suffix
    fn state_ref_with_class<'src>(
    ) -> impl chumsky::Parser<'src, &'src str, (String, Option<String>), extra::Err<Rich<'src, char>>>
           + Clone {
        Self::state_ref().then(just(":::").ignore_then(Self::identifier()).or_not())
    }

    /// Parse a transition: `from --> to` with optional `: label` and
    /// optional `:::class` on the endpoints
    fn transition_parser<'src>(
    ) -> impl chumsky::Parser<'src, &'src str, Statement, extra::Err<Rich<'src, char>>> + Clone
    {
        let ws = any()
            .filter(|c: &char| c.is_whitespace())
            .repeated()
            .collect::<String>();

        let label = just(':')
            .padded_by(ws)
            .ignore_then(any().filter(|c| *c != '\n').repeated().collect::<String>())
            .map(|s| s.trim().to_string())
            .or_not();

        Self::state_ref_with_class()
            .padded_by(ws)
            .then_ignore(just("-->"))
            .padded_by(ws)
            .then(Self::state_ref_with_class())
            .padded_by(ws)
            .then(label)
            .map(
                |(((from, from_class), (to, to_class)), label)| Statement::Transition {
                    from,
                    to,
                    label: label.filter(|s| !s.is_empty()),
                    from_class,
                    to_class,
                },
            )
    }

    /// Parse a transition statement from a single line
    fn parse_transition(&self, input: &str) -> Result<Statement> {
        let parser = Self::transition_parser().then_ignore(end());
        parser
            .parse(input.trim())
            .into_result()
            .map_err(|errors| anyhow::anyhow!("Parse error: {:?}", errors))
    }

    /// Parse the tail of a `state` keyword statement (keyword removed).
    ///
    /// Handles:
    /// - `"description" as id` (with optional trailing modifier)
    /// - `id <<choice|fork|join>>`
    /// - `id` (standalone declaration)
    fn parse_state_decl_tail(&self, tail: &str) -> Result<Statement> {
        let tail = tail.trim();
        if let Some(rest) = tail.strip_prefix('"') {
            // state "description" as id
            let close = rest
                .find('"')
                .ok_or_else(|| anyhow::anyhow!("Unterminated quoted description"))?;
            let label = rest[..close].to_string();
            let after = rest[close + 1..].trim();
            let mut parts = after.split_whitespace();
            let as_kw = parts.next().unwrap_or("");
            if !as_kw.eq_ignore_ascii_case("as") {
                anyhow::bail!("Expected 'as' after quoted description, got '{}'", as_kw);
            }
            let id = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("Expected identifier after 'as'"))?;
            if !is_valid_ident(id) {
                anyhow::bail!("Invalid state identifier '{}'", id);
            }
            let kind = parts
                .next()
                .and_then(parse_modifier)
                .unwrap_or(StateKind::Normal);
            return Ok(Statement::StateDecl {
                id: id.to_string(),
                label: Some(label),
                kind,
            });
        }

        let mut parts = tail.split_whitespace();
        let id = parts
            .next()
            .ok_or_else(|| anyhow::anyhow!("Expected identifier after 'state'"))?;
        if !is_valid_ident(id) {
            anyhow::bail!("Invalid state identifier '{}'", id);
        }
        let rest: Vec<&str> = parts.collect();
        match rest.as_slice() {
            [] => Ok(Statement::StateDecl {
                id: id.to_string(),
                label: None,
                kind: StateKind::Normal,
            }),
            [modifier] if parse_modifier(modifier).is_some() => Ok(Statement::StateDecl {
                id: id.to_string(),
                label: None,
                kind: parse_modifier(modifier).unwrap(),
            }),
            _ => anyhow::bail!("Unrecognized state declaration tail: '{}'", tail),
        }
    }

    /// Parse a `note` statement line (keyword included). Returns None when
    /// the line opens a multi-line note block instead.
    fn parse_note_line(&self, line: &str) -> Result<Option<Statement>> {
        let tail = line[4..].trim(); // strip "note"
        if let Some(rest) = tail.strip_prefix('"') {
            // Floating note: note "text" as id
            let close = rest
                .find('"')
                .ok_or_else(|| anyhow::anyhow!("Unterminated floating note text"))?;
            let text = rest[..close].to_string();
            return Ok(Some(Statement::NoteFloating { text }));
        }

        let lower = tail.to_ascii_lowercase();
        let position = if lower.starts_with("right of") {
            NotePosition::RightOf
        } else if lower.starts_with("left of") {
            NotePosition::LeftOf
        } else {
            anyhow::bail!("Unrecognized note position in '{}'", line);
        };
        let after = tail[if position == NotePosition::RightOf {
            8
        } else {
            7
        }..]
            .trim();

        // Inline form: `note right of X : text`
        if let Some((target, text)) = after.split_once(':') {
            let target = target.trim();
            if !is_valid_ident(target) {
                anyhow::bail!("Invalid note target '{}'", target);
            }
            return Ok(Some(Statement::NoteInline {
                position,
                target: target.to_string(),
                text: text.trim().to_string(),
            }));
        }

        // Block form: `note right of X` ... `end note` — handled by caller
        if is_valid_ident(after) {
            Ok(None)
        } else {
            anyhow::bail!("Invalid note target '{}'", after)
        }
    }

    /// Parse a description statement: `id : text`
    fn parse_description(&self, line: &str) -> Result<Statement> {
        let (id, label) = line
            .split_once(':')
            .ok_or_else(|| anyhow::anyhow!("Not a description statement"))?;
        let id = id.trim();
        if !is_valid_ident(id) {
            anyhow::bail!("Invalid state identifier '{}'", id);
        }
        Ok(Statement::Description {
            id: id.to_string(),
            label: label.trim().to_string(),
        })
    }

    /// Parse a single statement line (no block structure)
    pub fn parse_statement(&self, input: &str) -> Result<Statement> {
        let line = strip_trailing_comment(input.trim());
        if line.is_empty() {
            return Ok(Statement::Ignored);
        }

        let lower = line.to_ascii_lowercase();
        let first_word = lower.split_whitespace().next().unwrap_or("");

        match first_word {
            "direction" => {
                let dir = line.split_whitespace().nth(1).unwrap_or("").to_uppercase();
                match dir.as_str() {
                    "TB" | "TD" | "BT" | "LR" | "RL" => Ok(Statement::Direction(dir)),
                    other => anyhow::bail!("Invalid direction '{}'", other),
                }
            }
            "state" => self.parse_state_decl_tail(&line[5..]),
            "note" => self
                .parse_note_line(line)?
                .ok_or_else(|| anyhow::anyhow!("note block start is not a single statement")),
            "classdef" => {
                let mut parts = line.splitn(3, char::is_whitespace);
                parts.next(); // keyword
                let name = parts
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("classDef requires a name"))?;
                let style = parts.next().unwrap_or("").trim().to_string();
                Ok(Statement::ClassDef {
                    name: name.to_string(),
                    style,
                })
            }
            "class" => {
                // class s1, s2 className  (last token is the class name)
                let tail = line[5..].trim();
                let mut tokens: Vec<String> = tail
                    .split([',', ' ', '\t'])
                    .filter(|t| !t.is_empty())
                    .map(|t| t.to_string())
                    .collect();
                if tokens.len() < 2 {
                    anyhow::bail!("class statement requires states and a class name");
                }
                let class_name = tokens.pop().unwrap();
                Ok(Statement::ApplyClass {
                    states: tokens,
                    class_name,
                })
            }
            "style" => {
                let mut parts = line.splitn(3, char::is_whitespace);
                parts.next(); // keyword
                let ids = parts
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("style statement requires state ids"))?;
                let style = parts.next().unwrap_or("").trim().to_string();
                let states = ids
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                Ok(Statement::Style { states, style })
            }
            // Graceful-ignore statements: interactivity/scaling/accessibility
            // have no meaning in terminal output
            "click" | "scale" => Ok(Statement::Ignored),
            "hide" => Ok(Statement::Ignored),
            _ if lower.starts_with("acctitle") || lower.starts_with("accdescr") => {
                Ok(Statement::Ignored)
            }
            _ if line.contains("-->") => self.parse_transition(line),
            _ if line.contains(':') => self.parse_description(line),
            _ if is_valid_ident(line) => Ok(Statement::Bare(line.to_string())),
            _ => anyhow::bail!("Unrecognized statement: '{}'", line),
        }
    }

    /// Apply a parsed statement to the database
    fn apply_statement(&self, stmt: Statement, database: &mut StateScopeMut) -> Result<()> {
        match stmt {
            Statement::StateDecl { id, label, kind } => {
                match kind {
                    StateKind::Normal => {
                        if let Some(label) = label {
                            database.add_state(NodeData::with_shape(
                                &id,
                                &label,
                                NodeShape::Rectangle,
                            ))?;
                            // If the state already existed, update its label
                            database.set_state_label(&id, &label)?;
                        } else {
                            database.ensure_state(&id)?;
                        }
                    }
                    other => {
                        database.set_kind(&id, other)?;
                    }
                }
                Ok(())
            }
            Statement::Description { id, label } => database.set_state_label(&id, &label),
            Statement::Bare(id) => database.ensure_state(&id),
            Statement::Transition {
                from,
                to,
                label,
                from_class,
                to_class,
            } => {
                let edge = match label {
                    Some(lbl) => {
                        EdgeData::with_label(&from, &to, EdgeType::Arrow, label_lines(&lbl))
                    }
                    None => EdgeData::new(&from, &to),
                };
                database.add_transition(edge)?;
                if let Some(class) = from_class {
                    if from != "[*]" {
                        database.apply_class(&from, &class)?;
                    }
                }
                if let Some(class) = to_class {
                    if to != "[*]" {
                        database.apply_class(&to, &class)?;
                    }
                }
                Ok(())
            }
            Statement::Direction(dir) => {
                database.set_direction(&dir);
                Ok(())
            }
            Statement::ClassDef { name, style } => {
                database.add_class_def(&name, StyleDefinition::parse(&style));
                Ok(())
            }
            Statement::ApplyClass { states, class_name } => {
                for state in states {
                    database.apply_class(&state, &class_name)?;
                }
                Ok(())
            }
            Statement::Style { states, style } => {
                let parsed = StyleDefinition::parse(&style);
                for state in states {
                    database.apply_inline_style(&state, parsed.clone())?;
                }
                Ok(())
            }
            Statement::NoteInline {
                position,
                target,
                text,
            } => {
                database.ensure_state(&target)?;
                database.add_note(StateNote {
                    target: Some(target),
                    position,
                    text,
                });
                Ok(())
            }
            Statement::NoteFloating { text } => {
                database.add_note(StateNote {
                    target: None,
                    position: NotePosition::Floating,
                    text,
                });
                Ok(())
            }
            Statement::Ignored => Ok(()),
        }
    }

    /// Check whether a (comment-stripped) line opens a composite state block:
    /// `state Foo {` or `state "desc" as Foo {`
    fn composite_open(&self, line: &str) -> Option<(String, Option<String>)> {
        let lower = line.to_ascii_lowercase();
        if !lower.starts_with("state") || !line.ends_with('{') {
            return None;
        }
        // Require the keyword to be followed by whitespace
        let tail = line[5..].strip_suffix('{')?.trim();
        if !line[5..].starts_with(|c: char| c.is_whitespace()) {
            return None;
        }
        match self.parse_state_decl_tail(tail) {
            Ok(Statement::StateDecl { id, label, .. }) => Some((id, label)),
            _ => None,
        }
    }

    /// Parse the lines into the database. A composite state body is a new
    /// frame on a stack (with the path to its nested database), not a
    /// recursion, so a deep nest needs no deep stack. The frames run in the
    /// order of the text: a body before the lines after it.
    fn parse_lines(
        &self,
        lines: &[&str],
        database: &mut StateDatabase,
        diagnostics: &mut Diagnostics,
    ) -> Result<usize> {
        // A frame: its lines, the line number of the first one, the next
        // line, and its scope in the database
        struct Frame<'a> {
            lines: &'a [&'a str],
            first: usize,
            next: usize,
            scope: usize,
        }
        let mut applied = 0usize;
        let mut frames = vec![Frame {
            lines,
            first: 1,
            next: 0,
            scope: 0,
        }];
        'frames: while let Some(frame) = frames.last_mut() {
            let (lines, first, scope) = (frame.lines, frame.first, frame.scope);
            let mut i = frame.next;
            let database = &mut database.scope_mut(scope);
            while i < lines.len() {
                let raw = lines[i];
                let number = Some(first + i);
                let trimmed = raw.trim();
                i += 1;
                // Blank lines, header lines, `#` comments
                if trimmed.is_empty() || self.is_header_line(trimmed) || trimmed.starts_with('#') {
                    continue;
                }

                let line = strip_trailing_comment(trimmed);
                if line.is_empty() {
                    continue;
                }
                let lower = line.to_ascii_lowercase();

                // Concurrency divider outside a composite state has no meaning;
                // consume without corrupting surrounding statements
                if line == "--" {
                    skip!(
                        diagnostics,
                        number,
                        line,
                        "Concurrency divider '--' outside a composite state; ignored"
                    );
                    continue;
                }

                // Multiline accessibility block: accDescr { ... }
                if lower.starts_with("accdescr") && line.contains('{') && !line.contains('}') {
                    while i < lines.len() && !lines[i].contains('}') {
                        i += 1;
                    }
                    i += 1; // consume closing brace line
                    continue;
                }

                // Composite state block: state Foo { ... }
                if let Some((id, label)) = self.composite_open(line) {
                    let mut depth = 1usize;
                    let start = i;
                    while i < lines.len() && depth > 0 {
                        let inner = strip_trailing_comment(lines[i].trim());
                        if self.composite_open(inner).is_some() || inner.ends_with('{') {
                            depth += 1;
                        } else if inner == "}" {
                            depth -= 1;
                        }
                        i += 1;
                    }
                    let end = if depth == 0 { i - 1 } else { i };
                    if depth > 0 {
                        warn!(state_id = %id, "Unclosed composite state block");
                    }
                    if let Some(label) = label {
                        database.set_state_label(&id, &label)?;
                    }
                    let child = database.composite_mut(&id)?.scope();
                    let body = &lines[start..end];
                    trace!(state_id = %id, body_lines = body.len(), "Parsing composite state body");
                    applied += 1;
                    // This frame goes on after the body.
                    if let Some(frame) = frames.last_mut() {
                        frame.next = i;
                    }
                    // Split the body into concurrent regions at top-level `--`
                    // dividers; the first region runs first.
                    let segments = Self::split_concurrent_regions(body);
                    let mut children = Vec::new();
                    if segments.len() > 1 {
                        debug!(state_id = %id, regions = segments.len(), "Concurrent regions");
                        for (offset, segment) in segments {
                            let region = database.scope_in(child).add_region().scope();
                            children.push(Frame {
                                lines: segment,
                                first: first + start + offset,
                                next: 0,
                                scope: region,
                            });
                        }
                    } else {
                        children.push(Frame {
                            lines: body,
                            first: first + start,
                            next: 0,
                            scope: child,
                        });
                    }
                    frames.extend(children.into_iter().rev());
                    continue 'frames;
                }

                // Multi-line note block: `note right of X` ... `end note`
                if lower.starts_with("note ") {
                    match self.parse_note_line(line) {
                        Ok(Some(stmt)) => {
                            self.apply_statement(stmt, database)?;
                            applied += 1;
                            continue;
                        }
                        Ok(None) => {
                            // Block note: collect body until `end note`
                            let tail = line[4..].trim();
                            let lower_tail = tail.to_ascii_lowercase();
                            let target = if let Some(t) = lower_tail.strip_prefix("right of") {
                                tail[tail.len() - t.len()..].trim().to_string()
                            } else {
                                let t = lower_tail.strip_prefix("left of").unwrap_or("");
                                tail[tail.len() - t.len()..].trim().to_string()
                            };
                            let position = if lower_tail.starts_with("right of") {
                                NotePosition::RightOf
                            } else {
                                NotePosition::LeftOf
                            };
                            let mut body: Vec<String> = Vec::new();
                            while i < lines.len()
                                && !lines[i].trim().to_ascii_lowercase().starts_with("end note")
                            {
                                body.push(lines[i].trim().to_string());
                                i += 1;
                            }
                            i += 1; // consume `end note`
                            let stmt = Statement::NoteInline {
                                position,
                                target,
                                text: body.join(" "),
                            };
                            self.apply_statement(stmt, database)?;
                            applied += 1;
                            continue;
                        }
                        Err(_) => {
                            skip!(diagnostics, number, line, invalid_statement("state note"));
                            continue;
                        }
                    }
                }

                // Stray closing brace (unbalanced input): skip gracefully
                if line == "}" {
                    skip!(
                        diagnostics,
                        number,
                        line,
                        "Stray '}' outside composite state block; skipping"
                    );
                    continue;
                }

                match self.parse_statement(line) {
                    Ok(Statement::Ignored) => {
                        trace!(line = %line, "Ignored statement");
                    }
                    Ok(stmt) => {
                        self.apply_statement(stmt, database)?;
                        applied += 1;
                    }
                    Err(_) => {
                        skip!(diagnostics, number, line, invalid_statement("state"));
                        continue;
                    }
                }
            }
            frames.pop();
        }
        Ok(applied)
    }

    /// Split a composite state body into concurrent regions at top-level
    /// `--` divider lines (dividers nested inside inner composites belong to
    /// those composites)
    /// Each region has its index in `body`.
    fn split_concurrent_regions<'a>(body: &'a [&'a str]) -> Vec<(usize, &'a [&'a str])> {
        let mut segments: Vec<(usize, &[&str])> = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        for (i, raw) in body.iter().enumerate() {
            let line = strip_trailing_comment(raw.trim());
            if line.ends_with('{') {
                depth += 1;
            } else if line == "}" {
                depth = depth.saturating_sub(1);
            } else if line == "--" && depth == 0 {
                segments.push((start, &body[start..i]));
                start = i + 1;
            }
        }
        segments.push((start, &body[start..]));
        segments
    }

    /// Check if a line is a header line
    fn is_header_line(&self, line: &str) -> bool {
        let trimmed = line.trim().to_lowercase();
        trimmed.starts_with("statediagram")
    }
}

impl Default for StateParser {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreParser<StateDatabase> for StateParser {
    fn parse_with(
        &self,
        input: &str,
        database: &mut StateDatabase,
        diagnostics: &mut Diagnostics,
    ) -> Result<()> {
        let parse_span = span!(Level::INFO, "parse_state_diagram", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting state diagram parsing");

        let preprocessed = preprocess(input);
        if let Some(title) = &preprocessed.title {
            database.set_title(title);
        }
        let lines: Vec<&str> = preprocessed.text.lines().collect();

        self.parse_lines(&lines, database, diagnostics)?;

        info!(
            state_count = database.state_count(),
            transition_count = database.transition_count(),
            "State diagram parsing completed"
        );
        Ok(())
    }

    fn name(&self) -> &'static str {
        "state"
    }
}

/// The lines of a transition label: a `<br>` breaks a line, as in a
/// flowchart label, and so does the text `\n`, as in Mermaid
fn label_lines(label: &str) -> String {
    crate::core::split_breaks(label)
        .flat_map(|part| part.split("\\n"))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_statement_error_names_the_statement() {
        let error = StateParser::new().parse_statement("@@@ x").unwrap_err();
        assert!(error.to_string().contains("@@@ x"), "{error}");
    }

    #[test]
    fn test_parse_simple_transition() {
        let parser = StateParser::new();
        let result = parser.parse_statement("Idle --> Running").unwrap();
        assert_eq!(
            result,
            Statement::Transition {
                from: "Idle".to_string(),
                to: "Running".to_string(),
                label: None,
                from_class: None,
                to_class: None,
            }
        );
    }

    #[test]
    fn test_parse_transition_with_label() {
        let parser = StateParser::new();
        let result = parser.parse_statement("Idle --> Running : start").unwrap();
        assert_eq!(
            result,
            Statement::Transition {
                from: "Idle".to_string(),
                to: "Running".to_string(),
                label: Some("start".to_string()),
                from_class: None,
                to_class: None,
            }
        );
    }

    #[test]
    fn test_parse_terminal_transition() {
        let parser = StateParser::new();
        let result = parser.parse_statement("[*] --> Idle").unwrap();
        assert_eq!(
            result,
            Statement::Transition {
                from: "[*]".to_string(),
                to: "Idle".to_string(),
                label: None,
                from_class: None,
                to_class: None,
            }
        );
    }

    #[test]
    fn test_parse_state_declaration() {
        let parser = StateParser::new();
        let result = parser
            .parse_statement("state \"Processing data\" as s1")
            .unwrap();
        assert_eq!(
            result,
            Statement::StateDecl {
                id: "s1".to_string(),
                label: Some("Processing data".to_string()),
                kind: StateKind::Normal,
            }
        );
    }

    #[test]
    fn test_parse_description_statement() {
        let parser = StateParser::new();
        let result = parser
            .parse_statement("s2 : This is a state description")
            .unwrap();
        assert_eq!(
            result,
            Statement::Description {
                id: "s2".to_string(),
                label: "This is a state description".to_string(),
            }
        );
    }

    #[test]
    fn test_parse_bare_state() {
        let parser = StateParser::new();
        assert_eq!(
            parser.parse_statement("stateId").unwrap(),
            Statement::Bare("stateId".to_string())
        );
    }

    #[test]
    fn test_parse_standalone_state_keyword() {
        let parser = StateParser::new();
        assert_eq!(
            parser.parse_statement("state Configuring").unwrap(),
            Statement::StateDecl {
                id: "Configuring".to_string(),
                label: None,
                kind: StateKind::Normal,
            }
        );
    }

    #[test]
    fn test_parse_choice_modifier() {
        let parser = StateParser::new();
        assert_eq!(
            parser.parse_statement("state if_state <<choice>>").unwrap(),
            Statement::StateDecl {
                id: "if_state".to_string(),
                label: None,
                kind: StateKind::Choice,
            }
        );
        assert_eq!(
            parser.parse_statement("state f [[fork]]").unwrap(),
            Statement::StateDecl {
                id: "f".to_string(),
                label: None,
                kind: StateKind::Fork,
            }
        );
    }

    #[test]
    fn test_parse_transition_with_class_suffix() {
        let parser = StateParser::new();
        let result = parser
            .parse_statement("Crash:::badBadEvent --> [*]")
            .unwrap();
        assert_eq!(
            result,
            Statement::Transition {
                from: "Crash".to_string(),
                to: "[*]".to_string(),
                label: None,
                from_class: Some("badBadEvent".to_string()),
                to_class: None,
            }
        );
    }

    #[test]
    fn test_trailing_comment_stripped() {
        let parser = StateParser::new();
        let result = parser
            .parse_statement("Moving --> Still %% another comment")
            .unwrap();
        assert_eq!(
            result,
            Statement::Transition {
                from: "Moving".to_string(),
                to: "Still".to_string(),
                label: None,
                from_class: None,
                to_class: None,
            }
        );
    }

    #[test]
    fn test_parse_direction() {
        let parser = StateParser::new();
        assert_eq!(
            parser.parse_statement("direction LR").unwrap(),
            Statement::Direction("LR".to_string())
        );
    }

    #[test]
    fn test_parse_classdef_and_class() {
        let parser = StateParser::new();
        assert_eq!(
            parser
                .parse_statement("classDef badBadEvent fill:#f00,color:white")
                .unwrap(),
            Statement::ClassDef {
                name: "badBadEvent".to_string(),
                style: "fill:#f00,color:white".to_string(),
            }
        );
        assert_eq!(
            parser
                .parse_statement("class Moving, Crash movement")
                .unwrap(),
            Statement::ApplyClass {
                states: vec!["Moving".to_string(), "Crash".to_string()],
                class_name: "movement".to_string(),
            }
        );
    }

    #[test]
    fn test_parse_inline_note() {
        let parser = StateParser::new();
        assert_eq!(
            parser
                .parse_statement("note left of State2 : This is the note to the left.")
                .unwrap(),
            Statement::NoteInline {
                position: NotePosition::LeftOf,
                target: "State2".to_string(),
                text: "This is the note to the left.".to_string(),
            }
        );
    }

    #[test]
    fn test_parse_full_diagram() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"
stateDiagram-v2
    [*] --> Idle
    Idle --> Processing : start
    Processing --> Done : complete
    Done --> [*]
"#;

        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.state_count(), 5); // [*]_start, Idle, Processing, Done, [*]_end
        assert_eq!(db.transition_count(), 4);
    }

    #[test]
    fn test_skips_comments() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"
stateDiagram-v2
    %% This is a comment
    [*] --> Idle
"#;

        parser.parse(input, &mut db).unwrap();
        assert_eq!(db.transition_count(), 1);
    }

    #[test]
    fn test_composite_state_parsed_into_nested_db() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"stateDiagram-v2
    [*] --> First
    state First {
        [*] --> second
        second --> [*]
    }
"#;
        parser.parse(input, &mut db).unwrap();

        assert_eq!(db.kind_of("First"), StateKind::Composite);
        let child = db.composite("First").unwrap();
        assert_eq!(child.transition_count(), 2);
        // Nested terminals are scoped to the composite
        assert!(child.has_start_terminal());
        assert!(child.has_end_terminal());
        assert!(!db.has_end_terminal());
        // Inner states must NOT leak to the top level
        assert!(db.get_node("second").is_none());
    }

    #[test]
    fn test_nested_composites() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"stateDiagram-v2
    [*] --> First
    state First {
        [*] --> Second
        state Second {
            [*] --> second
            second --> [*]
        }
    }
"#;
        parser.parse(input, &mut db).unwrap();
        let first = db.composite("First").unwrap();
        let second = first.composite("Second").unwrap();
        assert_eq!(second.transition_count(), 2);
    }

    #[test]
    fn test_concurrency_divider_creates_regions() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"stateDiagram-v2
    [*] --> Active
    state Active {
        [*] --> NumLockOff
        NumLockOff --> NumLockOn
        --
        [*] --> CapsLockOff
        --
        [*] --> ScrollLockOff
    }
"#;
        parser.parse(input, &mut db).unwrap();
        let child = db.composite("Active").unwrap();
        assert!(child.has_regions());
        assert_eq!(child.regions().len(), 3);
        assert_eq!(child.regions()[0].transition_count(), 2);
        assert_eq!(child.regions()[1].transition_count(), 1);
        // Each region gets its own scoped start terminal
        assert!(child.regions().iter().all(|r| r.has_start_terminal()));
        // Aggregated lookup still finds states inside regions
        assert!(child.get_node("NumLockOn").is_some());
        assert!(child.get_node("CapsLockOff").is_some());
        assert!(child.get_node("ScrollLockOff").is_some());
    }

    #[test]
    fn test_divider_inside_nested_composite_stays_nested() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"stateDiagram-v2
    state Outer {
        a --> b
        state Inner {
            c --> d
            --
            e --> f
        }
    }
"#;
        parser.parse(input, &mut db).unwrap();
        let outer = db.composite("Outer").unwrap();
        // The divider belongs to Inner, not Outer
        assert!(!outer.has_regions());
        let inner = outer.composite("Inner").unwrap();
        assert_eq!(inner.regions().len(), 2);
    }

    #[test]
    fn test_note_block_does_not_create_phantom_states() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = r#"stateDiagram-v2
    State1: The state with a note
    note right of State1
        Important information! You can write
        watch --> out
    end note
    State1 --> State2
"#;
        parser.parse(input, &mut db).unwrap();
        assert!(db.get_node("watch").is_none());
        assert!(db.get_node("out").is_none());
        assert_eq!(db.notes().len(), 1);
        assert_eq!(db.transition_count(), 1);
    }

    #[test]
    fn test_frontmatter_title_captured() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();

        let input = "---\ntitle: Simple sample\n---\nstateDiagram-v2\n    [*] --> Still\n";
        parser.parse(input, &mut db).unwrap();
        assert_eq!(db.title(), Some("Simple sample"));
        assert_eq!(db.transition_count(), 1);
    }

    #[test]
    fn test_broader_id_charset() {
        let parser = StateParser::new();
        let result = parser.parse_statement("state.one --> state.two").unwrap();
        assert_eq!(
            result,
            Statement::Transition {
                from: "state.one".to_string(),
                to: "state.two".to_string(),
                label: None,
                from_class: None,
                to_class: None,
            }
        );
    }

    #[test]
    fn test_case_insensitive_keywords() {
        let parser = StateParser::new();
        assert_eq!(
            parser.parse_statement("STATE \"desc\" AS s1").unwrap(),
            Statement::StateDecl {
                id: "s1".to_string(),
                label: Some("desc".to_string()),
                kind: StateKind::Normal,
            }
        );
    }

    #[test]
    fn test_crlf_and_indentation_tolerated() {
        let parser = StateParser::new();
        let mut db = StateDatabase::new();
        let input = "stateDiagram-v2\r\n\t[*] --> Idle\r\n    Idle --> [*]\r\n";
        parser.parse(input, &mut db).unwrap();
        assert_eq!(db.transition_count(), 2);
    }
}
