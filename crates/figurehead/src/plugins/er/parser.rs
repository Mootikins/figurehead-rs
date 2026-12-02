//! ER diagram parser using chumsky
//!
//! Parses Mermaid.js `erDiagram` syntax into statements. Parsing is
//! statement-based: the pipeline splits preprocessed input into logical
//! chunks (attribute blocks may span lines) and each chunk is parsed
//! independently so unknown statements can be skipped with a warning.

use super::database::{Attribute, Cardinality, ErDirection, Relationship};
use crate::core::chumsky_utils::{inline_whitespace, optional_whitespace};
use crate::core::{skip, Diagnostics};
use anyhow::Result;
use chumsky::prelude::*;
use tracing::trace;

/// A parsed entity declaration
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEntity {
    pub name: String,
    pub alias: Option<String>,
    pub attributes: Vec<Attribute>,
}

/// One parsed ER statement
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Entity(ParsedEntity),
    Relationship(Relationship),
    Direction(ErDirection),
    /// Statements that are meaningless in a terminal (style, classDef,
    /// class, title, accTitle, accDescr) — parsed and gracefully ignored.
    Ignored,
}

/// Chumsky-based ER diagram statement parser
pub struct ErParser;

impl ErParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a full (preprocessed) diagram body into statements.
    ///
    /// `body` must no longer contain the `erDiagram` header, comments, or
    /// frontmatter. Unparseable chunks are skipped with a warning; an error
    /// is returned only if nothing at all could be parsed while input was
    /// non-empty.
    pub fn parse_body(&self, body: &str, diagnostics: &mut Diagnostics) -> Result<Vec<Statement>> {
        let chunks = split_chunks(body);
        let mut statements = Vec::new();
        let mut failed: Vec<String> = Vec::new();

        for chunk in &chunks {
            match self.parse_statement(chunk) {
                Ok(stmt) => {
                    trace!(chunk = %chunk, "parsed er statement");
                    statements.push(stmt);
                }
                Err(err) => {
                    skip!(
                        diagnostics,
                        None,
                        chunk,
                        format!("skipping unparseable er statement: {err}")
                    );
                    failed.push(chunk.clone());
                }
            }
        }

        if statements.is_empty() && !failed.is_empty() {
            anyhow::bail!(
                "no valid er statements found; first invalid statement: {:?}",
                failed[0]
            );
        }
        Ok(statements)
    }

    /// Parse a single statement chunk
    pub fn parse_statement(&self, input: &str) -> Result<Statement> {
        let parser = statement_parser()
            .padded_by(optional_whitespace())
            .then_ignore(end());
        parser
            .parse(input)
            .into_result()
            .map_err(|errors| anyhow::anyhow!("parse error in {:?}: {:?}", input, errors))
    }
}

impl Default for ErParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Split a diagram body into statement chunks. A chunk is normally one
/// line, but attribute blocks (`{ ... }`) and multiline `accDescr { ... }`
/// blocks are grouped into a single chunk until braces balance.
fn split_chunks(body: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut depth: i32 = 0;

    for line in body.lines() {
        if depth == 0 {
            if line.trim().is_empty() {
                continue;
            }
            current = line.to_string();
        } else {
            current.push('\n');
            current.push_str(line);
        }
        depth += brace_balance(line);
        if depth <= 0 {
            depth = 0;
            chunks.push(std::mem::take(&mut current));
        }
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Net brace balance of a line, ignoring braces inside double quotes and
/// braces that belong to cardinality glyphs (`o{`, `|{`, `}o`, `}|`).
fn brace_balance(line: &str) -> i32 {
    let mut depth = 0;
    let mut in_quotes = false;
    let chars: Vec<char> = line.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '"' => in_quotes = !in_quotes,
            '{' if !in_quotes => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                if prev != 'o' && prev != '|' {
                    depth += 1;
                }
            }
            '}' if !in_quotes => {
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next != 'o' && next != '|' {
                    depth -= 1;
                }
            }
            _ => {}
        }
    }
    depth
}

// ---------------------------------------------------------------------------
// Parser combinators
// ---------------------------------------------------------------------------

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '*') || !c.is_ascii()
}

fn is_attr_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '_' | '-' | '*' | '(' | ')' | '[' | ']' | '~')
        || !c.is_ascii()
}

