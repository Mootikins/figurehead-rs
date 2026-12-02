//! Architecture diagram parser using chumsky
//!
//! Parses `architecture-beta` statements: groups, services, junctions and
//! edges. Parsing is line-based: each non-empty line of the preprocessed
//! body is parsed independently so unknown statements can be skipped with
//! a warning (mirroring the leniency of other plugins).

use super::database::{Edge, Group, Junction, Service, Side};
use crate::core::chumsky_utils::inline_whitespace;
use crate::core::{skip, Diagnostics};
use anyhow::Result;
use chumsky::prelude::*;
use tracing::trace;

/// One parsed architecture statement
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Group(Group),
    Service(Service),
    Junction(Junction),
    Edge(Edge),
    /// Terminal-meaningless statements (title, accTitle, accDescr) —
    /// parsed and gracefully ignored.
    Ignored,
}

/// Chumsky-based architecture statement parser
pub struct ArchParser;

impl ArchParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a full (preprocessed) diagram body into statements.
    ///
    /// `body` must no longer contain the `architecture-beta` header,
    /// comments, or frontmatter. Unparseable lines are skipped with a
    /// warning; an error is returned only if nothing at all could be
    /// parsed while input was non-empty.
    pub fn parse_body(&self, body: &str, diagnostics: &mut Diagnostics) -> Result<Vec<Statement>> {
        let chunks = split_chunks(body);
        let mut statements = Vec::new();
        let mut failed: Vec<String> = Vec::new();

        for chunk in &chunks {
            match self.parse_statement(chunk) {
                Ok(stmt) => {
                    trace!(chunk = %chunk, "parsed architecture statement");
                    statements.push(stmt);
                }
                Err(err) => {
                    skip!(
                        diagnostics,
                        None,
                        chunk,
                        format!("skipping unparseable architecture statement: {err}")
                    );
                    failed.push(chunk.clone());
                }
            }
        }

        if statements.is_empty() && !failed.is_empty() {
            anyhow::bail!(
                "no valid architecture statements found; first invalid statement: {:?}",
                failed[0]
            );
        }
        Ok(statements)
    }

    /// Parse a single statement chunk
    pub fn parse_statement(&self, input: &str) -> Result<Statement> {
        let parser = statement_parser()
            .padded_by(inline_whitespace())
            .then_ignore(end());
        parser
            .parse(input.trim())
            .into_result()
            .map_err(|errors| anyhow::anyhow!("parse error in {:?}: {:?}", input, errors))
    }
}

impl Default for ArchParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Split a diagram body into statement chunks. A chunk is normally one
/// line, but multiline `accDescr { ... }` blocks are grouped until braces
/// balance (`{group}` edge modifiers are balanced within a line, so simple
/// brace counting is safe).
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
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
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

// ---------------------------------------------------------------------------
// Parser combinators
// ---------------------------------------------------------------------------

/// Identifier: alphanumerics, underscores, dashes (langium `ID`)
fn ident<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    any()
        .filter(|c: &char| c.is_alphanumeric() || *c == '_' || *c == '-')
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|s: &str| s.to_string())
}

/// Icon reference: `(name)` where name may contain `:` for icon packs
fn icon<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    just('(')
        .ignore_then(none_of(")\n").repeated().at_least(1).to_slice())
        .then_ignore(just(')'))
        .map(|s: &str| s.trim().to_string())
}

/// Title: `[Some Title]`
fn bracket_title<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    just('[')
        .ignore_then(none_of("]\n").repeated().to_slice())
        .then_ignore(just(']'))
        .map(|s: &str| s.trim().to_string())
}

/// Quoted string: `"..."` (used for literal icon text on services)
fn quoted_string<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    just('"')
        .ignore_then(none_of("\"\n").repeated().to_slice())
        .then_ignore(just('"'))
        .map(|s: &str| s.to_string())
}

/// Required inline whitespace after a keyword (prevents `groupX` matching
/// the `group` keyword)
fn kw_ws<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
    one_of(" \t").repeated().at_least(1).ignored()
}

/// Optional trailing `in parent` clause
fn in_clause<'src>() -> impl Parser<'src, &'src str, Option<String>> + Clone {
    inline_whitespace()
        .ignore_then(just("in"))
        .ignore_then(kw_ws())
        .ignore_then(ident())
        .or_not()
}

/// Edge attachment side: `L`, `R`, `T`, or `B`
fn side<'src>() -> impl Parser<'src, &'src str, Side> + Clone {
    choice((
        just('L').to(Side::Left),
        just('R').to(Side::Right),
        just('T').to(Side::Top),
        just('B').to(Side::Bottom),
    ))
}

