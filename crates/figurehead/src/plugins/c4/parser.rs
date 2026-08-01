//! C4 diagram parser
//!
//! Parses the PlantUML-style C4 syntax (`Person(alias, "label", ...)`,
//! nested `Boundary(...) { ... }` blocks, `Rel(from, to, "label")`) into a
//! [`C4Diagram`]. Statements are line-oriented; call arguments are parsed
//! with chumsky. Terminal-meaningless statements (`UpdateElementStyle`,
//! `UpdateRelStyle`, `UpdateLayoutConfig`, `accTitle`, links, sprites, tags)
//! are parsed and ignored, never a parse error.

use super::database::{
    BoundaryKind, C4Boundary, C4Diagram, C4Element, C4Item, C4Rel, C4Type, ElementClass,
    ElementVariant,
};
use crate::core::chumsky_utils::inline_whitespace;
use anyhow::Result;
use chumsky::prelude::*;
use tracing::{debug, info, span, trace, warn, Level};

/// Chumsky-based C4 diagram parser
pub struct C4Parser;

/// One positional or named call argument
#[derive(Debug, Clone, PartialEq, Eq)]
enum Arg {
    Str(String),
    Kv(String, String),
}

/// A parsed statement line
#[derive(Debug, Clone, PartialEq)]
enum Statement {
    Title(String),
    Element(C4Element),
    /// Boundary start; `bool` is whether the opening `{` was on this line
    BoundaryStart(C4Boundary, bool),
    Rel(C4Rel),
    Ignored,
}

impl C4Parser {
    pub fn new() -> Self {
        Self
    }

    /// Parse a full C4 diagram (header + body).
    ///
    /// Tolerates comments, blank lines, CRLF, indentation and YAML
    /// frontmatter even though the orchestrator normally strips those.
    pub fn parse(&self, input: &str) -> Result<C4Diagram> {
        let parse_span = span!(Level::INFO, "parse_c4", input_len = input.len());
        let _enter = parse_span.enter();

        let lines = crate::plugins::pie::content_lines(input);
        let mut iter = lines.iter();

        let (_, header) = iter
            .next()
            .ok_or_else(|| anyhow::anyhow!("empty c4 diagram"))?;
        let keyword = header.split_whitespace().next().unwrap_or("");
        let c4_type = C4Type::from_keyword(keyword)
            .ok_or_else(|| anyhow::anyhow!("not a c4 diagram header: {:?}", header))?;

        let mut diagram = C4Diagram {
            c4_type,
            ..Default::default()
        };

        // Stack of open boundaries; index 0 is a virtual root.
        let mut stack: Vec<C4Boundary> = vec![virtual_root()];
        // Boundary waiting for its `{` on a following line.
        let mut pending: Option<C4Boundary> = None;
        // Inside an accDescr { ... } multiline block.
        let mut skipping_acc_block = false;

        for (line_no, line) in iter {
            let mut rest = line.trim();

            if skipping_acc_block {
                if rest.contains('}') {
                    skipping_acc_block = false;
                }
                continue;
            }
            // accDescr { ... } opens a brace block that must not be confused
            // with a boundary block.
            if rest.starts_with("accDescr") && rest.contains('{') {
                if !rest.contains('}') {
                    skipping_acc_block = true;
                }
                continue;
            }

            // Consume leading structural braces.
            loop {
                if let Some(after) = rest.strip_prefix('{') {
                    match pending.take() {
                        Some(b) => stack.push(b),
                        None => warn!(line = line_no, "stray '{{' in c4 diagram"),
                    }
                    rest = after.trim_start();
                } else if let Some(after) = rest.strip_prefix('}') {
                    flush_pending(&mut stack, &mut pending);
                    close_boundary(&mut stack);
                    rest = after.trim_start();
                } else {
                    break;
                }
            }
            if rest.is_empty() {
                continue;
            }
            // A pending boundary not followed by `{` becomes an empty boundary.
            flush_pending(&mut stack, &mut pending);

            match parse_statement(rest) {
                Ok(Statement::Title(t)) => diagram.title = Some(t),
                Ok(Statement::Element(el)) => {
                    trace!(alias = %el.alias, "parsed c4 element");
                    attach(&mut stack, C4Item::Element(el));
                }
                Ok(Statement::BoundaryStart(b, has_brace)) => {
                    trace!(alias = %b.alias, "parsed c4 boundary");
                    if has_brace {
                        stack.push(b);
                    } else {
                        pending = Some(b);
                    }
                }
                Ok(Statement::Rel(rel)) => diagram.rels.push(rel),
                Ok(Statement::Ignored) => {}
                Err(err) => {
                    warn!(line = line_no, statement = %rest, error = %err,
                        "skipping unparseable c4 statement");
                }
            }
        }

        flush_pending(&mut stack, &mut pending);
        // Tolerate unbalanced braces by closing whatever is still open.
        while stack.len() > 1 {
            close_boundary(&mut stack);
        }
        diagram.items = stack.pop().map(|b| b.children).unwrap_or_default();

        info!(
            elements = diagram.element_count(),
            rels = diagram.rels.len(),
            "c4 parsing completed"
        );
        Ok(diagram)
    }
}

