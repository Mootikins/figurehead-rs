//! Class diagram parser using chumsky
//!
//! Parses Mermaid.js class diagram syntax into AST structures.
//!
//! The input is first split into logical statements (handling comments,
//! frontmatter, blank lines and `{ ... }` blocks), then each statement is
//! parsed with chumsky combinators.

use super::database::{
    ClassDirection, Classifier, HeadKind, LineStyle, RelationshipKind, Visibility,
};
use crate::core::chumsky_utils::inline_whitespace;
use crate::core::{invalid_statement, skip, Diagnostics, Source};

/// A line or a statement, with the number of its first line if it is known
type Line = (Option<usize>, String);
use anyhow::{anyhow, Result};
use chumsky::prelude::*;

/// AST types for class diagram parsing

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedMember {
    pub visibility: Option<Visibility>,
    pub name: String,
    /// Parameter list text for methods (None for attributes)
    pub params: Option<String>,
    pub member_type: Option<String>,
    pub classifier: Option<Classifier>,
    pub is_method: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedClass {
    pub name: String,
    pub label: Option<String>,
    pub annotation: Option<String>,
    pub members: Vec<ParsedMember>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedRelationship {
    pub from: String,
    pub to: String,
    pub kind: RelationshipKind,
    pub label: Option<String>,
    pub from_cardinality: Option<String>,
    pub to_cardinality: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedNote {
    pub text: String,
    pub for_class: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Class(ParsedClass),
    Relationship(ParsedRelationship),
    /// Colon member statement: `Animal : +int age`
    Member {
        class: String,
        member: ParsedMember,
    },
    /// Standalone annotation: `<<Interface>> Shape`
    Annotation {
        class: String,
        text: String,
    },
    Note(ParsedNote),
    Direction(ClassDirection),
    Namespace {
        name: String,
        statements: Vec<Statement>,
    },
    /// Recognized but meaningless in terminal output (click, style, classDef, ...)
    Ignored,
}

/// Chumsky-based class diagram parser
pub struct ChumskyClassParser;

impl ChumskyClassParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a complete class diagram
    pub fn parse_diagram(
        &self,
        input: &str,
        diagnostics: &mut Diagnostics,
    ) -> Result<Vec<Statement>> {
        let lines = Self::logical_lines(input);

        // Strip the diagram header if present (classDiagram / classDiagram-v2)
        let mut lines = lines;
        if let Some((_, first)) = lines.first() {
            let lower = first.to_lowercase();
            if lower.starts_with("classdiagram") {
                let prefix_len = if lower.starts_with("classdiagram-v2") {
                    "classdiagram-v2".len()
                } else {
                    "classdiagram".len()
                };
                let rest = first[prefix_len..].trim().to_string();
                if rest.is_empty() {
                    lines.remove(0);
                } else {
                    lines[0].1 = rest;
                }
            }
        }

        Ok(Self::dispatch_all(&lines, diagnostics))
    }

    /// Parse the statements of these lines. Skip each statement that is not valid.
    fn dispatch_all(lines: &[Line], diagnostics: &mut Diagnostics) -> Vec<Statement> {
        let mut statements = Vec::new();
        for (line, text) in Self::assemble_statements(lines) {
            match Self::dispatch_statement(&text, diagnostics) {
                Ok(Statement::Ignored) => {}
                Ok(st) => statements.push(st),
                Err(_) => skip!(diagnostics, line, text, invalid_statement("class diagram")),
            }
        }
        statements
    }

    /// Parse a single statement
    pub fn parse_statement(&self, input: &str) -> Result<Statement> {
        let lines = Self::logical_lines(input);
        let statements = Self::assemble_statements(&lines);
        let first = statements
            .first()
            .ok_or_else(|| anyhow!("No statement found"))?;
        Self::dispatch_statement(&first.1, &mut Diagnostics::default())
    }

    // =========================================================================
    // Preprocessing
    // =========================================================================

    /// Split input into trimmed lines that are not blank, with their numbers
    fn logical_lines(input: &str) -> Vec<Line> {
        Source::new(input)
            .lines()
            .map(|line| (Some(line.number), line.text.trim().to_string()))
            .collect()
    }

    /// Group lines into logical statements, joining `{ ... }` blocks that span
    /// multiple lines. A statement has the number of its first line.
    fn assemble_statements(lines: &[Line]) -> Vec<Line> {
        let mut statements = Vec::new();
        let mut current = String::new();
        let mut number = None;
        let mut depth: i32 = 0;

        for (line_number, line) in lines {
            let opens = line.matches('{').count() as i32;
            let closes = line.matches('}').count() as i32;

            if current.is_empty() {
                current = line.clone();
                number = *line_number;
            } else {
                current.push('\n');
                current.push_str(line);
            }
            depth += opens - closes;

            if depth <= 0 {
                statements.push((number, std::mem::take(&mut current)));
                depth = 0;
            }
        }
        // Tolerate unclosed blocks: emit what we have
        if !current.is_empty() {
            statements.push((number, current));
        }
        statements
    }

    // =========================================================================
    // Statement dispatch
    // =========================================================================

    fn starts_with_word(text: &str, word: &str) -> bool {
        text.starts_with(word)
            && match text[word.len()..].chars().next() {
                None => true,
                Some(c) => !(c.is_alphanumeric() || c == '_' || c == '-'),
            }
    }

    fn dispatch_statement(text: &str, diagnostics: &mut Diagnostics) -> Result<Statement> {
        let t = text.trim();

        if Self::starts_with_word(t, "class") {
            return Self::parse_class_text(t).map(Statement::Class);
        }
        if Self::starts_with_word(t, "namespace") {
            return Self::parse_namespace_text(t, diagnostics);
        }
        if Self::starts_with_word(t, "direction") {
            let dir = t["direction".len()..].trim();
            return ClassDirection::parse(dir)
                .map(Statement::Direction)
                .ok_or_else(|| anyhow!("Unknown direction: {}", t));
        }
        if t.starts_with("<<") {
            return Self::parse_annotation_text(t);
        }
        if Self::starts_with_word(t, "note") {
            return Self::parse_note_text(t).map(Statement::Note);
        }

        // Parse-and-ignore statements: meaningless in terminal output
        const IGNORED_PREFIXES: [&str; 8] = [
            "click", "callback", "link", "style", "classDef", "cssClass", "accTitle", "accDescr",
        ];
        for prefix in IGNORED_PREFIXES {
            if Self::starts_with_word(t, prefix)
                || t.to_lowercase()
                    .starts_with(&format!("{}:", prefix.to_lowercase()))
            {
                return Ok(Statement::Ignored);
            }
        }

        // Relationship statement
        let rel_parser = Self::relationship_parser().then_ignore(end());
        if let Ok(rel) = rel_parser.parse(t).into_result() {
            return Ok(Statement::Relationship(rel));
        }

        // Colon member statement: `Animal : +int age`
        let member_stmt = Self::class_name_parser()
            .then_ignore(inline_whitespace())
            .then_ignore(just(':'))
            .then(
                none_of("\n\r")
                    .repeated()
                    .to_slice()
                    .map(|s: &str| s.to_string()),
            )
            .then_ignore(end());
        if let Ok(((name, _generic), member_text)) = member_stmt.parse(t).into_result() {
            if let Some(member) = Self::member_from_text(&member_text) {
                return Ok(Statement::Member {
                    class: name,
                    member,
                });
            }
        }

        Err(anyhow!("Unrecognized class diagram statement: {}", t))
    }

    // =========================================================================
    // Sub-parsers
    // =========================================================================

    /// Parse a class name: backtick-quoted or an extended identifier
    /// (unicode alphanumerics, `_`, dots and dashes), plus an optional
    /// `~generic~` suffix.
    fn class_name_parser<'src>() -> impl Parser<'src, &'src str, (String, Option<String>)> + Clone {
        let backtick = just('`')
            .ignore_then(none_of('`').repeated().at_least(1).to_slice())
            .then_ignore(just('`'))
            .map(|s: &str| s.to_string());

        let ident_char = any()
            .filter(|c: &char| c.is_alphanumeric() || *c == '_')
            .ignored();
        // '.' is part of a name only when not followed by another '.' (which
        // would be the `..` line operator)
        let dot = just('.')
            .then_ignore(any().filter(|c: &char| *c != '.').rewind())
            .ignored();
        // '-' is part of a name only when not starting `--` or `->`
        let dash = just('-')
            .then_ignore(any().filter(|c: &char| *c != '-' && *c != '>').rewind())
            .ignored();

        let plain = any()
            .filter(|c: &char| c.is_alphanumeric() || *c == '_')
            .ignored()
            .then(choice((ident_char, dot, dash)).repeated())
            .to_slice()
            .map(|s: &str| s.to_string());

        // The generic part reads to the last `~` of the name, so that
        // `Box~List~T~~` gives `List~T~` (an extension of Mermaid, see
        // decision D8). A `~` is inside the part if a word character, a
        // comma or another `~` follows it. Thus `A~T~ --> B~U~` stays two names.
        let inner_tilde = just('~').then(
            any()
                .filter(|c: &char| c.is_alphanumeric() || matches!(c, '_' | ',' | '~'))
                .rewind(),
        );
        let generic = just('~')
            .ignore_then(
                none_of("~\n\r")
                    .ignored()
                    .or(inner_tilde.ignored())
                    .repeated()
                    .to_slice(),
            )
            .then_ignore(just('~'))
            .map(|s: &str| s.to_string());

        backtick.or(plain).then(generic.or_not())
    }

    fn quoted_string_parser<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        just('"')
            .ignore_then(none_of('"').repeated().to_slice())
            .then_ignore(just('"'))
            .map(|s: &str| s.to_string())
    }

    fn relationship_parser<'src>() -> impl Parser<'src, &'src str, ParsedRelationship> + Clone {
        let iws = inline_whitespace();
        let name = Self::class_name_parser().map(|(n, _)| n);
        let quoted = Self::quoted_string_parser();

        let left_head = choice((
            just("<|").to(HeadKind::Triangle),
            just("()").to(HeadKind::Lollipop),
            just('<').to(HeadKind::Arrow),
            just('*').to(HeadKind::FilledDiamond),
            just('o').to(HeadKind::OpenDiamond),
        ));
        let right_head = choice((
            just("|>").to(HeadKind::Triangle),
            just("()").to(HeadKind::Lollipop),
            just('>').to(HeadKind::Arrow),
            just('*').to(HeadKind::FilledDiamond),
            just('o').to(HeadKind::OpenDiamond),
        ));
        let line = just("--")
            .to(LineStyle::Solid)
            .or(just("..").to(LineStyle::Dashed));

        let relation = choice((
            left_head
                .then_ignore(iws.clone())
                .then(line)
                .map(|(h, l)| (h, l)),
            line.map(|l| (HeadKind::None, l)),
        ))
        .then(right_head.or_not())
        .map(|((from_head, line), to_head)| RelationshipKind {
            from_head,
            to_head: to_head.unwrap_or(HeadKind::None),
            line,
        });

        let label = just(':')
            .ignore_then(none_of("\n\r").repeated().to_slice())
            .map(|s: &str| s.trim().to_string())
            .or_not();

        name.clone()
            .then_ignore(iws.clone())
            .then(quoted.clone().or_not())
            .then_ignore(iws.clone())
            .then(relation)
            .then_ignore(iws.clone())
            .then(quoted.or_not())
            .then_ignore(iws.clone())
            .then(name)
            .then_ignore(iws.clone())
            .then(label)
            .map(
                |(((((from, from_card), kind), to_card), to), label)| ParsedRelationship {
                    from,
                    to,
                    kind,
                    label: label.filter(|s| !s.is_empty()),
                    from_cardinality: from_card.filter(|s| !s.is_empty()),
                    to_cardinality: to_card.filter(|s| !s.is_empty()),
                },
            )
    }

    /// Parse a `class ...` statement (header line plus optional `{ body }`).
    fn parse_class_text(text: &str) -> Result<ParsedClass> {
        // Split off body
        let (header, body) = match text.find('{') {
            Some(open) => {
                let close = text.rfind('}').unwrap_or(text.len());
                let body = if close > open {
                    &text[open + 1..close]
                } else {
                    ""
                };
                (&text[..open], Some(body))
            }
            None => (text, None),
        };

        let iws = inline_whitespace();
        let label_bracket = just('[')
            .ignore_then(inline_whitespace())
            .ignore_then(Self::quoted_string_parser())
            .then_ignore(inline_whitespace())
            .then_ignore(just(']'));
        let css_class = just(":::")
            .then(
                any()
                    .filter(|c: &char| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .repeated()
                    .at_least(1),
            )
            .ignored();
        let annotation_inline = just("<<")
            .ignore_then(none_of(">\n\r").repeated().at_least(1).to_slice())
            .then_ignore(just(">>"))
            .map(|s: &str| s.trim().to_string());

        let header_parser = just("class")
            .then(inline_whitespace())
            .ignore_then(Self::class_name_parser())
            .then_ignore(iws.clone())
            .then(label_bracket.or_not())
            .then_ignore(iws.clone())
            .then(css_class.or_not())
            .then_ignore(iws.clone())
            .then(annotation_inline.or_not())
            .then_ignore(iws)
            .then_ignore(end());

        let ((((name, generic), label), _css), annotation) = header_parser
            .parse(header.trim())
            .into_result()
            .map_err(|errors| anyhow!("Invalid class statement: {:?}", errors))?;

        // Display label: explicit label wins; otherwise render generics as <T>
        let label = label.or_else(|| generic.as_ref().map(|g| format!("{}<{}>", name, g)));

        let mut members = Vec::new();
        let mut body_annotation = None;
        if let Some(body) = body {
            for line in body.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Some(inner) = line
                    .strip_prefix("<<")
                    .and_then(|rest| rest.strip_suffix(">>"))
                {
                    body_annotation = Some(inner.trim().to_string());
                    continue;
                }
                if let Some(member) = Self::member_from_text(line) {
                    members.push(member);
                }
            }
        }

        Ok(ParsedClass {
            name,
            label,
            annotation: annotation.or(body_annotation),
            members,
        })
    }

    /// Parse a `namespace Name { ... }` statement
    fn parse_namespace_text(text: &str, diagnostics: &mut Diagnostics) -> Result<Statement> {
        let open = text
            .find('{')
            .ok_or_else(|| anyhow!("namespace without body: {}", text))?;
        let close = text.rfind('}').unwrap_or(text.len());
        let header = text[..open].trim();
        let body = if close > open {
            &text[open + 1..close]
        } else {
            ""
        };

        let name = header["namespace".len()..].trim();
        if name.is_empty() {
            return Err(anyhow!("namespace without a name"));
        }

        // shortcut: lines in a namespace have no number, add them if a user asks.
        let lines: Vec<Line> = body
            .lines()
            .map(|l| (None, l.trim().to_string()))
            .filter(|(_, l)| !l.is_empty())
            .collect();
        Ok(Statement::Namespace {
            name: name.to_string(),
            statements: Self::dispatch_all(&lines, diagnostics),
        })
    }

    /// Parse a standalone annotation statement: `<<Interface>> Shape`
    fn parse_annotation_text(text: &str) -> Result<Statement> {
        let parser = just("<<")
            .ignore_then(none_of(">\n\r").repeated().at_least(1).to_slice())
            .then_ignore(just(">>"))
            .then_ignore(inline_whitespace())
            .then(Self::class_name_parser())
            .then_ignore(inline_whitespace())
            .then_ignore(end());

        let (annotation, (class, _generic)) = parser
            .parse(text)
            .into_result()
            .map_err(|errors| anyhow!("Invalid annotation statement: {:?}", errors))?;

        Ok(Statement::Annotation {
            class,
            text: annotation.trim().to_string(),
        })
    }

    /// Parse a note statement: `note "text"` or `note for Class "text"`
    fn parse_note_text(text: &str) -> Result<ParsedNote> {
        let iws = inline_whitespace();
        let quoted = Self::quoted_string_parser();

        let note_for = just("for")
            .then(one_of(" \t").repeated().at_least(1))
            .ignore_then(Self::class_name_parser())
            .then_ignore(iws.clone())
            .then(quoted.clone())
            .map(|((class, _), text)| ParsedNote {
                text,
                for_class: Some(class),
            });
        let note_free = quoted.map(|text| ParsedNote {
            text,
            for_class: None,
        });

        let parser = just("note")
            .then(one_of(" \t").repeated().at_least(1))
            .ignore_then(note_for.or(note_free))
            .then_ignore(iws)
            .then_ignore(end());

        parser
            .parse(text)
            .into_result()
            .map_err(|errors| anyhow!("Invalid note statement: {:?}", errors))
    }

    // =========================================================================
    // Member text parsing (mirrors mermaid's ClassMember.parseMember)
    // =========================================================================

    /// Parse a single member line (attribute or method) from raw text.
    pub fn member_from_text(text: &str) -> Option<ParsedMember> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }

        // Leading visibility character
        let first = text.chars().next()?;
        let (visibility, rest) = match Visibility::from_char(first) {
            Some(v) if text.chars().count() > 1 => (Some(v), text[first.len_utf8()..].trim_start()),
            _ => (None, text),
        };
        if rest.is_empty() {
            return None;
        }

        if let Some(open) = rest.find('(') {
            // Method: name(params) [classifier] [return type] [classifier]
            let name = rest[..open].trim().to_string();
            if name.is_empty() {
                return None;
            }
            let after_open = &rest[open + 1..];
            let (params, mut post) = match after_open.find(')') {
                Some(close) => (
                    after_open[..close].trim().to_string(),
                    after_open[close + 1..].trim(),
                ),
                None => (after_open.trim().to_string(), ""),
            };

            let mut classifier = None;
            // Classifier directly after the parens: `()*` / `()$`
            if let Some(stripped) = post.strip_prefix('*') {
                classifier = Some(Classifier::Abstract);
                post = stripped.trim_start();
            } else if let Some(stripped) = post.strip_prefix('$') {
                classifier = Some(Classifier::Static);
                post = stripped.trim_start();
            }
            // Colon-form return type (`): type`) — mermaid's documented form is
            // a space (`) type`); accept both.
            if let Some(stripped) = post.strip_prefix(':') {
                post = stripped.trim_start();
            }
            let mut ret = post.trim_end().to_string();
            if ret.ends_with('*') {
                classifier = Some(Classifier::Abstract);
                ret.pop();
            } else if ret.ends_with('$') {
                classifier = Some(Classifier::Static);
                ret.pop();
            }
            let ret = ret.trim().to_string();

            Some(ParsedMember {
                visibility,
                name,
                params: Some(params),
                member_type: (!ret.is_empty()).then_some(ret),
                classifier,
                is_method: true,
            })
        } else {
            // Attribute: name[: type] [classifier]
            let mut body = rest.trim().to_string();
            let mut classifier = None;
            if body.ends_with('*') {
                classifier = Some(Classifier::Abstract);
                body.pop();
            } else if body.ends_with('$') {
                classifier = Some(Classifier::Static);
                body.pop();
            }
            let body = body.trim();
            if body.is_empty() {
                return None;
            }
            let (name, member_type) = match body.find(':') {
                Some(i) => {
                    let ty = body[i + 1..].trim();
                    (
                        body[..i].trim().to_string(),
                        (!ty.is_empty()).then(|| ty.to_string()),
                    )
                }
                None => (body.to_string(), None),
            };

            Some(ParsedMember {
                visibility,
                name,
                params: None,
                member_type,
                classifier,
                is_method: false,
            })
        }
    }
}