/// Succeeds (consuming nothing) unless the next char continues a word
fn word_boundary<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
    any()
        .filter(|c: &char| c.is_alphanumeric() || *c == '_')
        .not()
        .ignored()
}

fn quoted_string<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    just('"')
        .ignore_then(none_of("\"\n").repeated().to_slice())
        .then_ignore(just('"'))
        .map(|s: &str| s.to_string())
}

/// Entity name: quoted string or unquoted identifier-ish token
fn entity_name<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    let unquoted = any()
        .filter(|c: &char| is_name_char(*c))
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|s: &str| s.to_string());
    quoted_string().or(unquoted)
}

/// `:::class1,class2` suffix — parsed and ignored
fn class_suffix<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
    just(":::")
        .ignore_then(
            any()
                .filter(|c: &char| !c.is_whitespace() && *c != ':')
                .repeated()
                .at_least(1),
        )
        .ignored()
}

/// Word-alias cardinalities shared by both sides
fn word_cardinality<'src>() -> impl Parser<'src, &'src str, Cardinality> + Clone {
    choice((
        just("one or zero").to(Cardinality::ZeroOrOne),
        just("one or more").to(Cardinality::OneOrMore),
        just("one or many").to(Cardinality::OneOrMore),
        just("zero or one").to(Cardinality::ZeroOrOne),
        just("zero or more").to(Cardinality::ZeroOrMore),
        just("zero or many").to(Cardinality::ZeroOrMore),
        just("many(0)").to(Cardinality::ZeroOrMore),
        just("many(1)").to(Cardinality::OneOrMore),
        just("many").to(Cardinality::ZeroOrMore),
        just("only one").to(Cardinality::ExactlyOne),
        just("one").to(Cardinality::ExactlyOne),
        just("1+").to(Cardinality::OneOrMore),
        just("0+").to(Cardinality::ZeroOrMore),
        just("1").to(Cardinality::ExactlyOne),
    ))
    .then_ignore(word_boundary())
}

/// Cardinality glyphs, valid on either side of the relationship.
///
/// mermaid's lexer (erDiagram.jison) maps both orientations of each glyph
/// pair to the same token, so `|o`/`o|`, `}o`/`o{` and `}|`/`|{` are all
/// legal on either end with identical min/max semantics.
fn glyph_cardinality<'src>() -> impl Parser<'src, &'src str, Cardinality> + Clone {
    choice((
        just("|o").to(Cardinality::ZeroOrOne),
        just("o|").to(Cardinality::ZeroOrOne),
        just("||").to(Cardinality::ExactlyOne),
        just("}o").to(Cardinality::ZeroOrMore),
        just("o{").to(Cardinality::ZeroOrMore),
        just("}|").to(Cardinality::OneOrMore),
        just("|{").to(Cardinality::OneOrMore),
    ))
    .or(word_cardinality())
}

/// Relationship line type: identifying (true) vs non-identifying (false)
fn rel_line<'src>() -> impl Parser<'src, &'src str, bool> + Clone {
    choice((
        just("--").to(true),
        just("..").to(false),
        just(".-").to(false),
        just("-.").to(false),
        just("optionally to").then_ignore(word_boundary()).to(false),
        just("to").then_ignore(word_boundary()).to(true),
    ))
}

/// Full relationship statement: `A ||--o{ B : label`
fn relationship<'src>() -> impl Parser<'src, &'src str, Relationship> + Clone {
    let iws = inline_whitespace();

    let entity_ref = entity_name().then_ignore(class_suffix().or_not());

    let label_text = quoted_string().or(none_of("\n")
        .repeated()
        .to_slice()
        .map(|s: &str| s.trim().trim_matches('"').to_string()));

    let label = just(':')
        .ignore_then(inline_whitespace())
        .ignore_then(label_text)
        .or_not();

    entity_ref
        .clone()
        .then_ignore(iws.clone())
        .then(glyph_cardinality())
        .then_ignore(iws.clone())
        .then(rel_line())
        .then_ignore(iws.clone())
        .then(glyph_cardinality())
        .then_ignore(iws.clone())
        .then(entity_ref)
        .then_ignore(iws)
        .then(label)
        .map(
            |(((((from, from_card), identifying), to_card), to), label)| Relationship {
                from,
                to,
                from_card,
                to_card,
                identifying,
                label: label.filter(|s: &String| !s.is_empty()),
            },
        )
}

