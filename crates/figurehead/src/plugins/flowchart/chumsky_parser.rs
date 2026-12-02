//! Flowchart parser using chumsky
//!
//! Parses individual Mermaid.js flowchart statements into AST structures.

use super::whitespace::optional_whitespace;
use crate::core::{Direction, EdgeType, NodeShape, StyleDefinition};
use anyhow::Result;
use chumsky::prelude::*;

/// Keywords that cannot be used as bare node identifiers
const KEYWORDS: [&str; 10] = [
    "end",
    "subgraph",
    "direction",
    "classDef",
    "class",
    "style",
    "linkStyle",
    "click",
    "graph",
    "flowchart",
];

fn is_keyword(id: &str) -> bool {
    // Only lowercase `end` is reserved (mermaid parity: `End` is a valid id)
    KEYWORDS.contains(&id)
}

/// Map a mermaid v11.3+ `@{ shape: ... }` shape name (or alias) onto the
/// nearest ASCII-renderable [`NodeShape`].
pub fn shape_from_name(name: &str) -> Option<NodeShape> {
    let name = name.trim().to_lowercase();
    let shape = match name.as_str() {
        // Exact matches
        "rect" | "proc" | "process" | "rectangle" => NodeShape::Rectangle,
        "rounded" | "event" => NodeShape::RoundedRect,
        "stadium" | "terminal" | "pill" => NodeShape::Stadium,
        "fr-rect" | "subprocess" | "subproc" | "framed-rectangle" | "subroutine" => {
            NodeShape::Subroutine
        }
        "cyl" | "db" | "database" | "cylinder" => NodeShape::Cylinder,
        "circle" | "circ" => NodeShape::Circle,
        "diam" | "decision" | "diamond" | "question" => NodeShape::Diamond,
        "hex" | "hexagon" | "prepare" => NodeShape::Hexagon,
        "lean-r" | "lean-right" | "in-out" => NodeShape::Parallelogram,
        "lean-l" | "lean-left" | "out-in" => NodeShape::ParallelogramAlt,
        "trap-b" | "priority" | "trapezoid-bottom" | "trapezoid" => NodeShape::Trapezoid,
        "trap-t" | "manual" | "trapezoid-top" | "inv-trapezoid" => NodeShape::TrapezoidAlt,
        "dbl-circ" | "double-circle" => NodeShape::DoubleCircle,
        "odd" => NodeShape::Asymmetric,
        // Approximations: circle-like
        "sm-circ" | "start" | "small-circle" | "fr-circ" | "stop" | "framed-circle" | "f-circ"
        | "junction" | "filled-circle" | "cross-circ" | "summary" | "crossed-circle"
        | "hourglass" | "collate" | "cloud" | "bang" => NodeShape::Circle,
        // Approximations: cylinder-like
        "h-cyl" | "das" | "horizontal-cylinder" | "lin-cyl" | "disk" | "lined-cylinder" => {
            NodeShape::Cylinder
        }
        // Approximations: rectangle-like
        "text"
        | "notch-rect"
        | "card"
        | "notched-rectangle"
        | "lin-rect"
        | "lined-rectangle"
        | "lined-process"
        | "lin-proc"
        | "shaded-process"
        | "doc"
        | "document"
        | "delay"
        | "half-rounded-rectangle"
        | "curv-trap"
        | "curved-trapezoid"
        | "display"
        | "div-rect"
        | "div-proc"
        | "divided-rectangle"
        | "divided-process"
        | "win-pane"
        | "internal-storage"
        | "window-pane"
        | "notch-pent"
        | "loop-limit"
        | "notched-pentagon"
        | "sl-rect"
        | "manual-input"
        | "sloped-rectangle"
        | "docs"
        | "documents"
        | "st-doc"
        | "stacked-document"
        | "st-rect"
        | "procs"
        | "processes"
        | "stacked-rectangle"
        | "bow-rect"
        | "stored-data"
        | "bow-tie-rectangle"
        | "tag-doc"
        | "tagged-document"
        | "tag-rect"
        | "tagged-rectangle"
        | "tag-proc"
        | "tagged-process"
        | "flag"
        | "paper-tape"
        | "lin-doc"
        | "lined-document"
        | "brace"
        | "comment"
        | "brace-l"
        | "brace-r"
        | "braces"
        | "bolt"
        | "com-link"
        | "lightning-bolt"
        | "fork"
        | "join" => NodeShape::Rectangle,
        // Approximations: triangle-ish -> diamond family
        "tri" | "extract" | "triangle" | "flip-tri" | "manual-file" | "flipped-triangle" => {
            NodeShape::Diamond
        }
        _ => return None,
    };
    Some(shape)
}

/// Parsed `@{ ... }` metadata attached to a node or edge id
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NodeMetadata {
    pub shape: Option<NodeShape>,
    pub label: Option<String>,
    /// True when the metadata looks like edge properties (animate/curve),
    /// meaning the statement should be ignored rather than creating a node.
    pub edge_properties: bool,
}

/// Chumsky-based flowchart parser
pub struct ChumskyFlowchartParser;