impl Default for C4Parser {
    fn default() -> Self {
        Self::new()
    }
}

fn virtual_root() -> C4Boundary {
    C4Boundary {
        alias: String::new(),
        label: String::new(),
        boundary_type: None,
        kind: BoundaryKind::Generic,
        children: Vec::new(),
    }
}

fn attach(stack: &mut [C4Boundary], item: C4Item) {
    stack
        .last_mut()
        .expect("stack always has a root")
        .children
        .push(item);
}

fn flush_pending(stack: &mut [C4Boundary], pending: &mut Option<C4Boundary>) {
    if let Some(b) = pending.take() {
        debug!(alias = %b.alias, "boundary without brace treated as empty");
        attach(stack, C4Item::Boundary(b));
    }
}

fn close_boundary(stack: &mut Vec<C4Boundary>) {
    if stack.len() > 1 {
        let done = stack.pop().expect("len checked");
        attach(stack, C4Item::Boundary(done));
    } else {
        warn!("stray '}}' in c4 diagram");
    }
}

// ---------------------------------------------------------------------------
// Statement parsing
// ---------------------------------------------------------------------------

fn parse_statement(line: &str) -> Result<Statement> {
    // `title <text to end of line>`
    if let Some(rest) = line.strip_prefix("title ") {
        return Ok(Statement::Title(clean_text(rest.trim())));
    }
    // Ignored non-call statements.
    for prefix in ["accTitle", "accDescr", "accDescription", "direction "] {
        if line.starts_with(prefix) {
            return Ok(Statement::Ignored);
        }
    }
    // Jison also accepts `...direction TB` anywhere in a line.
    if line.contains("direction TB")
        || line.contains("direction BT")
        || line.contains("direction LR")
        || line.contains("direction RL")
    {
        return Ok(Statement::Ignored);
    }

    let (name, args, has_brace) = call_parser()
        .parse(line)
        .into_result()
        .map_err(|errors| anyhow::anyhow!("parse error in {:?}: {:?}", line, errors))?;

    build_statement(&name, args, has_brace)
        .ok_or_else(|| anyhow::anyhow!("unknown c4 call: {}", name))
}