/// One attribute row: `type name [PK, FK] ["comment"]`
fn attribute<'src>() -> impl Parser<'src, &'src str, Attribute> + Clone {
    let iws = inline_whitespace();
    let iws1 = one_of(" \t").repeated().at_least(1).ignored();

    let attr_word = any()
        .filter(|c: &char| is_attr_char(*c))
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|s: &str| s.to_string());

    let key = choice((just("PK"), just("FK"), just("UK")))
        .map(|s: &str| s.to_string())
        .then_ignore(word_boundary());

    let keys = key
        .separated_by(just(',').padded_by(iws.clone()))
        .at_least(1)
        .collect::<Vec<String>>();

    attr_word
        .then_ignore(iws1)
        .then(attr_word)
        .then(iws1.ignore_then(keys).or_not())
        .then(iws.ignore_then(quoted_string()).or_not())
        .map(|(((attr_type, name), keys), comment)| Attribute {
            attr_type,
            name,
            keys: keys.unwrap_or_default(),
            comment,
        })
}

/// Entity declaration: `NAME`, `id[Alias]`, optionally followed by `{ attrs }`
fn entity_decl<'src>() -> impl Parser<'src, &'src str, ParsedEntity> + Clone {
    let ows = optional_whitespace();

    let alias = just('[')
        .ignore_then(entity_name())
        .then_ignore(just(']'))
        .or_not();

    let block = just('{')
        .ignore_then(ows.clone())
        .ignore_then(
            attribute()
                .separated_by(one_of(" \t\n\r").repeated().at_least(1))
                .collect::<Vec<Attribute>>(),
        )
        .then_ignore(ows.clone())
        .then_ignore(just('}'));

    entity_name()
        .then(alias)
        .then_ignore(class_suffix().or_not())
        .then(inline_whitespace().ignore_then(block).or_not())
        .map(|((name, alias), attributes)| ParsedEntity {
            name,
            alias,
            attributes: attributes.unwrap_or_default(),
        })
}