/// `group id(icon)?[Title]? (in parent)?`
fn group_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    just("group")
        .ignore_then(kw_ws())
        .ignore_then(ident())
        .then(inline_whitespace().ignore_then(icon()).or_not())
        .then(inline_whitespace().ignore_then(bracket_title()).or_not())
        .then(in_clause())
        .map(|(((id, icon), title), parent)| {
            Statement::Group(Group {
                id,
                icon,
                title,
                parent,
            })
        })
}

/// `service id(icon)?[Title]? (in parent)?` — icon may be a quoted string
fn service_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    let icon_part = choice((
        quoted_string().map(|s| (None, Some(s))),
        icon().map(|s| (Some(s), None)),
    ));
    just("service")
        .ignore_then(kw_ws())
        .ignore_then(ident())
        .then(inline_whitespace().ignore_then(icon_part).or_not())
        .then(inline_whitespace().ignore_then(bracket_title()).or_not())
        .then(in_clause())
        .map(|(((id, icon_part), title), parent)| {
            let (icon, icon_text) = icon_part.unwrap_or((None, None));
            Statement::Service(Service {
                id,
                icon,
                icon_text,
                title,
                parent,
            })
        })
}

/// `junction id (in parent)?`
fn junction_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    just("junction")
        .ignore_then(kw_ws())
        .ignore_then(ident())
        .then(in_clause())
        .map(|(id, parent)| Statement::Junction(Junction { id, parent }))
}

/// `lhs{group}?:L <?--?>? R:rhs{group}?` with optional `-[Label]-` title
fn edge_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    let iws = inline_whitespace();
    let group_mod = just("{group}").or_not().map(|o| o.is_some());
    let line = choice((
        just("--").to(None),
        just('-')
            .ignore_then(bracket_title())
            .then_ignore(just('-'))
            .map(Some),
    ));

    ident()
        .then(group_mod)
        .then_ignore(just(':'))
        .then(side())
        .then_ignore(iws.clone())
        .then(just('<').or_not().map(|o| o.is_some()))
        .then(line)
        .then(just('>').or_not().map(|o| o.is_some()))
        .then_ignore(iws.clone())
        .then(side())
        .then_ignore(just(':'))
        .then(ident())
        .then(just("{group}").or_not().map(|o| o.is_some()))
        .map(
            |(
                (
                    ((((((lhs_id, lhs_group), lhs_side), lhs_arrow), title), rhs_arrow), rhs_side),
                    rhs_id,
                ),
                rhs_group,
            )| {
                Statement::Edge(Edge {
                    lhs_id,
                    lhs_side,
                    lhs_group,
                    lhs_arrow,
                    rhs_id,
                    rhs_side,
                    rhs_group,
                    rhs_arrow,
                    title,
                })
            },
        )
}

/// Title / accessibility statements — parsed and ignored
fn ignored_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    let rest_of_input = any().repeated().ignored();
    choice((
        just("accTitle").ignored(),
        just("accDescr").ignored(),
        just("title")
            .then(one_of(" \t").ignored().or(end()))
            .ignored(),
    ))
    .then_ignore(rest_of_input)
    .to(Statement::Ignored)
}

