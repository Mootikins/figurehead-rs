//! Requirement diagram parser using chumsky
//!
//! Parses mermaid `requirementDiagram` markup into statements. Styling
//! statements (`style`, `classDef`, `class`, `:::`), accessibility
//! statements (`accTitle`, `accDescr`) and `title` are parsed and ignored
//! since they are meaningless in a terminal.

use super::database::{
    Direction, Element, Relationship, RelationshipKind, Requirement, RequirementKind, RiskLevel,
    VerifyMethod,
};
use crate::core::chumsky_utils::{inline_whitespace, optional_whitespace};
use anyhow::Result;
use chumsky::prelude::*;
use chumsky::text::ident;

/// A parsed top-level statement
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Requirement(Requirement),
    Element(Element),
    Relationship(Relationship),
    Direction(Direction),
    /// Styling/accessibility statement: parsed for tolerance, not rendered
    Ignored,
}

/// Chumsky-based requirement diagram parser
pub struct RequirementParser;

impl RequirementParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a complete requirement diagram into statements
    pub fn parse_diagram(&self, input: &str) -> Result<Vec<Statement>> {
        let cleaned = preprocess(input);
        let result = Self::diagram_parser()
            .parse(cleaned.as_str())
            .into_result()
            .map_err(|errors| {
                let first = errors
                    .first()
                    .map(|e| format!("{e:?}"))
                    .unwrap_or_else(|| "unknown error".to_string());
                anyhow::anyhow!("requirement diagram parse error: {first}")
            });
        result
    }

    /// Case-insensitive keyword matcher (matches a full identifier)
    fn kw<'src>(word: &'static str) -> impl Parser<'src, &'src str, ()> + Clone {
        ident()
            .filter(move |s: &&str| s.eq_ignore_ascii_case(word))
            .ignored()
    }

    /// Quoted string: `"..."` (quotes stripped, contents kept verbatim)
    fn quoted<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        just('"')
            .ignore_then(none_of('"').repeated().to_slice())
            .then_ignore(just('"'))
            .map(|s: &str| s.to_string())
    }

    /// Unquoted name: starts with a word character, stops at structural
    /// characters (mirrors the mermaid lexer's `unqString` rule)
    fn unquoted_name<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        any()
            .filter(|c: &char| c.is_alphanumeric() || *c == '_')
            .then(none_of(":,\r\n{}<>=-").repeated())
            .to_slice()
            .map(|s: &str| s.trim().to_string())
    }

    /// Node name: quoted or unquoted
    fn name<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        Self::quoted().or(Self::unquoted_name())
    }

    /// `:::class1,class2` suffix — parsed and ignored
    fn class_suffix<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
        just(":::")
            .ignore_then(none_of(" \t\r\n{").repeated())
            .ignored()
    }

    /// Field value: quoted string or the rest of the line
    fn field_value<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        Self::quoted().or(none_of("\r\n}")
            .repeated()
            .to_slice()
            .map(|s: &str| s.trim().to_string()))
    }

    /// One `key: value` line inside a body block (key lowercased)
    fn field<'src>() -> impl Parser<'src, &'src str, (String, String)> + Clone {
        ident()
            .map(|s: &str| s.to_ascii_lowercase())
            .then_ignore(inline_whitespace())
            .then_ignore(just(':'))
            .then_ignore(inline_whitespace())
            .then(Self::field_value())
    }

    /// `{ key: value ... }` body block
    fn body<'src>() -> impl Parser<'src, &'src str, Vec<(String, String)>> + Clone {
        just('{')
            .ignore_then(optional_whitespace())
            .ignore_then(
                Self::field()
                    .then_ignore(optional_whitespace())
                    .repeated()
                    .collect::<Vec<_>>(),
            )
            .then_ignore(just('}'))
    }

    /// Requirement definition: `<type> name[:::classes] { fields }`
    fn requirement_def<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        let kind = ident()
            .map(RequirementKind::from_keyword)
            .filter(Option::is_some)
            .map(Option::unwrap);

        kind.then_ignore(inline_whitespace())
            .then(Self::name())
            .then_ignore(Self::class_suffix().or_not())
            .then_ignore(optional_whitespace())
            .then(Self::body())
            .map(|((kind, name), fields)| {
                let mut req = Requirement::new(name, kind);
                for (key, value) in fields {
                    match key.as_str() {
                        "id" => req.req_id = Some(value),
                        "text" => req.text = Some(value),
                        "risk" => req.risk = RiskLevel::from_keyword(&value),
                        "verifymethod" => req.verify_method = VerifyMethod::from_keyword(&value),
                        _ => {} // tolerate unknown keys
                    }
                }
                Statement::Requirement(req)
            })
    }

    /// Element definition: `element name[:::classes] { fields }`
    fn element_def<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        Self::kw("element")
            .then_ignore(inline_whitespace())
            .ignore_then(Self::name())
            .then_ignore(Self::class_suffix().or_not())
            .then_ignore(optional_whitespace())
            .then(Self::body())
            .map(|(name, fields)| {
                let mut element = Element::new(name);
                for (key, value) in fields {
                    match key.as_str() {
                        "type" => element.element_type = Some(value),
                        "docref" => element.doc_ref = Some(value),
                        _ => {} // tolerate unknown keys
                    }
                }
                Statement::Element(element)
            })
    }

    /// `direction TB|BT|LR|RL`
    fn direction_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        Self::kw("direction")
            .then_ignore(inline_whitespace())
            .ignore_then(
                ident()
                    .map(Direction::from_keyword)
                    .filter(Option::is_some)
                    .map(Option::unwrap),
            )
            .map(Statement::Direction)
    }

    /// Relationship: `a - kind -> b` or `b <- kind - a`
    fn relationship_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        let rel_kind = ident()
            .map(RelationshipKind::from_keyword)
            .filter(Option::is_some)
            .map(Option::unwrap);

        let forward = Self::name()
            .then_ignore(just('-'))
            .then_ignore(inline_whitespace())
            .then(rel_kind)
            .then_ignore(inline_whitespace())
            .then_ignore(just("->"))
            .then_ignore(inline_whitespace())
            .then(Self::name())
            .map(|((source, kind), target)| {
                Statement::Relationship(Relationship {
                    source,
                    target,
                    kind,
                })
            });

        let backward = Self::name()
            .then_ignore(just("<-"))
            .then_ignore(inline_whitespace())
            .then(rel_kind)
            .then_ignore(inline_whitespace())
            .then_ignore(just('-'))
            .then_ignore(inline_whitespace())
            .then(Self::name())
            .map(|((target, kind), source)| {
                Statement::Relationship(Relationship {
                    source,
                    target,
                    kind,
                })
            });

        forward.or(backward)
    }

    /// Consume the rest of the line (for parse-and-ignore statements)
    fn rest_of_line<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
        none_of("\r\n").repeated().ignored()
    }

    /// Statements that are tolerated but not rendered
    fn ignored_stmt<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        // classDef / class / style / title: consume rest of line
        let keyword_line = choice((
            Self::kw("classDef"),
            Self::kw("class"),
            Self::kw("style"),
            Self::kw("title"),
        ))
        .then_ignore(Self::rest_of_line());

        // accDescr { multiline }
        let acc_multiline = Self::kw("accDescr")
            .then_ignore(optional_whitespace())
            .then_ignore(just('{'))
            .then_ignore(none_of('}').repeated())
            .then_ignore(just('}'));

        // accTitle: ... / accDescr: ...
        let acc_line = Self::kw("accTitle")
            .or(Self::kw("accDescr"))
            .then_ignore(inline_whitespace())
            .then_ignore(just(':'))
            .then_ignore(Self::rest_of_line());

        // shorthand class assignment: `name:::classes`
        let shorthand = Self::name().then_ignore(Self::class_suffix()).ignored();

        choice((acc_multiline, acc_line, keyword_line, shorthand)).to(Statement::Ignored)
    }

    fn statement_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        choice((
            Self::direction_stmt(),
            Self::requirement_def(),
            Self::element_def(),
            Self::relationship_stmt(),
            Self::ignored_stmt(),
        ))
    }

    fn diagram_parser<'src>() -> impl Parser<'src, &'src str, Vec<Statement>> {
        optional_whitespace()
            .ignore_then(Self::kw("requirementDiagram").or_not())
            .ignore_then(optional_whitespace())
            .ignore_then(
                Self::statement_parser()
                    .then_ignore(optional_whitespace())
                    .repeated()
                    .collect::<Vec<_>>(),
            )
            .then_ignore(end())
    }
}