/// `Name(arg, arg, ...)` optionally followed by `{`
fn call_parser<'src>() -> impl Parser<'src, &'src str, (String, Vec<Arg>, bool)> {
    let iws = inline_whitespace();

    let ident = any()
        .filter(|c: &char| c.is_alphanumeric() || *c == '_')
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|s: &str| s.to_string());

    let quoted = just('"')
        .ignore_then(none_of("\"").repeated().to_slice())
        .then_ignore(just('"'))
        .map(|s: &str| Arg::Str(clean_text(s)));

    let kv = just('$')
        .ignore_then(
            any()
                .filter(|c: &char| *c != '=' && *c != ',' && *c != ')')
                .repeated()
                .at_least(1)
                .to_slice(),
        )
        .then_ignore(just('='))
        .then_ignore(inline_whitespace())
        .then_ignore(just('"'))
        .then(none_of("\"").repeated().to_slice())
        .then_ignore(just('"'))
        .map(|(k, v): (&str, &str)| Arg::Kv(k.trim().to_string(), clean_text(v)));

    let bare = any()
        .filter(|c: &char| !matches!(c, ',' | '(' | ')' | '"' | '\n'))
        .repeated()
        .at_least(1)
        .to_slice()
        .map(|s: &str| Arg::Str(clean_text(s.trim())));

    let arg = inline_whitespace()
        .ignore_then(choice((kv, quoted, bare)).or_not())
        .then_ignore(inline_whitespace())
        .map(|a| a.unwrap_or(Arg::Str(String::new())));

    let args = arg.separated_by(just(',')).collect::<Vec<Arg>>();

    ident
        .then_ignore(iws)
        .then_ignore(just('('))
        .then(args)
        .then_ignore(just(')'))
        .then(
            inline_whitespace()
                .ignore_then(just('{'))
                .or_not()
                .map(|b| b.is_some()),
        )
        .then_ignore(inline_whitespace())
        .map(|((name, args), brace)| (name, args, brace))
}