/// A single architecture statement
fn statement_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
    choice((
        group_stmt(),
        service_stmt(),
        junction_stmt(),
        ignored_stmt(),
        edge_stmt(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Statement {
        ArchParser::new().parse_statement(input).unwrap()
    }

    #[test]
    fn test_group_full() {
        let stmt = parse("group public_api(cloud)[Public API]");
        match stmt {
            Statement::Group(g) => {
                assert_eq!(g.id, "public_api");
                assert_eq!(g.icon.as_deref(), Some("cloud"));
                assert_eq!(g.title.as_deref(), Some("Public API"));
                assert_eq!(g.parent, None);
            }
            other => panic!("expected group, got {:?}", other),
        }
    }

    #[test]
    fn test_group_nested() {
        let stmt = parse("group private_api(cloud)[Private API] in public_api");
        match stmt {
            Statement::Group(g) => assert_eq!(g.parent.as_deref(), Some("public_api")),
            other => panic!("expected group, got {:?}", other),
        }
    }

    #[test]
    fn test_service_full() {
        let stmt = parse("service db(database)[My Database] in private_api");
        match stmt {
            Statement::Service(s) => {
                assert_eq!(s.id, "db");
                assert_eq!(s.icon.as_deref(), Some("database"));
                assert_eq!(s.title.as_deref(), Some("My Database"));
                assert_eq!(s.parent.as_deref(), Some("private_api"));
            }
            other => panic!("expected service, got {:?}", other),
        }
    }

    #[test]
    fn test_service_bare() {
        let stmt = parse("service db");
        match stmt {
            Statement::Service(s) => {
                assert_eq!(s.id, "db");
                assert_eq!(s.icon, None);
                assert_eq!(s.title, None);
            }
            other => panic!("expected service, got {:?}", other),
        }
    }

    #[test]
    fn test_service_icon_pack() {
        let stmt = parse("service disk1(logos:aws-glacier)[Storage] in api");
        match stmt {
            Statement::Service(s) => assert_eq!(s.icon.as_deref(), Some("logos:aws-glacier")),
            other => panic!("expected service, got {:?}", other),
        }
    }

    #[test]
    fn test_service_icon_text() {
        let stmt = parse("service db \"D\" [Database]");
        match stmt {
            Statement::Service(s) => {
                assert_eq!(s.icon_text.as_deref(), Some("D"));
                assert_eq!(s.title.as_deref(), Some("Database"));
            }
            other => panic!("expected service, got {:?}", other),
        }
    }

    #[test]
    fn test_junction() {
        let stmt = parse("junction junctionCenter");
        match stmt {
            Statement::Junction(j) => {
                assert_eq!(j.id, "junctionCenter");
                assert_eq!(j.parent, None);
            }
            other => panic!("expected junction, got {:?}", other),
        }
    }

    #[test]
    fn test_junction_in_group() {
        let stmt = parse("junction j1 in api");
        match stmt {
            Statement::Junction(j) => assert_eq!(j.parent.as_deref(), Some("api")),
            other => panic!("expected junction, got {:?}", other),
        }
    }

    #[test]
    fn test_edge_plain() {
        let stmt = parse("db:L -- R:server");
        match stmt {
            Statement::Edge(e) => {
                assert_eq!(e.lhs_id, "db");
                assert_eq!(e.lhs_side, Side::Left);
                assert_eq!(e.rhs_side, Side::Right);
                assert_eq!(e.rhs_id, "server");
                assert!(!e.lhs_arrow && !e.rhs_arrow);
                assert!(!e.lhs_group && !e.rhs_group);
            }
            other => panic!("expected edge, got {:?}", other),
        }
    }

    #[test]
    fn test_edge_arrow_right() {
        let stmt = parse("subnet:R --> L:gateway");
        match stmt {
            Statement::Edge(e) => {
                assert!(!e.lhs_arrow);
                assert!(e.rhs_arrow);
            }
            other => panic!("expected edge, got {:?}", other),
        }
    }

    #[test]
    fn test_edge_arrow_both() {
        let stmt = parse("a:R <--> L:b");
        match stmt {
            Statement::Edge(e) => {
                assert!(e.lhs_arrow);
                assert!(e.rhs_arrow);
            }
            other => panic!("expected edge, got {:?}", other),
        }
    }

    #[test]
    fn test_edge_group_modifier() {
        let stmt = parse("server{group}:B --> T:subnet{group}");
        match stmt {
            Statement::Edge(e) => {
                assert!(e.lhs_group);
                assert!(e.rhs_group);
                assert_eq!(e.lhs_side, Side::Bottom);
                assert_eq!(e.rhs_side, Side::Top);
            }
            other => panic!("expected edge, got {:?}", other),
        }
    }

    #[test]
    fn test_edge_title() {
        let stmt = parse("db:R -[Queries]- L:server");
        match stmt {
            Statement::Edge(e) => assert_eq!(e.title.as_deref(), Some("Queries")),
            other => panic!("expected edge, got {:?}", other),
        }
    }

    #[test]
    fn test_edge_no_spaces() {
        let stmt = parse("db:L--R:server");
        assert!(matches!(stmt, Statement::Edge(_)));
    }

    #[test]
    fn test_ignored_statements() {
        assert_eq!(parse("title My Diagram"), Statement::Ignored);
        assert_eq!(parse("accTitle: Accessibility Title"), Statement::Ignored);
        assert_eq!(parse("accDescr: Some description"), Statement::Ignored);
        assert_eq!(parse("accDescr {\n  multiline\n}"), Statement::Ignored);
    }

    #[test]
    fn test_parse_body_skips_garbage() {
        let stmts = ArchParser::new()
            .parse_body(
                "service a\n???not a statement???\nservice b\n",
                &mut Diagnostics::default(),
            )
            .unwrap();
        assert_eq!(stmts.len(), 2);
    }

    #[test]
    fn test_parse_body_all_garbage_fails() {
        assert!(ArchParser::new()
            .parse_body("???\n!!!\n", &mut Diagnostics::default())
            .is_err());
    }

    #[test]
    fn test_parse_body_doc_example() {
        let body = "\
group api(cloud)[API]

service db(database)[Database] in api
service disk1(disk)[Storage] in api
service disk2(disk)[Storage] in api
service server(server)[Server] in api

db:L -- R:server
disk1:T -- B:server
disk2:T -- B:db
";
        let stmts = ArchParser::new()
            .parse_body(body, &mut Diagnostics::default())
            .unwrap();
        assert_eq!(stmts.len(), 8);
    }

    #[test]
    fn test_split_chunks_multiline_accdescr() {
        let chunks = split_chunks("accDescr {\n line one\n line two\n}\nservice a\n");
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].contains("line two"));
        assert_eq!(chunks[1], "service a");
    }
}