impl Default for ChumskyClassParser {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_statement_error_names_the_statement() {
        let error = ChumskyClassParser::new()
            .parse_statement("@@@ x")
            .unwrap_err();
        assert!(error.to_string().contains("@@@ x"), "{error}");
    }

    #[test]
    fn test_parse_simple_class() {
        let parser = ChumskyClassParser::new();
        let result = parser.parse_statement("class Animal").unwrap();

        match result {
            Statement::Class(class) => {
                assert_eq!(class.name, "Animal");
                assert!(class.members.is_empty());
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_class_with_body() {
        let parser = ChumskyClassParser::new();
        let input = "class Animal { +name: string }";
        let result = parser.parse_statement(input).unwrap();

        match result {
            Statement::Class(class) => {
                assert_eq!(class.name, "Animal");
                assert_eq!(class.members.len(), 1);
                assert_eq!(class.members[0].name, "name");
                assert_eq!(class.members[0].visibility, Some(Visibility::Public));
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_inheritance() {
        let parser = ChumskyClassParser::new();
        let result = parser.parse_statement("Animal <|-- Dog").unwrap();

        match result {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "Animal");
                assert_eq!(rel.to, "Dog");
                assert_eq!(rel.kind, RelationshipKind::INHERITANCE);
            }
            _ => panic!("Expected relationship statement"),
        }
    }

    #[test]
    fn test_parse_relationship_with_label() {
        let parser = ChumskyClassParser::new();
        let result = parser
            .parse_statement("Customer --> Order : places")
            .unwrap();

        match result {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "Customer");
                assert_eq!(rel.to, "Order");
                assert_eq!(rel.kind, RelationshipKind::ASSOCIATION);
                assert_eq!(rel.label, Some("places".to_string()));
            }
            _ => panic!("Expected relationship statement"),
        }
    }

    #[test]
    fn test_parse_composition() {
        let parser = ChumskyClassParser::new();
        let result = parser.parse_statement("Person *-- Heart").unwrap();

        match result {
            Statement::Relationship(rel) => {
                assert_eq!(rel.kind, RelationshipKind::COMPOSITION);
            }
            _ => panic!("Expected relationship statement"),
        }
    }

    #[test]
    fn test_parse_aggregation() {
        let parser = ChumskyClassParser::new();
        let result = parser.parse_statement("Library o-- Book").unwrap();

        match result {
            Statement::Relationship(rel) => {
                assert_eq!(rel.kind, RelationshipKind::AGGREGATION);
            }
            _ => panic!("Expected relationship statement"),
        }
    }

    #[test]
    fn test_parse_dependency() {
        let parser = ChumskyClassParser::new();
        let result = parser.parse_statement("Client ..> Service").unwrap();

        match result {
            Statement::Relationship(rel) => {
                assert_eq!(rel.kind, RelationshipKind::DEPENDENCY);
            }
            _ => panic!("Expected relationship statement"),
        }
    }

    #[test]
    fn test_parse_realization() {
        let parser = ChumskyClassParser::new();
        let result = parser.parse_statement("Shape ..|> Drawable").unwrap();

        match result {
            Statement::Relationship(rel) => {
                assert_eq!(rel.kind, RelationshipKind::REALIZATION);
            }
            _ => panic!("Expected relationship statement"),
        }
    }

    #[test]
    fn test_parse_reversed_operators() {
        let parser = ChumskyClassParser::new();

        let rel = |input: &str| match parser.parse_statement(input).unwrap() {
            Statement::Relationship(rel) => rel,
            other => panic!("Expected relationship, got {:?}", other),
        };

        let r = rel("classA --|> classB");
        assert_eq!(r.kind.to_head, HeadKind::Triangle);
        assert_eq!(r.kind.from_head, HeadKind::None);
        assert_eq!(r.kind.line, LineStyle::Solid);

        let r = rel("classC --* classD");
        assert_eq!(r.kind.to_head, HeadKind::FilledDiamond);

        let r = rel("classE --o classF");
        assert_eq!(r.kind.to_head, HeadKind::OpenDiamond);

        let r = rel("classG <-- classH");
        assert_eq!(r.kind.from_head, HeadKind::Arrow);

        let r = rel("classK <.. classL");
        assert_eq!(r.kind.from_head, HeadKind::Arrow);
        assert_eq!(r.kind.line, LineStyle::Dashed);

        let r = rel("classM <|.. classN");
        assert_eq!(r.kind.from_head, HeadKind::Triangle);
        assert_eq!(r.kind.line, LineStyle::Dashed);
    }

    #[test]
    fn test_parse_two_way_relation() {
        let parser = ChumskyClassParser::new();
        match parser.parse_statement("Animal <|--|> Zebra").unwrap() {
            Statement::Relationship(rel) => {
                assert_eq!(rel.kind.from_head, HeadKind::Triangle);
                assert_eq!(rel.kind.to_head, HeadKind::Triangle);
            }
            _ => panic!("Expected relationship"),
        }
    }

    #[test]
    fn test_parse_cardinality() {
        let parser = ChumskyClassParser::new();
        match parser
            .parse_statement(r#"Customer "1" --> "*" Ticket"#)
            .unwrap()
        {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from_cardinality, Some("1".to_string()));
                assert_eq!(rel.to_cardinality, Some("*".to_string()));
            }
            _ => panic!("Expected relationship"),
        }
    }

    #[test]
    fn test_parse_colon_member_statement() {
        let parser = ChumskyClassParser::new();
        match parser.parse_statement("Animal : +int age").unwrap() {
            Statement::Member { class, member } => {
                assert_eq!(class, "Animal");
                assert_eq!(member.name, "int age");
                assert_eq!(member.visibility, Some(Visibility::Public));
                assert!(!member.is_method);
            }
            other => panic!("Expected member statement, got {:?}", other),
        }

        match parser.parse_statement("Animal: +isMammal()").unwrap() {
            Statement::Member { class, member } => {
                assert_eq!(class, "Animal");
                assert_eq!(member.name, "isMammal");
                assert!(member.is_method);
            }
            other => panic!("Expected member statement, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_method() {
        let parser = ChumskyClassParser::new();
        let input = "class Animal { +eat() }";
        let result = parser.parse_statement(input).unwrap();

        match result {
            Statement::Class(class) => {
                assert_eq!(class.members.len(), 1);
                assert!(class.members[0].is_method);
                assert_eq!(class.members[0].name, "eat");
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_method_params_preserved() {
        let member = ChumskyClassParser::member_from_text("+deposit(amount)").unwrap();
        assert!(member.is_method);
        assert_eq!(member.params, Some("amount".to_string()));
    }

    #[test]
    fn test_parse_space_form_return_type() {
        let member = ChumskyClassParser::member_from_text("+deposit(amount) bool").unwrap();
        assert_eq!(member.member_type, Some("bool".to_string()));
        assert_eq!(member.params, Some("amount".to_string()));

        let member = ChumskyClassParser::member_from_text("+getPoints() List~int~").unwrap();
        assert_eq!(member.member_type, Some("List~int~".to_string()));
    }

    #[test]
    fn test_parse_return_type_with_classifier() {
        let member = ChumskyClassParser::member_from_text("+calc() int*").unwrap();
        assert_eq!(member.member_type, Some("int".to_string()));
        assert_eq!(member.classifier, Some(Classifier::Abstract));
    }

    #[test]
    fn test_parse_abstract_method() {
        let parser = ChumskyClassParser::new();
        let input = "class Animal { #digest()* }";
        let result = parser.parse_statement(input).unwrap();

        match result {
            Statement::Class(class) => {
                assert_eq!(class.members[0].classifier, Some(Classifier::Abstract));
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_static_method() {
        let parser = ChumskyClassParser::new();
        let input = "class Util { +getInstance()$ }";
        let result = parser.parse_statement(input).unwrap();

        match result {
            Statement::Class(class) => {
                assert_eq!(class.members[0].classifier, Some(Classifier::Static));
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_class_generics() {
        let parser = ChumskyClassParser::new();
        match parser.parse_statement("class Square~Shape~").unwrap() {
            Statement::Class(class) => {
                assert_eq!(class.name, "Square");
                assert_eq!(class.label, Some("Square<Shape>".to_string()));
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_class_label() {
        let parser = ChumskyClassParser::new();
        match parser
            .parse_statement(r#"class Animal["Animal with a label"]"#)
            .unwrap()
        {
            Statement::Class(class) => {
                assert_eq!(class.name, "Animal");
                assert_eq!(class.label, Some("Animal with a label".to_string()));
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_backtick_names() {
        let parser = ChumskyClassParser::new();
        match parser.parse_statement("class `Animal Class!`").unwrap() {
            Statement::Class(class) => {
                assert_eq!(class.name, "Animal Class!");
            }
            _ => panic!("Expected class statement"),
        }

        match parser
            .parse_statement("`Animal Class!` --> `Car Class`")
            .unwrap()
        {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "Animal Class!");
                assert_eq!(rel.to, "Car Class");
            }
            _ => panic!("Expected relationship"),
        }
    }

    #[test]
    fn test_parse_extended_charset_names() {
        let parser = ChumskyClassParser::new();
        match parser
            .parse_statement("namespaceA.ClassB --> Class-C")
            .unwrap()
        {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "namespaceA.ClassB");
                assert_eq!(rel.to, "Class-C");
            }
            _ => panic!("Expected relationship"),
        }
    }

    #[test]
    fn test_parse_annotation_forms() {
        let parser = ChumskyClassParser::new();

        // In-body form
        match parser
            .parse_statement("class Shape {\n<<interface>>\ndraw()\n}")
            .unwrap()
        {
            Statement::Class(class) => {
                assert_eq!(class.annotation, Some("interface".to_string()));
                assert_eq!(class.members.len(), 1);
            }
            _ => panic!("Expected class statement"),
        }

        // Standalone form
        match parser.parse_statement("<<enumeration>> Shape2").unwrap() {
            Statement::Annotation { class, text } => {
                assert_eq!(class, "Shape2");
                assert_eq!(text, "enumeration");
            }
            _ => panic!("Expected annotation statement"),
        }

        // Inline form
        match parser.parse_statement("class Shape3 <<service>>").unwrap() {
            Statement::Class(class) => {
                assert_eq!(class.annotation, Some("service".to_string()));
            }
            _ => panic!("Expected class statement"),
        }
    }

    #[test]
    fn test_parse_notes() {
        let parser = ChumskyClassParser::new();

        match parser
            .parse_statement(r#"note "This is a general note""#)
            .unwrap()
        {
            Statement::Note(note) => {
                assert_eq!(note.text, "This is a general note");
                assert!(note.for_class.is_none());
            }
            _ => panic!("Expected note"),
        }

        match parser
            .parse_statement(r#"note for MyClass "can fly<br>can swim""#)
            .unwrap()
        {
            Statement::Note(note) => {
                assert_eq!(note.for_class, Some("MyClass".to_string()));
                assert_eq!(note.text, "can fly<br>can swim");
            }
            _ => panic!("Expected note"),
        }
    }

    #[test]
    fn test_parse_direction() {
        let parser = ChumskyClassParser::new();
        match parser.parse_statement("direction RL").unwrap() {
            Statement::Direction(d) => assert_eq!(d, ClassDirection::RL),
            _ => panic!("Expected direction"),
        }
    }

    #[test]
    fn test_parse_namespace() {
        let parser = ChumskyClassParser::new();
        let input = "namespace BaseShapes {\n  class Triangle\n  class Rectangle {\n    double width\n  }\n}";
        match parser.parse_statement(input).unwrap() {
            Statement::Namespace { name, statements } => {
                assert_eq!(name, "BaseShapes");
                assert_eq!(statements.len(), 2);
            }
            other => panic!("Expected namespace, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_ignored_statements() {
        let parser = ChumskyClassParser::new();
        for input in [
            r#"click Shape2 href "https://github.com" "tooltip" _blank"#,
            r#"callback Shape "cbFn" "tooltip""#,
            r#"link Shape "https://github.com""#,
            "style Animal fill:#f9f,stroke:#333,stroke-width:4px",
            "classDef pink fill:#f96",
            r#"cssClass "nodeId1,nodeId2" pink"#,
            "accTitle: My diagram",
        ] {
            assert_eq!(
                parser.parse_statement(input).unwrap(),
                Statement::Ignored,
                "should ignore: {}",
                input
            );
        }
    }

    #[test]
    fn test_parse_comments_and_blank_lines() {
        let parser = ChumskyClassParser::new();
        let input =
            "classDiagram\n%% this is a comment\n\nclass Shape\n%%{init: {'theme':'dark'}}%%\n";
        let result = parser
            .parse_diagram(input, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_parse_frontmatter_tolerated() {
        let parser = ChumskyClassParser::new();
        let input = "---\ntitle: Animal example\n---\nclassDiagram\nclass Animal";
        let result = parser
            .parse_diagram(input, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_parse_crlf_line_endings() {
        let parser = ChumskyClassParser::new();
        let input = "classDiagram\r\nclass Animal\r\nAnimal <|-- Dog\r\n";
        let result = parser
            .parse_diagram(input, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn test_parse_classdiagram_v2_header() {
        let parser = ChumskyClassParser::new();
        let input = "classDiagram-v2\n  class Animal";
        let result = parser
            .parse_diagram(input, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_parse_full_diagram() {
        let parser = ChumskyClassParser::new();
        let input = r#"classDiagram
            class Animal {
                +name: string
            }
            Animal <|-- Dog"#;

        let result = parser
            .parse_diagram(input, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn test_parse_relationships_only() {
        let parser = ChumskyClassParser::new();
        // First test: single relationship without header
        let input1 = "Person *-- Heart";
        let result1 = parser.parse_statement(input1);
        assert!(result1.is_ok(), "Single relationship failed: {:?}", result1);

        // Second test: with header, single relationship
        let input2 = "classDiagram\nPerson *-- Heart";
        let result2 = parser.parse_diagram(input2, &mut Diagnostics::default());
        assert!(
            result2.is_ok(),
            "With header single relationship failed: {:?}",
            result2
        );

        // Third test: full test with indentation
        let input3 = r#"classDiagram
    Person *-- Heart
    Person *-- Brain"#;
        let result3 = parser.parse_diagram(input3, &mut Diagnostics::default());
        assert!(result3.is_ok(), "Full test failed: {:?}", result3);
        assert_eq!(result3.unwrap().len(), 2);
    }
}