impl ChumskyFlowchartParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a single statement
    pub fn parse_statement(&self, input: &str) -> Result<Statement> {
        let parser = optional_whitespace()
            .ignore_then(Self::statement_parser())
            .then_ignore(optional_whitespace())
            .then_ignore(end());

        parser
            .parse(input)
            .into_result()
            .map_err(|errors| anyhow::anyhow!("Parse errors: {:?}", errors))
    }

    /// Parse a graph declaration header (e.g., "graph TD" or "flowchart LR")
    pub fn parse_header(&self, input: &str) -> Option<Direction> {
        let trimmed = input.trim();

        // Handle semicolon-separated input like "graph LR; A-->B"
        let header_part = trimmed.split(';').next().unwrap_or(trimmed).trim();

        // Try to match "graph <dir>" or "flowchart <dir>"
        let parts: Vec<&str> = header_part.split_whitespace().collect();
        if parts.len() >= 2 {
            let keyword = parts[0].to_lowercase();
            if keyword == "graph" || keyword == "flowchart" || keyword == "flowchart-elk" {
                return Self::parse_direction_token(parts[1]);
            }
        }

        // Default to TopDown if just "graph" or "flowchart"
        if header_part.eq_ignore_ascii_case("graph")
            || header_part.eq_ignore_ascii_case("flowchart")
            || header_part.eq_ignore_ascii_case("flowchart-elk")
        {
            return Some(Direction::TopDown);
        }

        None
    }

    /// Parse a direction token, including legacy single-char tokens
    pub fn parse_direction_token(token: &str) -> Option<Direction> {
        if let Ok(dir) = token.parse() {
            return Some(dir);
        }
        // Legacy jison direction tokens
        match token {
            "<" => Some(Direction::RightLeft),
            ">" => Some(Direction::LeftRight),
            "^" => Some(Direction::BottomUp),
            "v" => Some(Direction::TopDown),
            "BR" => Some(Direction::LeftRight),
            _ => None,
        }
    }

    fn statement_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        recursive(|statements| {
            // Style directives should be tried first (they have distinctive keywords)
            Self::classdef_parser()
                .or(Self::style_parser())
                .or(Self::linkstyle_parser())
                .or(Self::class_parser())
                .or(Self::direction_parser())
                .or(Self::ignored_parser())
                .or(Self::subgraph_parser(statements.clone()))
                .or(Self::edge_parser().map(|edges| {
                    if edges.len() == 1 {
                        Statement::Edge(edges.into_iter().next().unwrap())
                    } else {
                        Statement::Edges(edges)
                    }
                }))
                .or(Self::node_parser().map(Statement::Node))
        })
    }

    /// Parse a mermaid NODE_STRING identifier.
    ///
    /// Unlike Rust identifiers these may start with digits and may contain
    /// `-`, `.` and `/` as long as the char after is a word character
    /// (which keeps edge connectors like `-->` and `-.-` unambiguous).
    fn node_string<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        let word_char = any().filter(|c: &char| c.is_alphanumeric() || *c == '_');

        let special = one_of("-./")
            .then_ignore(
                any()
                    .filter(|c: &char| c.is_alphanumeric() || *c == '_')
                    .rewind(),
            )
            .then(word_char)
            .map(|(a, b): (char, char)| {
                let mut s = String::new();
                s.push(a);
                s.push(b);
                s
            });

        word_char
            .map(|c: char| c.to_string())
            .then(
                word_char
                    .map(|c: char| c.to_string())
                    .or(special)
                    .repeated()
                    .collect::<Vec<String>>(),
            )
            .map(|(first, rest)| {
                let mut id = first;
                for part in rest {
                    id.push_str(&part);
                }
                id
            })
            .filter(|id: &String| !is_keyword(id))
            .labelled("node identifier")
    }

    /// A quoted string: `"any text (with) special chars"`
    fn quoted_string<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        just('"')
            .ignore_then(none_of('"').repeated().collect::<String>())
            .then_ignore(just('"'))
    }

    /// Inline (non-newline) whitespace, at least one char.
    /// Used after statement keywords to enforce a word boundary.
    fn keyword_gap<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
        one_of(" \t").repeated().at_least(1).ignored()
    }

    /// Parse `classDef name1,name2 fill:#f9f,stroke:#333`
    fn classdef_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        just("classDef")
            .then(Self::keyword_gap())
            .ignore_then(Self::id_list_parser())
            .then_ignore(optional_whitespace())
            .then(Self::style_string_parser())
            .map(|(names, style_str)| {
                Statement::ClassDef(names, StyleDefinition::parse(&style_str))
            })
    }

    /// Parse `style nodeId1,nodeId2 fill:#f9f,stroke:#333`
    fn style_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        just("style")
            .then(Self::keyword_gap())
            .ignore_then(Self::id_list_parser())
            .then_ignore(optional_whitespace())
            .then(Self::style_string_parser())
            .map(|(node_ids, style_str)| {
                Statement::Style(node_ids, StyleDefinition::parse(&style_str))
            })
    }

    /// Parse `class nodeId1,nodeId2 className`
    fn class_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        just("class")
            .then(Self::keyword_gap())
            .ignore_then(Self::id_list_parser())
            .then_ignore(optional_whitespace())
            .then(Self::raw_ident())
            .map(|(node_ids, class_name)| Statement::Class(node_ids, class_name))
    }

    /// Parse `linkStyle 0,1,2 stroke:#ff3` or `linkStyle default stroke:red`
    fn linkstyle_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        let indexed = Self::index_list_parser()
            .then_ignore(optional_whitespace())
            .then(Self::style_string_parser())
            .map(|(indices, style_str)| {
                Statement::LinkStyle(indices, StyleDefinition::parse(&style_str))
            });

        let default = just("default")
            .then(optional_whitespace())
            .ignore_then(Self::style_string_parser())
            .map(|style_str| Statement::LinkStyleDefault(StyleDefinition::parse(&style_str)));

        just("linkStyle")
            .then(Self::keyword_gap())
            .ignore_then(default.or(indexed))
    }

    /// Parse `direction TB` (used inside subgraphs)
    fn direction_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        just("direction")
            .then(Self::keyword_gap())
            .ignore_then(
                none_of(" \t\n\r;")
                    .repeated()
                    .at_least(1)
                    .collect::<String>(),
            )
            .map(|token| Self::parse_direction_token(&token))
            .filter(Option::is_some)
            .map(|dir| Statement::Direction(dir.unwrap()))
    }

    /// Statements that are meaningless in a terminal and are parsed-and-ignored:
    /// `click ...`, `accTitle: ...`, `accDescr: ...`
    fn ignored_parser<'src>() -> impl Parser<'src, &'src str, Statement> + Clone {
        let rest_of_line = none_of("\n\r").repeated().ignored();
        // A quoted tooltip can continue on the next lines.
        let quoted = just('"').then(none_of('"').repeated()).then(just('"'));
        let rest_of_statement = quoted.ignored().or(none_of("\n\r").ignored()).repeated();

        let click = just("click")
            .then(one_of(" \t"))
            .then(rest_of_statement)
            .ignored();
        let acc_title = just("accTitle").then(rest_of_line).ignored();
        let acc_descr = just("accDescr").then(rest_of_line).ignored();

        click
            .or(acc_title)
            .or(acc_descr)
            .map(|_| Statement::Ignored)
    }

    /// A plain identifier (letters/digits/underscore/dash), used for class names
    fn raw_ident<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        any()
            .filter(|c: &char| c.is_alphanumeric() || *c == '_' || *c == '-')
            .repeated()
            .at_least(1)
            .collect::<String>()
    }

    /// Parse a comma-separated list of identifiers: `A,B,C`
    fn id_list_parser<'src>() -> impl Parser<'src, &'src str, Vec<String>> + Clone {
        Self::raw_ident()
            .separated_by(just(',').padded_by(optional_whitespace()))
            .at_least(1)
            .collect()
    }

    /// Parse a comma-separated list of indices: `0,1,2`
    fn index_list_parser<'src>() -> impl Parser<'src, &'src str, Vec<usize>> + Clone {
        // Parse digits as string then convert
        one_of('0'..='9')
            .repeated()
            .at_least(1)
            .collect::<String>()
            .map(|s| s.parse::<usize>().unwrap_or(0))
            .separated_by(just(',').padded_by(optional_whitespace()))
            .at_least(1)
            .collect()
    }

    /// Parse a style string: `fill:#f9f,stroke:#333,stroke-width:4px`
    fn style_string_parser<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        // Match everything except newlines and semicolons (statement separators)
        none_of("\n\r;")
            .repeated()
            .at_least(1)
            .collect::<String>()
            .map(|s| s.trim().to_string())
    }

    /// Parse `:::className` suffix for inline class application
    fn class_suffix_parser<'src>() -> impl Parser<'src, &'src str, String> + Clone {
        just(":::").ignore_then(Self::raw_ident())
    }

    /// Parse `@{ shape: rounded, label: "text" }` metadata
    fn metadata_parser<'src>() -> impl Parser<'src, &'src str, NodeMetadata> + Clone {
        let key = any()
            .filter(|c: &char| c.is_alphanumeric() || *c == '-' || *c == '_')
            .repeated()
            .at_least(1)
            .collect::<String>();

        let value = Self::quoted_string().or(none_of(",}\"\n\r")
            .repeated()
            .at_least(1)
            .collect::<String>()
            .map(|s| s.trim().to_string()));

        let pair = key
            .then_ignore(just(':').padded_by(optional_whitespace()))
            .then(value);

        just("@{")
            .ignore_then(optional_whitespace())
            .ignore_then(
                pair.separated_by(just(',').padded_by(optional_whitespace()))
                    .allow_trailing()
                    .collect::<Vec<(String, String)>>(),
            )
            .then_ignore(optional_whitespace())
            .then_ignore(just('}'))
            .map(|pairs| {
                let mut meta = NodeMetadata::default();
                let mut has_edge_keys = false;
                for (key, value) in pairs {
                    match key.as_str() {
                        "shape" => meta.shape = shape_from_name(&value),
                        "label" => meta.label = Some(value),
                        "animate" | "curve" => has_edge_keys = true,
                        // icon/img/w/h/pos/form/constraint etc. are meaningless
                        // in ASCII output: graceful ignore
                        _ => {}
                    }
                }
                meta.edge_properties =
                    has_edge_keys && meta.shape.is_none() && meta.label.is_none();
                meta
            })
    }

    /// A node statement: `A[Label]`, `A`, `A@{ shape: cyl }`, `A:::class`
    fn node_parser<'src>() -> impl Parser<'src, &'src str, Node> + Clone {
        Self::node_reference_inner().map(|node_ref| {
            if node_ref.edge_properties {
                // `e1@{ animate: true }` - edge property statement, ignore
                return Node {
                    id: node_ref.id,
                    label: String::new(),
                    shape: NodeShape::Rectangle,
                    class: None,
                    edge_properties: true,
                };
            }
            Node {
                label: node_ref
                    .label
                    .clone()
                    .unwrap_or_else(|| node_ref.id.clone()),
                shape: node_ref.shape.unwrap_or_default(),
                class: node_ref.class,
                id: node_ref.id,
                edge_properties: false,
            }
        })
    }

    fn edge_parser<'src>() -> impl Parser<'src, &'src str, Vec<Edge>> + Clone {
        let node_group = Self::node_reference()
            .separated_by(just('&').padded_by(optional_whitespace()))
            .at_least(1)
            .collect::<Vec<NodeRef>>();

        // Optional edge id prefix: `A e1@--> B`
        let link_id = Self::raw_ident().then(just('@')).ignored();

        // Edge label: |label| or |"label"|
        let pipe_label = just('|')
            .ignore_then(
                Self::quoted_string().or(none_of("|\n\r")
                    .repeated()
                    .at_least(1)
                    .collect::<String>()
                    .map(|s| s.trim().to_string())),
            )
            .then_ignore(just('|'))
            .then_ignore(optional_whitespace());

        let link = link_id
            .or_not()
            .ignore_then(Self::connector_parser())
            .then_ignore(optional_whitespace())
            .then(pipe_label.or_not())
            .map(|(conn, pipe)| Connector {
                label: pipe.or(conn.label),
                ..conn
            });

        node_group
            .clone()
            .then(
                link.then(node_group)
                    .repeated()
                    .at_least(1)
                    .collect::<Vec<(Connector, Vec<NodeRef>)>>(),
            )
            .map(|(first_group, rest)| {
                let mut edges = Vec::new();
                let mut prev_group = first_group;
                for (conn, group) in rest {
                    for from_ref in &prev_group {
                        for to_ref in &group {
                            let (from_ref, to_ref) = if conn.swap {
                                (to_ref.clone(), from_ref.clone())
                            } else {
                                (from_ref.clone(), to_ref.clone())
                            };
                            edges.push(Edge {
                                from: from_ref.id.clone(),
                                to: to_ref.id.clone(),
                                from_ref,
                                to_ref,
                                edge_type: conn.edge_type,
                                label: conn.label.clone(),
                            });
                        }
                    }
                    prev_group = group;
                }
                edges
            })
            .labelled("edge definition")
    }

    /// Parse an edge connector, including extended lengths (`---->`),
    /// heads on either end (`<-->`, `o--o`, `x--x`, `A <-- B`) and
    /// mid-link text (`A-- text -->B`).
    fn connector_parser<'src>() -> impl Parser<'src, &'src str, Connector> + Clone {
        let left_head = one_of("<ox").or_not();
        let right_head = one_of(">ox").or_not();

        // --- Plain connectors -------------------------------------------------
        let dotted_body = just('-')
            .then(just('.').repeated().at_least(1))
            .then(just('-'))
            .to(BodyKind::Dotted);
        let solid_body = just('-').repeated().at_least(2).to(BodyKind::Solid);
        let thick_body = just('=').repeated().at_least(2).to(BodyKind::Thick);
        let invisible_body = just('~').repeated().at_least(3).to(BodyKind::Invisible);

        let body = dotted_body.or(solid_body).or(thick_body).or(invisible_body);

        let plain = left_head
            .then(body)
            .then(right_head)
            .map(|((left, body), right)| Connector::from_heads(body, left, right, None));

        // --- Mid-link text connectors -----------------------------------------
        // `A-- text ---B`, `A-- text -->B`, `A-. text .-> B`, `A== text ==>B`
        let solid_close = just("--")
            .ignore_then(
                just('-')
                    .repeated()
                    .at_least(1)
                    .ignore_then(one_of(">ox").or_not())
                    .or(one_of(">ox").map(Some)),
            )
            .map(|head| (BodyKind::Solid, head));
        let dotted_close = just('.')
            .then(just('.').repeated())
            .ignore_then(just('-'))
            .ignore_then(one_of(">ox").or_not())
            .map(|head| (BodyKind::Dotted, head));
        let thick_close = just("==")
            .ignore_then(
                just('=')
                    .repeated()
                    .at_least(1)
                    .ignore_then(one_of(">ox").or_not())
                    .or(one_of(">ox").map(Some)),
            )
            .map(|head| (BodyKind::Thick, head));

        let solid_text = Self::text_link("--", solid_close);
        let dotted_text = Self::text_link("-.", dotted_close);
        let thick_text = Self::text_link("==", thick_close);

        solid_text.or(dotted_text).or(thick_text).or(plain)
    }

    /// A mid-link-text connector: `<open> text <close>` with optional heads,
    /// e.g. `-- This is the text ---` or `-. text .->`.
    fn text_link<'src, C>(
        open: &'static str,
        close: C,
    ) -> impl Parser<'src, &'src str, Connector> + Clone
    where
        C: Parser<'src, &'src str, (BodyKind, Option<char>)> + Clone,
    {
        // The char right after the opening must not itself look like the
        // continuation of a plain connector (`--->`, `-.-`, `--o`, ...).
        let not_after = "-.=>ox~|\n\r";

        one_of("<ox")
            .or_not()
            .then_ignore(just(open))
            .then_ignore(none_of(not_after).rewind())
            .then(
                any()
                    .and_is(close.clone().ignored().not())
                    .and_is(none_of("\n\r|").ignored())
                    .repeated()
                    .at_least(1)
                    .collect::<String>(),
            )
            .then(close)
            .map(|((left, text), (body, right))| {
                Connector::from_heads(body, left, right, Some(text.trim().to_string()))
            })
    }

    /// A node reference inside an edge or as a standalone statement
    fn node_reference<'src>() -> impl Parser<'src, &'src str, NodeRef> + Clone {
        Self::node_reference_inner().then_ignore(optional_whitespace())
    }

    fn node_reference_inner<'src>() -> impl Parser<'src, &'src str, NodeRef> + Clone {
        enum Suffix {
            Shape((String, NodeShape)),
            Meta(NodeMetadata),
        }

        Self::node_string()
            .then(
                Self::label_suffix()
                    .map(Suffix::Shape)
                    .or(Self::metadata_parser().map(Suffix::Meta))
                    .or_not(),
            )
            .then(Self::class_suffix_parser().or_not())
            .map(|((id, suffix), class)| match suffix {
                Some(Suffix::Shape((label, shape))) => NodeRef {
                    id,
                    label: Some(label),
                    shape: Some(shape),
                    class,
                    edge_properties: false,
                },
                Some(Suffix::Meta(meta)) => NodeRef {
                    id,
                    label: meta.label,
                    shape: meta.shape,
                    class,
                    edge_properties: meta.edge_properties,
                },
                None => NodeRef {
                    id,
                    label: None,
                    shape: None,
                    class,
                    edge_properties: false,
                },
            })
    }

    fn label_suffix<'src>() -> impl Parser<'src, &'src str, (String, NodeShape)> + Clone {
        let plain = |exclude: &'static str| {
            Self::quoted_string().or(none_of(exclude)
                .repeated()
                .at_least(1)
                .collect::<String>()
                .map(|s| s.trim().to_string()))
        };

        let label = plain("[](){}|\"\n\r\t");
        let label_no_slash = plain("[](){}|\"/\\\n\r\t");

        // Match node shape suffixes and extract label + shape.
        // Order by specificity (longer delimiters first).
        let triple_paren = just("(((")
            .ignore_then(label.clone())
            .then_ignore(just(")))"))
            .map(|label| (label, NodeShape::DoubleCircle));

        let stadium = just("([")
            .ignore_then(label.clone())
            .then_ignore(just("])"))
            .map(|label| (label, NodeShape::Stadium));

        let double_bracket = just("[[")
            .ignore_then(label.clone())
            .then_ignore(just("]]"))
            .map(|label| (label, NodeShape::Subroutine));

        let double_brace = just("{{")
            .ignore_then(label.clone())
            .then_ignore(just("}}"))
            .map(|label| (label, NodeShape::Hexagon));

        let double_paren = just("((")
            .ignore_then(label.clone())
            .then_ignore(just("))"))
            .map(|label| (label, NodeShape::Circle));

        let cylinder = just("[(")
            .ignore_then(label.clone())
            .then_ignore(just(")]"))
            .map(|label| (label, NodeShape::Cylinder));

        // A[|borders:no|text] - vertex with properties (props ignored)
        let props = just('|')
            .then(none_of("|\n\r").repeated())
            .then(just('|'))
            .ignored();
        let bracket = just('[')
            .then_ignore(props.or_not())
            .ignore_then(label.clone())
            .then_ignore(just(']'))
            .map(|label| (label, NodeShape::Rectangle));

        // A(-ellipse-) - ellipse, approximated as rounded rect.
        // The label is scanned lazily so the trailing `-)` is not swallowed.
        let ellipse = just("(-")
            .ignore_then(
                any()
                    .and_is(just("-)").not())
                    .and_is(none_of("()\n\r").ignored())
                    .repeated()
                    .at_least(1)
                    .collect::<String>()
                    .map(|s| s.trim().to_string()),
            )
            .then_ignore(just("-)"))
            .map(|label| (label, NodeShape::RoundedRect));

        let paren = just('(')
            .ignore_then(label.clone())
            .then_ignore(just(')'))
            .map(|label| (label, NodeShape::RoundedRect));

        let brace = just('{')
            .ignore_then(label.clone())
            .then_ignore(just('}'))
            .map(|label| (label, NodeShape::Diamond));

        let asymmetric = just('>')
            .ignore_then(label.clone())
            .then_ignore(just(']'))
            .map(|label| (label, NodeShape::Asymmetric));

        let parallelogram = just("[/")
            .ignore_then(label_no_slash.clone())
            .then_ignore(just("/]"))
            .map(|label| (label, NodeShape::Parallelogram));

        let trapezoid = just("[/")
            .ignore_then(label_no_slash.clone())
            .then_ignore(just("\\]"))
            .map(|label| (label, NodeShape::Trapezoid));

        let parallelogram_alt = just("[\\")
            .ignore_then(label_no_slash.clone())
            .then_ignore(just("\\]"))
            .map(|label| (label, NodeShape::ParallelogramAlt));

        let trapezoid_alt = just("[\\")
            .ignore_then(label_no_slash)
            .then_ignore(just("/]"))
            .map(|label| (label, NodeShape::TrapezoidAlt));

        // Order by specificity
        triple_paren
            .or(stadium)
            .or(double_bracket)
            .or(double_brace)
            .or(double_paren)
            .or(cylinder)
            .or(parallelogram)
            .or(trapezoid)
            .or(parallelogram_alt)
            .or(trapezoid_alt)
            .or(bracket)
            .or(ellipse)
            .or(paren)
            .or(brace)
            .or(asymmetric)
    }

    fn subgraph_parser<'src, Statements>(
        statements: Statements,
    ) -> impl Parser<'src, &'src str, Statement> + Clone
    where
        Statements: Parser<'src, &'src str, Statement> + Clone + 'src,
    {
        // Title forms:
        //   subgraph "Quoted Title"
        //   subgraph ident [Display Title]
        //   subgraph Any words until end of line
        let quoted_title = Self::quoted_string().map(|title| SubgraphHeader { id: None, title });

        let id_with_title = Self::node_string()
            .then_ignore(optional_whitespace())
            .then_ignore(just('['))
            .then(
                Self::quoted_string().or(none_of("[]\n\r")
                    .repeated()
                    .at_least(1)
                    .collect::<String>()
                    .map(|s| s.trim().to_string())),
            )
            .then_ignore(just(']'))
            .map(|(id, title)| SubgraphHeader {
                id: Some(id),
                title,
            });

        let plain_title = none_of("\n\r")
            .repeated()
            .at_least(1)
            .collect::<String>()
            .map(|s| {
                let title = s.trim().to_string();
                // A single-word plain title doubles as the subgraph id
                // (mermaid: `subgraph one` can be an edge endpoint)
                let id = if !title.is_empty() && !title.contains(char::is_whitespace) {
                    Some(title.clone())
                } else {
                    None
                };
                SubgraphHeader { id, title }
            });

        let subgraph_title = just("subgraph")
            .then(Self::keyword_gap())
            .ignore_then(quoted_title.or(id_with_title).or(plain_title))
            .then_ignore(optional_whitespace());

        let subgraph_end = just("end").then_ignore(optional_whitespace()).ignored();

        let subgraph_statements = statements
            .clone()
            .then_ignore(optional_whitespace())
            .repeated()
            .collect();

        subgraph_title
            .then(subgraph_statements)
            .then_ignore(subgraph_end)
            .map(|(header, statements)| Statement::Subgraph(header, statements))
            .labelled("subgraph")
    }
}