/// Any single statement
fn statement_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    let iws1 = one_of(" \t").repeated().at_least(1).ignored();
    let rest_of_line = none_of("\n").repeated().ignored();

    let direction = just("direction")
        .ignore_then(iws1)
        .ignore_then(choice((
            just("TB").to(ErDirection::TB),
            just("TD").to(ErDirection::TB),
            just("BT").to(ErDirection::BT),
            just("LR").to(ErDirection::LR),
            just("RL").to(ErDirection::RL),
        )))
        .then_ignore(word_boundary())
        .then_ignore(rest_of_line)
        .map(Statement::Direction);

    let keyword_ignored = |kw: &'static str| {
        just(kw)
            .then_ignore(iws1)
            .then_ignore(rest_of_line)
            .to(Statement::Ignored)
    };

    let acc_multiline = just("accDescr")
        .then_ignore(optional_whitespace())
        .then_ignore(just('{'))
        .then_ignore(none_of("}").repeated())
        .then_ignore(just('}'))
        .to(Statement::Ignored);

    let acc_line = choice((just("accTitle"), just("accDescr")))
        .then_ignore(inline_whitespace())
        .then_ignore(just(':'))
        .then_ignore(rest_of_line)
        .to(Statement::Ignored);

    choice((
        direction,
        keyword_ignored("classDef"),
        keyword_ignored("class"),
        keyword_ignored("style"),
        keyword_ignored("title"),
        acc_multiline,
        acc_line,
        relationship().map(Statement::Relationship),
        entity_decl().map(Statement::Entity),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Statement {
        ErParser::new().parse_statement(input).unwrap()
    }

    #[test]
    fn test_simple_relationship() {
        let stmt = parse("CUSTOMER ||--o{ ORDER : places");
        match stmt {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "CUSTOMER");
                assert_eq!(rel.to, "ORDER");
                assert_eq!(rel.from_card, Cardinality::ExactlyOne);
                assert_eq!(rel.to_card, Cardinality::ZeroOrMore);
                assert!(rel.identifying);
                assert_eq!(rel.label.as_deref(), Some("places"));
            }
            other => panic!("expected relationship, got {:?}", other),
        }
    }

    #[test]
    fn test_all_glyph_cardinalities() {
        let cases = [
            (
                "A |o--o| B : x",
                Cardinality::ZeroOrOne,
                Cardinality::ZeroOrOne,
            ),
            (
                "A ||--|| B : x",
                Cardinality::ExactlyOne,
                Cardinality::ExactlyOne,
            ),
            (
                "A }o--o{ B : x",
                Cardinality::ZeroOrMore,
                Cardinality::ZeroOrMore,
            ),
            (
                "A }|--|{ B : x",
                Cardinality::OneOrMore,
                Cardinality::OneOrMore,
            ),
            (
                "A |o--|{ B : x",
                Cardinality::ZeroOrOne,
                Cardinality::OneOrMore,
            ),
            (
                "A }|--o| B : x",
                Cardinality::OneOrMore,
                Cardinality::ZeroOrOne,
            ),
        ];
        for (input, left, right) in cases {
            match parse(input) {
                Statement::Relationship(rel) => {
                    assert_eq!(rel.from_card, left, "left card in {}", input);
                    assert_eq!(rel.to_card, right, "right card in {}", input);
                }
                other => panic!("expected relationship for {}, got {:?}", input, other),
            }
        }
    }

    #[test]
    fn test_mirrored_glyph_cardinalities() {
        // mermaid's lexer maps both orientations of each glyph pair to the
        // same token (erDiagram.jison), so either orientation is legal on
        // either side of the relationship.
        let cases = [
            (
                "A o|--|| B : x",
                Cardinality::ZeroOrOne,
                Cardinality::ExactlyOne,
            ),
            (
                "A ||--|o B : x",
                Cardinality::ExactlyOne,
                Cardinality::ZeroOrOne,
            ),
            (
                "A o{--}o B : x",
                Cardinality::ZeroOrMore,
                Cardinality::ZeroOrMore,
            ),
            (
                "A |{--}| B : x",
                Cardinality::OneOrMore,
                Cardinality::OneOrMore,
            ),
            (
                "A o|--o{ B : x",
                Cardinality::ZeroOrOne,
                Cardinality::ZeroOrMore,
            ),
            (
                "A }|--}o B : x",
                Cardinality::OneOrMore,
                Cardinality::ZeroOrMore,
            ),
        ];
        for (input, left, right) in cases {
            match parse(input) {
                Statement::Relationship(rel) => {
                    assert_eq!(rel.from_card, left, "left card in {}", input);
                    assert_eq!(rel.to_card, right, "right card in {}", input);
                }
                other => panic!("expected relationship for {}, got {:?}", input, other),
            }
        }
    }

    #[test]
    fn test_non_identifying() {
        match parse("PERSON }|..|{ CAR : driver") {
            Statement::Relationship(rel) => assert!(!rel.identifying),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_word_aliases() {
        match parse("CAR 1 to zero or more NAMED-DRIVER : allows") {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "CAR");
                assert_eq!(rel.to, "NAMED-DRIVER");
                assert_eq!(rel.from_card, Cardinality::ExactlyOne);
                assert_eq!(rel.to_card, Cardinality::ZeroOrMore);
                assert!(rel.identifying);
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_word_aliases_optionally_to() {
        match parse("PERSON many(0) optionally to 0+ NAMED-DRIVER : is") {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from_card, Cardinality::ZeroOrMore);
                assert_eq!(rel.to_card, Cardinality::ZeroOrMore);
                assert!(!rel.identifying);
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_only_one_to_zero_or_more() {
        match parse("MANUFACTURER only one to zero or more CAR : makes") {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from_card, Cardinality::ExactlyOne);
                assert_eq!(rel.to_card, Cardinality::ZeroOrMore);
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_quoted_label() {
        match parse("PERSON }|..|{ CAR : \"driver\"") {
            Statement::Relationship(rel) => assert_eq!(rel.label.as_deref(), Some("driver")),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_bare_entity() {
        match parse("CUSTOMER") {
            Statement::Entity(e) => {
                assert_eq!(e.name, "CUSTOMER");
                assert!(e.alias.is_none());
                assert!(e.attributes.is_empty());
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_quoted_entity() {
        match parse("\"This ❤ Unicode\"") {
            Statement::Entity(e) => assert_eq!(e.name, "This ❤ Unicode"),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_entity_alias() {
        match parse("p[Person]") {
            Statement::Entity(e) => {
                assert_eq!(e.name, "p");
                assert_eq!(e.alias.as_deref(), Some("Person"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_entity_quoted_alias() {
        match parse("a[\"Customer Account\"]") {
            Statement::Entity(e) => {
                assert_eq!(e.name, "a");
                assert_eq!(e.alias.as_deref(), Some("Customer Account"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_attribute_block() {
        let input = "CUSTOMER {\n    string name\n    string custNumber\n    string sector\n}";
        match parse(input) {
            Statement::Entity(e) => {
                assert_eq!(e.name, "CUSTOMER");
                assert_eq!(e.attributes.len(), 3);
                assert_eq!(e.attributes[0].attr_type, "string");
                assert_eq!(e.attributes[0].name, "name");
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_attribute_keys_and_comments() {
        let input = "PERSON {\n    string driversLicense PK \"The license #\"\n    string(99) firstName \"Only 99 characters are allowed\"\n    string phone UK\n    int age\n}";
        match parse(input) {
            Statement::Entity(e) => {
                assert_eq!(e.attributes.len(), 4);
                assert_eq!(e.attributes[0].keys, vec!["PK"]);
                assert_eq!(e.attributes[0].comment.as_deref(), Some("The license #"));
                assert_eq!(e.attributes[1].attr_type, "string(99)");
                assert_eq!(e.attributes[2].keys, vec!["UK"]);
                assert!(e.attributes[3].keys.is_empty());
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_attribute_multiple_keys() {
        let input = "NAMED-DRIVER {\n    string carRegistrationNumber PK, FK\n}";
        match parse(input) {
            Statement::Entity(e) => {
                assert_eq!(e.attributes[0].keys, vec!["PK", "FK"]);
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_attribute_array_and_generic_types() {
        let input = "CAR {\n    string[] parts\n    type~T~ generic\n    *string starName\n}";
        match parse(input) {
            Statement::Entity(e) => {
                assert_eq!(e.attributes[0].attr_type, "string[]");
                assert_eq!(e.attributes[1].attr_type, "type~T~");
                assert_eq!(e.attributes[2].name, "starName");
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_empty_attribute_block() {
        match parse("CUSTOMER {}") {
            Statement::Entity(e) => assert!(e.attributes.is_empty()),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_direction_statement() {
        assert_eq!(parse("direction LR"), Statement::Direction(ErDirection::LR));
        assert_eq!(parse("direction TB"), Statement::Direction(ErDirection::TB));
        assert_eq!(parse("direction BT"), Statement::Direction(ErDirection::BT));
        assert_eq!(parse("direction RL"), Statement::Direction(ErDirection::RL));
    }

    #[test]
    fn test_style_statements_ignored() {
        assert_eq!(parse("style CUSTOMER fill:#f9f"), Statement::Ignored);
        assert_eq!(parse("classDef bold stroke-width:4px"), Statement::Ignored);
        assert_eq!(parse("class CUSTOMER bold"), Statement::Ignored);
        assert_eq!(parse("title My Diagram"), Statement::Ignored);
        assert_eq!(parse("accTitle: My Title"), Statement::Ignored);
        assert_eq!(parse("accDescr: Some description"), Statement::Ignored);
        assert_eq!(parse("accDescr {\n  multi\n  line\n}"), Statement::Ignored);
    }

    #[test]
    fn test_class_suffix_ignored() {
        match parse("CUSTOMER:::foo ||--o{ ORDER:::bar : places") {
            Statement::Relationship(rel) => {
                assert_eq!(rel.from, "CUSTOMER");
                assert_eq!(rel.to, "ORDER");
                assert_eq!(rel.label.as_deref(), Some("places"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_relationship_without_label() {
        match parse("A ||--o{ B") {
            Statement::Relationship(rel) => assert!(rel.label.is_none()),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn test_parse_body_skips_bad_lines() {
        let body = "A ||--o{ B : has\n???not a statement???!!\nC";
        let statements = ErParser::new()
            .parse_body(body, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(statements.len(), 2);
    }

    #[test]
    fn test_parse_body_full_example() {
        let body = "CUSTOMER ||--o{ ORDER : places\nORDER ||--|{ LINE-ITEM : contains\nCUSTOMER }|..|{ DELIVERY-ADDRESS : uses";
        let statements = ErParser::new()
            .parse_body(body, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(statements.len(), 3);
    }

    #[test]
    fn test_split_chunks_groups_blocks() {
        let body = "CUSTOMER {\n  string name\n}\nORDER";
        let chunks = split_chunks(body);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].contains("string name"));
        assert_eq!(chunks[1], "ORDER");
    }
}