/// Replace `<br/>` variants with spaces and collapse whitespace runs.
fn clean_text(s: &str) -> String {
    let replaced = s
        .replace("<br/>", " ")
        .replace("<br />", " ")
        .replace("<br>", " ");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Positional/named argument binder: fills `fields` in order from positional
/// args and by name from `$key="value"` args.
fn bind_args(args: Vec<Arg>, fields: &[&str]) -> Vec<Option<String>> {
    let mut values: Vec<Option<String>> = vec![None; fields.len()];
    let mut pos = 0;
    for arg in args {
        match arg {
            Arg::Str(s) => {
                if pos < fields.len() {
                    if !s.is_empty() {
                        values[pos] = Some(s);
                    }
                    pos += 1;
                }
            }
            Arg::Kv(key, value) => {
                if let Some(idx) = fields.iter().position(|f| *f == key) {
                    if !value.is_empty() {
                        values[idx] = Some(value);
                    }
                }
                // Unknown named args (tags, link, sprite, offsets) are ignored.
            }
        }
    }
    values
}

fn element_kind(name: &str) -> Option<(ElementClass, ElementVariant, bool)> {
    use ElementClass::*;
    use ElementVariant::*;
    let (class, rest) = [
        ("Person", Person),
        ("System", System),
        ("Container", Container),
        ("Component", Component),
    ]
    .iter()
    .find_map(|(prefix, class)| name.strip_prefix(prefix).map(|rest| (*class, rest)))?;
    match rest {
        "" => Some((class, Plain, false)),
        "_Ext" => Some((class, Plain, true)),
        "Db" => Some((class, Db, false)),
        "Db_Ext" => Some((class, Db, true)),
        "Queue" => Some((class, Queue, false)),
        "Queue_Ext" => Some((class, Queue, true)),
        _ => None,
    }
}

fn boundary_kind(name: &str) -> Option<BoundaryKind> {
    match name {
        "Boundary" => Some(BoundaryKind::Generic),
        "Enterprise_Boundary" => Some(BoundaryKind::Enterprise),
        "System_Boundary" => Some(BoundaryKind::System),
        "Container_Boundary" => Some(BoundaryKind::Container),
        "Deployment_Node" | "Node" | "Node_L" | "Node_R" => Some(BoundaryKind::Node),
        _ => None,
    }
}

fn build_statement(name: &str, args: Vec<Arg>, has_brace: bool) -> Option<Statement> {
    // Boundaries first: `Container_Boundary` must not match the `Container`
    // element prefix, so check the full-name boundary table before elements.
    if let Some(kind) = boundary_kind(name) {
        let fields: &[&str] = match kind {
            BoundaryKind::Generic => &["alias", "label", "type", "tags", "link"],
            BoundaryKind::Node => &["alias", "label", "type", "descr", "sprite", "tags", "link"],
            _ => &["alias", "label", "tags", "link"],
        };
        let mut vals = bind_args(args, fields);
        let alias = vals[0].take().unwrap_or_default();
        let label = vals[1].take().unwrap_or_else(|| alias.clone());
        let boundary_type = match kind {
            BoundaryKind::Generic | BoundaryKind::Node => vals[2].take(),
            _ => None,
        };
        return Some(Statement::BoundaryStart(
            C4Boundary {
                alias,
                label,
                boundary_type,
                kind,
                children: Vec::new(),
            },
            has_brace,
        ));
    }

    if let Some((class, variant, external)) = element_kind(name) {
        let fields: &[&str] = if class.has_techn() {
            &["alias", "label", "techn", "descr", "sprite", "tags", "link"]
        } else {
            &["alias", "label", "descr", "sprite", "tags", "link"]
        };
        let mut vals = bind_args(args, fields);
        let alias = vals[0].take().unwrap_or_default();
        let label = vals[1].take().unwrap_or_else(|| alias.clone());
        let (techn, descr) = if class.has_techn() {
            (vals[2].take(), vals[3].take())
        } else {
            (None, vals[2].take())
        };
        return Some(Statement::Element(C4Element {
            alias,
            label,
            techn,
            descr,
            class,
            variant,
            external,
        }));
    }

    match name {
        "Rel" | "BiRel" | "Rel_U" | "Rel_Up" | "Rel_D" | "Rel_Down" | "Rel_L" | "Rel_Left"
        | "Rel_R" | "Rel_Right" | "Rel_Back" | "Rel_B" => {
            let mut vals = bind_args(
                args,
                &["from", "to", "label", "techn", "descr", "sprite", "tags"],
            );
            let mut from = vals[0].take().unwrap_or_default();
            let mut to = vals[1].take().unwrap_or_default();
            // Rel_Back draws the arrow in the reverse direction.
            if matches!(name, "Rel_Back" | "Rel_B") {
                std::mem::swap(&mut from, &mut to);
            }
            Some(Statement::Rel(C4Rel {
                from,
                to,
                label: vals[2].take().unwrap_or_default(),
                techn: vals[3].take(),
                bidirectional: name == "BiRel",
            }))
        }
        // RelIndex(index, from, to, label, ?techn) — index ignored like mermaid.
        "RelIndex" => {
            let mut vals = bind_args(args, &["index", "from", "to", "label", "techn"]);
            Some(Statement::Rel(C4Rel {
                from: vals[1].take().unwrap_or_default(),
                to: vals[2].take().unwrap_or_default(),
                label: vals[3].take().unwrap_or_default(),
                techn: vals[4].take(),
                bidirectional: false,
            }))
        }
        // Style/layout tuning is meaningless in a terminal: parse-and-ignore.
        "UpdateElementStyle" | "UpdateRelStyle" | "UpdateLayoutConfig" => Some(Statement::Ignored),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> C4Diagram {
        C4Parser::new().parse(input).unwrap()
    }

    #[test]
    fn parses_header_variants() {
        for (header, expected) in [
            ("C4Context", C4Type::Context),
            ("C4Container", C4Type::Container),
            ("C4Component", C4Type::Component),
            ("C4Dynamic", C4Type::Dynamic),
            ("C4Deployment", C4Type::Deployment),
        ] {
            let d = parse(&format!("{}\n  Person(a, \"A\")", header));
            assert_eq!(d.c4_type, expected);
        }
    }

    #[test]
    fn rejects_non_c4_input() {
        assert!(C4Parser::new().parse("flowchart LR\nA-->B").is_err());
        assert!(C4Parser::new().parse("").is_err());
    }

    #[test]
    fn parses_person_with_descr() {
        let d = parse(
            "C4Context\n  Person(customerA, \"Banking Customer A\", \"A customer of the bank.\")",
        );
        assert_eq!(d.items.len(), 1);
        match &d.items[0] {
            C4Item::Element(el) => {
                assert_eq!(el.alias, "customerA");
                assert_eq!(el.label, "Banking Customer A");
                assert_eq!(el.descr.as_deref(), Some("A customer of the bank."));
                assert_eq!(el.class, ElementClass::Person);
                assert!(!el.external);
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn parses_unquoted_label() {
        let d = parse("C4Container\n  Person(customer, Customer, \"desc\", $tags=\"v1.0\")");
        match &d.items[0] {
            C4Item::Element(el) => {
                assert_eq!(el.label, "Customer");
                assert_eq!(el.descr.as_deref(), Some("desc"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn parses_external_db_queue_variants() {
        let d = parse(
            "C4Context\n  SystemDb_Ext(e, \"E\")\n  SystemQueue(q, \"Q\")\n  System_Ext(x, \"X\")",
        );
        let kinds: Vec<_> = d
            .items
            .iter()
            .map(|i| match i {
                C4Item::Element(el) => (el.variant, el.external),
                _ => panic!(),
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                (ElementVariant::Db, true),
                (ElementVariant::Queue, false),
                (ElementVariant::Plain, true)
            ]
        );
    }

    #[test]
    fn parses_container_with_techn() {
        let d = parse("C4Container\n  Container(spa, \"Single-Page App\", \"JavaScript, Angular\", \"Provides functionality\")");
        match &d.items[0] {
            C4Item::Element(el) => {
                assert_eq!(el.techn.as_deref(), Some("JavaScript, Angular"));
                assert_eq!(el.descr.as_deref(), Some("Provides functionality"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn parses_nested_boundaries() {
        let input = r#"C4Context
  Enterprise_Boundary(b0, "Bank") {
    Person(a, "A")
    System_Boundary(b1, "Inner") {
      System(s, "S")
    }
  }
"#;
        let d = parse(input);
        assert_eq!(d.items.len(), 1);
        match &d.items[0] {
            C4Item::Boundary(b) => {
                assert_eq!(b.kind, BoundaryKind::Enterprise);
                assert_eq!(b.children.len(), 2);
                match &b.children[1] {
                    C4Item::Boundary(inner) => {
                        assert_eq!(inner.kind, BoundaryKind::System);
                        assert_eq!(inner.children.len(), 1);
                    }
                    other => panic!("unexpected {:?}", other),
                }
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn parses_brace_on_next_line() {
        let input = "C4Deployment\n  Deployment_Node(n, \"Node\", \"Ubuntu\")\n  {\n    Container(c, \"C\")\n  }";
        let d = parse(input);
        match &d.items[0] {
            C4Item::Boundary(b) => {
                assert_eq!(b.boundary_type.as_deref(), Some("Ubuntu"));
                assert_eq!(b.children.len(), 1);
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn parses_rels() {
        let input = "C4Context\n  Person(a, \"A\")\n  System(s, \"S\")\n  BiRel(a, s, \"Uses\")\n  Rel(s, a, \"Sends e-mails\", \"SMTP\")";
        let d = parse(input);
        assert_eq!(d.rels.len(), 2);
        assert!(d.rels[0].bidirectional);
        assert_eq!(d.rels[1].techn.as_deref(), Some("SMTP"));
    }

    #[test]
    fn rel_back_swaps_endpoints() {
        let d = parse("C4Container\n  Rel_Back(db, api, \"Reads from\", \"JDBC\")");
        assert_eq!(d.rels[0].from, "api");
        assert_eq!(d.rels[0].to, "db");
    }

    #[test]
    fn rel_index_drops_index() {
        let d = parse("C4Dynamic\n  RelIndex(1, a, b, \"calls\")");
        assert_eq!(d.rels[0].from, "a");
        assert_eq!(d.rels[0].to, "b");
        assert_eq!(d.rels[0].label, "calls");
    }

    #[test]
    fn directional_rels_parse() {
        let d = parse(
            "C4Deployment\n  Rel_U(a, b, \"up\")\n  Rel_D(a, b, \"down\")\n  Rel_L(a, b, \"l\")\n  Rel_R(a, b, \"r\")",
        );
        assert_eq!(d.rels.len(), 4);
    }

    #[test]
    fn title_is_captured() {
        let d = parse("C4Context\n  title System Context diagram for Internet Banking System");
        assert_eq!(
            d.title.as_deref(),
            Some("System Context diagram for Internet Banking System")
        );
    }

    #[test]
    fn update_statements_ignored() {
        let input = r#"C4Context
  Person(a, "A")
  UpdateElementStyle(a, $fontColor="red", $bgColor="grey", $borderColor="red")
  UpdateRelStyle(a, b, $textColor="blue", $lineColor="blue", $offsetX="5")
  UpdateLayoutConfig($c4ShapeInRow="3", $c4BoundaryInRow="1")
"#;
        let d = parse(input);
        assert_eq!(d.items.len(), 1);
        assert!(d.rels.is_empty());
    }

    #[test]
    fn acc_statements_ignored() {
        let input = "C4Context\n  accTitle: hi\n  accDescr: there\n  accDescr {\n    multi\n  }\n  Person(a, \"A\")";
        let d = parse(input);
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn br_tags_become_spaces() {
        let d = parse("C4Context\n  Person(d, \"Customer D\", \"first line <br/> second line\")");
        match &d.items[0] {
            C4Item::Element(el) => {
                assert_eq!(el.descr.as_deref(), Some("first line second line"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn named_args_bind_by_key() {
        let d = parse("C4Container\n  Container(c, \"C\", $descr=\"the desc\", $techn=\"Rust\")");
        match &d.items[0] {
            C4Item::Element(el) => {
                assert_eq!(el.techn.as_deref(), Some("Rust"));
                assert_eq!(el.descr.as_deref(), Some("the desc"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn empty_args_skip_position() {
        let d = parse("C4Container\n  Container(c, \"C\", \"\", \"only desc\")");
        match &d.items[0] {
            C4Item::Element(el) => {
                assert_eq!(el.techn, None);
                assert_eq!(el.descr.as_deref(), Some("only desc"));
            }
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn unbalanced_braces_tolerated() {
        let d = parse("C4Context\n  Boundary(b, \"B\") {\n    Person(a, \"A\")");
        assert_eq!(d.items.len(), 1);
        assert_eq!(d.element_count(), 1);
    }

    #[test]
    fn unknown_statement_skipped() {
        let d = parse("C4Context\n  Person(a, \"A\")\n  TotallyUnknown(x, y)\n  System(s, \"S\")");
        assert_eq!(d.items.len(), 2);
    }

    #[test]
    fn tolerates_comments_and_crlf() {
        let d = parse("C4Context\r\n%% a comment\r\n  Person(a, \"A\")\r\n");
        assert_eq!(d.items.len(), 1);
    }

    #[test]
    fn boundary_without_brace_is_empty() {
        let d = parse("C4Context\n  Boundary(b, \"B\")\n  Person(a, \"A\")");
        assert_eq!(d.items.len(), 2);
        assert!(matches!(&d.items[0], C4Item::Boundary(b) if b.children.is_empty()));
    }
}