impl Default for ChumskyFlowchartParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Line body style of an edge connector
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyKind {
    Solid,
    Dotted,
    Thick,
    Invisible,
}

/// A parsed connector with resolved edge type and optional mid-link text
#[derive(Debug, Clone)]
struct Connector {
    edge_type: EdgeType,
    /// True when the arrow head points at the *source* only (`A <-- B`):
    /// the edge should be stored reversed.
    swap: bool,
    label: Option<String>,
}

impl Connector {
    fn from_heads(
        body: BodyKind,
        left: Option<char>,
        right: Option<char>,
        label: Option<String>,
    ) -> Self {
        if body == BodyKind::Invisible {
            return Self {
                edge_type: EdgeType::Invisible,
                swap: false,
                label,
            };
        }

        let head_type = |head: char| match head {
            'o' => EdgeType::OpenArrow,
            'x' => EdgeType::CrossArrow,
            _ => match body {
                BodyKind::Dotted => EdgeType::DottedArrow,
                BodyKind::Thick => EdgeType::ThickArrow,
                _ => EdgeType::Arrow,
            },
        };
        let bi_type = |head: char| match head {
            'o' => EdgeType::BiOpenArrow,
            'x' => EdgeType::BiCrossArrow,
            _ => match body {
                BodyKind::Dotted => EdgeType::BiDottedArrow,
                BodyKind::Thick => EdgeType::BiThickArrow,
                _ => EdgeType::BiArrow,
            },
        };

        let (edge_type, swap) = match (left, right) {
            (None, None) => (
                match body {
                    BodyKind::Dotted => EdgeType::DottedLine,
                    BodyKind::Thick => EdgeType::ThickLine,
                    _ => EdgeType::Line,
                },
                false,
            ),
            (None, Some(r)) => (head_type(r), false),
            (Some(l), None) => (head_type(l), true),
            (Some(_), Some(r)) => (bi_type(r), false),
        };

        Self {
            edge_type,
            swap,
            label,
        }
    }
}