impl Default for RequirementParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Strip YAML frontmatter, comment lines and carriage returns.
///
/// A central preprocessor normally handles these, but the plugin must
/// tolerate them if it sees raw input.
fn preprocess(input: &str) -> String {
    let mut lines: Vec<&str> = input.lines().collect();

    // Strip YAML frontmatter block delimited by `---` lines at the top
    let first_content = lines
        .iter()
        .position(|l| !l.trim().is_empty())
        .unwrap_or(lines.len());
    if lines.get(first_content).map(|l| l.trim()) == Some("---") {
        if let Some(close) = lines
            .iter()
            .skip(first_content + 1)
            .position(|l| l.trim() == "---")
        {
            lines.drain(first_content..=first_content + 1 + close);
        }
    }

    lines
        .iter()
        .map(|l| l.trim_end())
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("%%") && !t.starts_with('#')
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Vec<Statement> {
        RequirementParser::new().parse_diagram(input).unwrap()
    }

    #[test]
    fn test_minimal_doc_example() {
        let input = "requirementDiagram\n\nrequirement test_req {\nid: 1\ntext: the test text.\nrisk: high\nverifymethod: test\n}\n\nelement test_entity {\ntype: simulation\n}\n\ntest_entity - satisfies -> test_req\n";
        let statements = parse(input);
        assert_eq!(statements.len(), 3);

        match &statements[0] {
            Statement::Requirement(r) => {
                assert_eq!(r.name, "test_req");
                assert_eq!(r.kind, RequirementKind::Requirement);
                assert_eq!(r.req_id.as_deref(), Some("1"));
                assert_eq!(r.text.as_deref(), Some("the test text."));
                assert_eq!(r.risk, Some(RiskLevel::High));
                assert_eq!(r.verify_method, Some(VerifyMethod::Test));
            }
            other => panic!("expected requirement, got {other:?}"),
        }

        match &statements[1] {
            Statement::Element(e) => {
                assert_eq!(e.name, "test_entity");
                assert_eq!(e.element_type.as_deref(), Some("simulation"));
                assert_eq!(e.doc_ref, None);
            }
            other => panic!("expected element, got {other:?}"),
        }

        match &statements[2] {
            Statement::Relationship(rel) => {
                assert_eq!(rel.source, "test_entity");
                assert_eq!(rel.target, "test_req");
                assert_eq!(rel.kind, RelationshipKind::Satisfies);
            }
            other => panic!("expected relationship, got {other:?}"),
        }
    }

    #[test]
    fn test_all_requirement_types() {
        for (kw, kind) in [
            ("requirement", RequirementKind::Requirement),
            (
                "functionalRequirement",
                RequirementKind::FunctionalRequirement,
            ),
            (
                "interfaceRequirement",
                RequirementKind::InterfaceRequirement,
            ),
            (
                "performanceRequirement",
                RequirementKind::PerformanceRequirement,
            ),
            ("physicalRequirement", RequirementKind::PhysicalRequirement),
            ("designConstraint", RequirementKind::DesignConstraint),
        ] {
            let input = format!("requirementDiagram\n{kw} r1 {{\nid: 1\n}}\n");
            let statements = parse(&input);
            match &statements[0] {
                Statement::Requirement(r) => assert_eq!(r.kind, kind),
                other => panic!("expected requirement, got {other:?}"),
            }
        }
    }

    #[test]
    fn test_backward_relationship() {
        let statements = parse("requirementDiagram\ntest_req <- copies - test_entity2\n");
        match &statements[0] {
            Statement::Relationship(rel) => {
                assert_eq!(rel.source, "test_entity2");
                assert_eq!(rel.target, "test_req");
                assert_eq!(rel.kind, RelationshipKind::Copies);
            }
            other => panic!("expected relationship, got {other:?}"),
        }
    }

    #[test]
    fn test_quoted_names_and_values() {
        let input = "requirementDiagram\n\nrequirement \"__test_req__\" {\n    id: 1\n    text: \"*italicized text* **bold text**\"\n    risk: high\n    verifymethod: test\n}\n";
        let statements = parse(input);
        match &statements[0] {
            Statement::Requirement(r) => {
                assert_eq!(r.name, "__test_req__");
                assert_eq!(r.text.as_deref(), Some("*italicized text* **bold text**"));
            }
            other => panic!("expected requirement, got {other:?}"),
        }
    }

    #[test]
    fn test_direction_statement() {
        let statements = parse("requirementDiagram\ndirection LR\n");
        assert_eq!(statements[0], Statement::Direction(Direction::LeftRight));
    }

    #[test]
    fn test_case_insensitive_keys() {
        let input =
            "requirementDiagram\nrequirement r {\nID: 4\nTEXT: t\nRisk: Low\nverifyMethod: Analysis\n}\nelement e {\ntype: doc\ndocRef: reqs/e\n}\n";
        let statements = parse(input);
        match &statements[0] {
            Statement::Requirement(r) => {
                assert_eq!(r.req_id.as_deref(), Some("4"));
                assert_eq!(r.risk, Some(RiskLevel::Low));
                assert_eq!(r.verify_method, Some(VerifyMethod::Analysis));
            }
            other => panic!("expected requirement, got {other:?}"),
        }
        match &statements[1] {
            Statement::Element(e) => {
                assert_eq!(e.doc_ref.as_deref(), Some("reqs/e"));
            }
            other => panic!("expected element, got {other:?}"),
        }
    }

    #[test]
    fn test_style_classdef_class_ignored() {
        let input = "requirementDiagram\nrequirement r {\nid: 1\n}\nelement e {\ntype: simulation\n}\nstyle r fill:#ffa,stroke:#000, color: green\nclassDef important fill:#f96,stroke:#333,stroke-width:4px\nclass r,e important\n";
        let statements = parse(input);
        assert_eq!(statements.len(), 5);
        assert_eq!(statements[2], Statement::Ignored);
        assert_eq!(statements[3], Statement::Ignored);
        assert_eq!(statements[4], Statement::Ignored);
    }

    #[test]
    fn test_shorthand_class_assignment() {
        let input = "requirementDiagram\nrequirement r:::important {\nid: 1\n}\nelement test_elem {\n}\ntest_elem:::myClass\n";
        let statements = parse(input);
        assert_eq!(statements.len(), 3);
        match &statements[0] {
            Statement::Requirement(r) => assert_eq!(r.name, "r"),
            other => panic!("expected requirement, got {other:?}"),
        }
        assert_eq!(statements[2], Statement::Ignored);
    }

    #[test]
    fn test_empty_element_body() {
        let statements = parse("requirementDiagram\nelement test_elem {\n}\n");
        match &statements[0] {
            Statement::Element(e) => {
                assert_eq!(e.name, "test_elem");
                assert_eq!(e.element_type, None);
            }
            other => panic!("expected element, got {other:?}"),
        }
    }

    #[test]
    fn test_comments_blank_lines_crlf_indent() {
        let input = "%% top comment\r\n\r\n  requirementDiagram\r\n  %% another comment\r\n  requirement r {\r\n    id: 1\r\n  }\r\n";
        let statements = parse(input);
        assert_eq!(statements.len(), 1);
    }

    #[test]
    fn test_frontmatter_tolerated() {
        let input = "---\ntitle: My Requirements\nconfig:\n  theme: dark\n---\nrequirementDiagram\nrequirement r {\nid: 1\n}\n";
        let statements = parse(input);
        assert_eq!(statements.len(), 1);
    }

    #[test]
    fn test_acc_title_and_descr_ignored() {
        let input = "requirementDiagram\naccTitle: Big Diagram\naccDescr: A description\naccDescr {\nmultiline\ndescription\n}\nrequirement r {\nid: 1\n}\n";
        let statements = parse(input);
        assert_eq!(statements.len(), 4);
        assert!(matches!(statements[3], Statement::Requirement(_)));
    }

    #[test]
    fn test_missing_header_still_parses() {
        // Detector may fire on bare `requirement`; parser tolerates a
        // missing requirementDiagram header.
        let statements = parse("requirement r {\nid: 1\n}\n");
        assert_eq!(statements.len(), 1);
    }

    #[test]
    fn test_invalid_input_errors() {
        let result = RequirementParser::new().parse_diagram("requirementDiagram\n<<<garbage>>>\n");
        assert!(result.is_err());
    }

    #[test]
    fn test_relationship_spacing_variants() {
        for input in [
            "requirementDiagram\na - contains -> b\n",
            "requirementDiagram\na-contains->b\n",
            "requirementDiagram\na -  contains  ->  b\n",
        ] {
            let statements = parse(input);
            match &statements[0] {
                Statement::Relationship(rel) => {
                    assert_eq!(rel.source, "a");
                    assert_eq!(rel.target, "b");
                    assert_eq!(rel.kind, RelationshipKind::Contains);
                }
                other => panic!("expected relationship, got {other:?}"),
            }
        }
    }
}