/// A parsed node from the diagram
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
    /// CSS class applied via `:::className` syntax
    pub class: Option<String>,
    /// True when this "node" was actually an edge-property statement
    /// (`e1@{ animate: true }`) that should be ignored.
    pub edge_properties: bool,
}

/// Node reference in an edge (ID + optional shape/label)
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRef {
    pub id: String,
    pub label: Option<String>,
    pub shape: Option<NodeShape>,
    /// CSS class applied via `:::className` syntax
    pub class: Option<String>,
    /// True when @{...} metadata contained only edge properties
    pub edge_properties: bool,
}

/// A parsed edge from the diagram
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub from_ref: NodeRef,
    pub to_ref: NodeRef,
    pub edge_type: EdgeType,
    pub label: Option<String>,
}

/// Header of a subgraph declaration: optional author-facing id plus title
#[derive(Debug, Clone, PartialEq)]
pub struct SubgraphHeader {
    /// Author-facing id (`subgraph myId [Title]` or single-word titles);
    /// edges may use it as an endpoint
    pub id: Option<String>,
    /// Display title rendered on the subgraph border
    pub title: String,
}

/// A parsed statement from the diagram
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Node(Node),
    Edge(Edge),
    /// Multiple edges from one statement (chains and `&` node lists)
    Edges(Vec<Edge>),
    Subgraph(SubgraphHeader, Vec<Statement>),
    /// `classDef className1,className2 fill:#f9f,stroke:#333`
    ClassDef(Vec<String>, StyleDefinition),
    /// `style nodeId1,nodeId2 fill:#f9f,stroke:#333`
    Style(Vec<String>, StyleDefinition),
    /// `class nodeId1,nodeId2 className`
    Class(Vec<String>, String),
    /// `linkStyle 0,1,2 stroke:#ff3`
    LinkStyle(Vec<usize>, StyleDefinition),
    /// `linkStyle default stroke:#ff3`
    LinkStyleDefault(StyleDefinition),
    /// `direction TB` (inside subgraphs; parsed, layout direction not yet honored)
    Direction(Direction),
    /// Parsed but intentionally ignored (click handlers, accessibility, etc.)
    Ignored,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_header() {
        let parser = ChumskyFlowchartParser::new();

        assert_eq!(parser.parse_header("graph TD"), Some(Direction::TopDown));
        assert_eq!(parser.parse_header("graph TB"), Some(Direction::TopDown));
        assert_eq!(parser.parse_header("graph LR"), Some(Direction::LeftRight));
        assert_eq!(parser.parse_header("graph RL"), Some(Direction::RightLeft));
        assert_eq!(parser.parse_header("graph BT"), Some(Direction::BottomUp));
        assert_eq!(
            parser.parse_header("flowchart LR"),
            Some(Direction::LeftRight)
        );
        assert_eq!(parser.parse_header("graph"), Some(Direction::TopDown));
        assert_eq!(
            parser.parse_header("flowchart-elk LR"),
            Some(Direction::LeftRight)
        );
        assert_eq!(parser.parse_header("graph >"), Some(Direction::LeftRight));
        assert_eq!(parser.parse_header("graph <"), Some(Direction::RightLeft));
        assert_eq!(parser.parse_header("graph ^"), Some(Direction::BottomUp));
        assert_eq!(parser.parse_header("graph v"), Some(Direction::TopDown));
        assert_eq!(parser.parse_header("not a graph"), None);
    }

    #[test]
    fn test_basic_node_parsing() {
        let parser = ChumskyFlowchartParser::new();

        let node = parser.parse_statement("A[Start]").unwrap();
        if let Statement::Node(node) = node {
            assert_eq!(node.id, "A");
            assert_eq!(node.label, "Start");
            assert_eq!(node.shape, NodeShape::Rectangle);
        } else {
            panic!("Expected node statement");
        }
    }

    #[test]
    fn test_node_shapes() {
        let parser = ChumskyFlowchartParser::new();

        let cases = [
            ("A[Label]", NodeShape::Rectangle),
            ("B(Label)", NodeShape::RoundedRect),
            ("C{Label}", NodeShape::Diamond),
            ("D((Label))", NodeShape::Circle),
            ("E[[Label]]", NodeShape::Subroutine),
            ("F{{Label}}", NodeShape::Hexagon),
            ("G[(Label)]", NodeShape::Cylinder),
            ("H[/Label/]", NodeShape::Parallelogram),
            ("I[/Label\\]", NodeShape::Trapezoid),
            ("J([Label])", NodeShape::Stadium),
            ("K(((Label)))", NodeShape::DoubleCircle),
            ("L[\\Label\\]", NodeShape::ParallelogramAlt),
            ("M[\\Label/]", NodeShape::TrapezoidAlt),
            ("N>Label]", NodeShape::Asymmetric),
        ];

        for (input, expected) in cases {
            let stmt = parser.parse_statement(input).unwrap();
            match stmt {
                Statement::Node(node) => {
                    assert_eq!(node.shape, expected, "shape mismatch for {}", input);
                    assert_eq!(node.label, "Label", "label mismatch for {}", input);
                }
                other => panic!("Expected node for {}, got {:?}", input, other),
            }
        }
    }

    #[test]
    fn test_quoted_labels() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser
            .parse_statement("id1[\"This is the (text) in the box\"]")
            .unwrap();
        if let Statement::Node(node) = stmt {
            assert_eq!(node.label, "This is the (text) in the box");
        } else {
            panic!("Expected node");
        }

        let stmt = parser.parse_statement("A -->|\"quoted\"| B").unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.label, Some("quoted".to_string()));
        } else {
            panic!("Expected edge");
        }
    }

    #[test]
    fn test_edge_types() {
        let parser = ChumskyFlowchartParser::new();

        let cases = [
            ("A --> B", EdgeType::Arrow),
            ("A --- B", EdgeType::Line),
            ("A -.-> B", EdgeType::DottedArrow),
            ("A -.- B", EdgeType::DottedLine),
            ("A ==> B", EdgeType::ThickArrow),
            ("A === B", EdgeType::ThickLine),
            ("A ~~~ B", EdgeType::Invisible),
            ("A --o B", EdgeType::OpenArrow),
            ("A --x B", EdgeType::CrossArrow),
            ("A <--> B", EdgeType::BiArrow),
            ("A o--o B", EdgeType::BiOpenArrow),
            ("A x--x B", EdgeType::BiCrossArrow),
            ("A <-.-> B", EdgeType::BiDottedArrow),
            ("A <==> B", EdgeType::BiThickArrow),
            ("A ----> B", EdgeType::Arrow),
            ("A ---- B", EdgeType::Line),
            ("A -..-> B", EdgeType::DottedArrow),
            ("A ====> B", EdgeType::ThickArrow),
        ];

        for (input, expected) in cases {
            let stmt = parser.parse_statement(input).unwrap();
            match stmt {
                Statement::Edge(edge) => {
                    assert_eq!(edge.edge_type, expected, "type mismatch for {}", input)
                }
                other => panic!("Expected edge for {}, got {:?}", input, other),
            }
        }
    }

    #[test]
    fn test_left_headed_arrow_swaps() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A <-- B").unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.from, "B");
            assert_eq!(edge.to, "A");
            assert_eq!(edge.edge_type, EdgeType::Arrow);
        } else {
            panic!("Expected edge");
        }
    }

    #[test]
    fn test_edge_with_label() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A -->|Yes| B").unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.from, "A");
            assert_eq!(edge.to, "B");
            assert_eq!(edge.label, Some("Yes".to_string()));
        } else {
            panic!("Expected edge");
        }
    }

    #[test]
    fn test_mid_link_text() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A-- This is the text ---B").unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.label, Some("This is the text".to_string()));
            assert_eq!(edge.edge_type, EdgeType::Line);
        } else {
            panic!("Expected edge");
        }

        let stmt = parser.parse_statement("A-- text -->B").unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.label, Some("text".to_string()));
            assert_eq!(edge.edge_type, EdgeType::Arrow);
        } else {
            panic!("Expected edge");
        }
    }

    #[test]
    fn test_ampersand_groups() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A & B --> C & D").unwrap();
        if let Statement::Edges(edges) = stmt {
            assert_eq!(edges.len(), 4);
        } else {
            panic!("Expected edges, got {:?}", stmt);
        }
    }

    #[test]
    fn test_chained_edges_single_statement() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A-->B-->C-->D").unwrap();
        if let Statement::Edges(edges) = stmt {
            assert_eq!(edges.len(), 3);
            assert_eq!(edges[0].from, "A");
            assert_eq!(edges[2].to, "D");
        } else {
            panic!("Expected edges, got {:?}", stmt);
        }
    }

    #[test]
    fn test_node_string_ids() {
        let parser = ChumskyFlowchartParser::new();

        for input in ["1a[One]", "my-node[Test]", "a.b[Dot]", "A_1[U]"] {
            let stmt = parser.parse_statement(input).unwrap();
            assert!(
                matches!(stmt, Statement::Node(_)),
                "Expected node for {}",
                input
            );
        }
    }

    #[test]
    fn test_bare_node() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("id1").unwrap();
        if let Statement::Node(node) = stmt {
            assert_eq!(node.id, "id1");
            assert_eq!(node.label, "id1");
        } else {
            panic!("Expected node");
        }

        // `end` alone must NOT parse as a bare node
        assert!(parser.parse_statement("end").is_err());
    }

    #[test]
    fn test_metadata_shapes() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser
            .parse_statement("B@{ shape: rounded, label: \"Stop\" }")
            .unwrap();
        if let Statement::Node(node) = stmt {
            assert_eq!(node.shape, NodeShape::RoundedRect);
            assert_eq!(node.label, "Stop");
        } else {
            panic!("Expected node");
        }
    }

    #[test]
    fn test_shape_from_name_aliases() {
        assert_eq!(shape_from_name("rect"), Some(NodeShape::Rectangle));
        assert_eq!(shape_from_name("proc"), Some(NodeShape::Rectangle));
        assert_eq!(shape_from_name("cyl"), Some(NodeShape::Cylinder));
        assert_eq!(shape_from_name("database"), Some(NodeShape::Cylinder));
        assert_eq!(shape_from_name("stadium"), Some(NodeShape::Stadium));
        assert_eq!(shape_from_name("dbl-circ"), Some(NodeShape::DoubleCircle));
        assert_eq!(shape_from_name("lean-l"), Some(NodeShape::ParallelogramAlt));
        assert_eq!(shape_from_name("odd"), Some(NodeShape::Asymmetric));
        assert_eq!(shape_from_name("nonexistent-shape"), None);
    }

    #[test]
    fn test_subgraph_parsing() {
        let parser = ChumskyFlowchartParser::new();

        let input = "subgraph \"Process Group\"\nA --> B\nB --> C\nend";

        let statement = parser.parse_statement(input).unwrap();
        if let Statement::Subgraph(header, children) = statement {
            assert_eq!(header.title, "Process Group");
            assert_eq!(header.id, None);
            assert_eq!(children.len(), 2);
        } else {
            panic!("Expected subgraph statement");
        }
    }

    #[test]
    fn test_subgraph_unquoted_multiword_title() {
        let parser = ChumskyFlowchartParser::new();

        let input = "subgraph My Working Group\nA --> B\nend";
        let statement = parser.parse_statement(input).unwrap();
        if let Statement::Subgraph(header, _) = statement {
            assert_eq!(header.title, "My Working Group");
            assert_eq!(header.id, None);
        } else {
            panic!("Expected subgraph statement");
        }
    }

    #[test]
    fn test_subgraph_explicit_id() {
        let parser = ChumskyFlowchartParser::new();

        let input = "subgraph ide1 [one]\nA --> B\nend";
        let statement = parser.parse_statement(input).unwrap();
        if let Statement::Subgraph(header, _) = statement {
            assert_eq!(header.title, "one");
            assert_eq!(header.id.as_deref(), Some("ide1"));
        } else {
            panic!("Expected subgraph statement");
        }
    }

    #[test]
    fn test_subgraph_with_direction() {
        let parser = ChumskyFlowchartParser::new();

        let input = "subgraph TOP\ndirection TB\ni1 --> f1\nend";
        let statement = parser.parse_statement(input).unwrap();
        if let Statement::Subgraph(header, children) = statement {
            assert_eq!(header.title, "TOP");
            assert_eq!(header.id.as_deref(), Some("TOP"));
            assert!(children
                .iter()
                .any(|s| matches!(s, Statement::Direction(Direction::TopDown))));
        } else {
            panic!("Expected subgraph statement");
        }
    }

    #[test]
    fn test_subgraph_with_nested_content() {
        let parser = ChumskyFlowchartParser::new();

        let input = "subgraph \"Outer\"\nA --> B\nsubgraph \"Inner\"\nC --> D\nend\nB --> C\nend";

        let statement = parser.parse_statement(input).unwrap();
        if let Statement::Subgraph(header, children) = statement {
            assert_eq!(header.title, "Outer");
            assert!(children.len() >= 2);
        } else {
            panic!("Expected subgraph statement");
        }
    }

    #[test]
    fn test_malformed_syntax_errors() {
        let parser = ChumskyFlowchartParser::new();

        // Missing closing bracket
        assert!(parser.parse_statement("A[Label").is_err());

        // Missing node ID
        assert!(parser.parse_statement("[Label]").is_err());

        // Incomplete edge
        assert!(parser.parse_statement("A -->").is_err());
    }

    #[test]
    fn test_parse_classdef() {
        use crate::core::Color;

        let parser = ChumskyFlowchartParser::new();
        let stmt = parser
            .parse_statement("classDef highlight fill:#f9f,stroke:#333")
            .unwrap();

        if let Statement::ClassDef(names, style) = stmt {
            assert_eq!(names, vec!["highlight"]);
            assert_eq!(style.fill, Some(Color::Hex("#f9f".to_string())));
            assert_eq!(style.stroke, Some(Color::Hex("#333".to_string())));
        } else {
            panic!("Expected ClassDef statement");
        }
    }

    #[test]
    fn test_parse_classdef_multiple_names() {
        let parser = ChumskyFlowchartParser::new();
        let stmt = parser
            .parse_statement("classDef firstClass,secondClass font-size:12pt")
            .unwrap();

        if let Statement::ClassDef(names, _) = stmt {
            assert_eq!(names, vec!["firstClass", "secondClass"]);
        } else {
            panic!("Expected ClassDef statement");
        }
    }

    #[test]
    fn test_parse_style() {
        use crate::core::Color;

        let parser = ChumskyFlowchartParser::new();
        let stmt = parser
            .parse_statement("style A,B fill:#f00,color:#fff")
            .unwrap();

        if let Statement::Style(node_ids, style) = stmt {
            assert_eq!(node_ids, vec!["A", "B"]);
            assert_eq!(style.fill, Some(Color::Hex("#f00".to_string())));
            assert_eq!(style.text_color, Some(Color::Hex("#fff".to_string())));
        } else {
            panic!("Expected Style statement");
        }
    }

    #[test]
    fn test_parse_class() {
        let parser = ChumskyFlowchartParser::new();
        let stmt = parser.parse_statement("class A,B,C highlight").unwrap();

        if let Statement::Class(node_ids, class_name) = stmt {
            assert_eq!(node_ids, vec!["A", "B", "C"]);
            assert_eq!(class_name, "highlight");
        } else {
            panic!("Expected Class statement");
        }
    }

    #[test]
    fn test_parse_linkstyle() {
        use crate::core::Color;

        let parser = ChumskyFlowchartParser::new();
        let stmt = parser
            .parse_statement("linkStyle 0,1,2 stroke:#ff3,stroke-width:4px")
            .unwrap();

        if let Statement::LinkStyle(indices, style) = stmt {
            assert_eq!(indices, vec![0, 1, 2]);
            assert_eq!(style.stroke, Some(Color::Hex("#ff3".to_string())));
            assert_eq!(style.stroke_width, Some(4));
        } else {
            panic!("Expected LinkStyle statement");
        }
    }

    #[test]
    fn test_parse_linkstyle_default() {
        let parser = ChumskyFlowchartParser::new();
        let stmt = parser
            .parse_statement("linkStyle default stroke:red")
            .unwrap();
        assert!(matches!(stmt, Statement::LinkStyleDefault(_)));
    }

    #[test]
    fn test_click_and_accessibility_ignored() {
        let parser = ChumskyFlowchartParser::new();

        assert!(matches!(
            parser
                .parse_statement("click A callback \"Tooltip\"")
                .unwrap(),
            Statement::Ignored
        ));
        assert!(matches!(
            parser.parse_statement("accTitle: Big Decisions").unwrap(),
            Statement::Ignored
        ));
        assert!(matches!(
            parser
                .parse_statement("accDescr: Flow chart of decisions")
                .unwrap(),
            Statement::Ignored
        ));
    }

    #[test]
    fn test_node_with_class_suffix() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A[Start]:::highlight").unwrap();
        if let Statement::Node(node) = stmt {
            assert_eq!(node.id, "A");
            assert_eq!(node.label, "Start");
            assert_eq!(node.class, Some("highlight".to_string()));
        } else {
            panic!("Expected node statement");
        }
    }

    #[test]
    fn test_edge_with_class_suffix_on_nodes() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser
            .parse_statement("A:::start --> B[End2]:::done")
            .unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.from_ref.class, Some("start".to_string()));
            assert_eq!(edge.to_ref.class, Some("done".to_string()));
        } else {
            panic!("Expected edge statement");
        }
    }

    #[test]
    fn test_edge_with_node_shapes() {
        let parser = ChumskyFlowchartParser::new();

        let stmt = parser.parse_statement("A[Start] --> B{Decision}").unwrap();
        if let Statement::Edge(edge) = stmt {
            assert_eq!(edge.from_ref.shape, Some(NodeShape::Rectangle));
            assert_eq!(edge.to_ref.shape, Some(NodeShape::Diamond));
        } else {
            panic!("Expected edge");
        }
    }

    #[test]
    fn test_whitespace_variations() {
        let parser = ChumskyFlowchartParser::new();

        assert!(parser.parse_statement("A  -->  B").is_ok());
        assert!(parser.parse_statement("A\t-->\tB").is_ok());
        assert!(parser.parse_statement("A-->B").is_ok());
    }
}
