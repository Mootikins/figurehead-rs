//! Block diagram parser
//!
//! Parses the mermaid `block` / `block-beta` grammar:
//!
//! ```text
//! block-beta
//!   columns 3
//!   a["label"] b:2 space:2 d(("circle"))
//!   block:group1:2
//!     columns 2
//!     h i j k
//!   end
//!   arrow<["Label"]>(right)
//!   a -- "edge label" --> d
//!   style a fill:#969
//! ```
//!
//! The upstream jison lexer is heavily mode-based (NODE, BLOCK_ARROW, LLABEL,
//! string states), which does not map cleanly onto a context-free chumsky
//! pass, so this module uses a small hand-rolled scanner that mirrors those
//! lexer modes, followed by a statement builder that mirrors `blockDB`
//! semantics (duplicate references update but do not re-place blocks, `space:N`
//! expands to N filler cells, styling statements are parsed and ignored).

use super::database::{ArrowDir, ArrowHead, Block, BlockDiagram, BlockEdge, BlockShape};
use crate::plugins::pie::content_lines;
use anyhow::{anyhow, bail, Result};
use tracing::{debug, span, trace, warn, Level};

/// Parser for block diagram markup
pub struct BlockParser;

/// A lexed token from the block grammar
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// Node reference/declaration: `id`, `id["label"]`, `id(("label"))`, ...
    Node {
        id: String,
        label: Option<String>,
        shape: Option<BlockShape>,
    },
    /// Column span suffix `:N`
    Size(usize),
    /// Edge operator, possibly labeled: `-->`, `---`, `-- "x" -->`
    Edge {
        label: Option<String>,
        head: ArrowHead,
        visible: bool,
    },
    /// `columns N` / `columns auto`
    Columns(Option<usize>),
    /// `space` keyword (width via a following `Size`)
    Space,
    /// `block` / `block:id` / `block:id["label"]` composite opener
    BlockOpen {
        id: Option<String>,
        label: Option<String>,
    },
    /// `end`
    End,
}

impl BlockParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse block markup into a [`BlockDiagram`]
    pub fn parse(&self, input: &str) -> Result<BlockDiagram> {
        let parse_span = span!(Level::INFO, "parse_block", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting block parsing");

        let lines = content_lines(input);
        let (header_no, header) = lines
            .first()
            .ok_or_else(|| anyhow!("Empty input: expected 'block' or 'block-beta' header"))?;
        let rest = ["block-beta", "block"]
            .iter()
            .find_map(|kw| {
                header
                    .strip_prefix(kw)
                    .filter(|r| r.is_empty() || r.starts_with(char::is_whitespace))
            })
            .ok_or_else(|| {
                anyhow!(
                    "Line {}: expected 'block' or 'block-beta' header, found '{}'",
                    header_no,
                    header
                )
            })?;

        let mut toks: Vec<Tok> = Vec::new();
        let mut in_acc_block = false;
        let first = std::iter::once((*header_no, rest.trim().to_string()));
        for (line_no, line) in first.chain(lines.into_iter().skip(1)) {
            if line.is_empty() {
                continue;
            }
            if in_acc_block {
                if line.contains('}') {
                    in_acc_block = false;
                }
                continue;
            }
            if let Some(rest) = strip_ignored_statement(&line) {
                if rest.trim_start().starts_with('{') && !rest.contains('}') {
                    in_acc_block = true;
                }
                continue;
            }
            let line_toks = tokenize_line(&line)
                .map_err(|e| anyhow!("Line {}: {} (in '{}')", line_no, e, line))?;
            toks.extend(line_toks);
        }

        let diagram = build_diagram(toks)?;
        debug!(
            block_count = diagram.blocks.len(),
            edge_count = diagram.edges.len(),
            "Block parsing completed"
        );
        Ok(diagram)
    }
}

impl Default for BlockParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Detect statements that are parsed and ignored (styling, accessibility).
///
/// Returns the remainder after the keyword when the line is such a statement.
fn strip_ignored_statement(line: &str) -> Option<&str> {
    for keyword in ["classDef", "class", "style", "linkStyle"] {
        if let Some(rest) = line.strip_prefix(keyword) {
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return Some(rest);
            }
        }
    }
    for keyword in ["accTitle", "accDescr"] {
        if let Some(rest) = line.strip_prefix(keyword) {
            let rest = rest.trim_start();
            if rest.starts_with(':') || rest.starts_with('{') || rest.is_empty() {
                return Some(rest);
            }
        }
    }
    None
}

/// Character-level scanner over a single content line
struct Scanner {
    chars: Vec<char>,
    pos: usize,
}

impl Scanner {
    fn new(line: &str) -> Self {
        Self {
            chars: line.chars().collect(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, off: usize) -> Option<char> {
        self.chars.get(self.pos + off).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn starts_with(&self, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(i, c)| self.peek_at(i) == Some(c))
    }

    fn eat_str(&mut self, s: &str) -> bool {
        if self.starts_with(s) {
            self.pos += s.chars().count();
            true
        } else {
            false
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.chars.len()
    }

    /// Read a run of identifier characters
    fn ident(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if is_ident_char(c) {
                out.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        out
    }

    /// Read a quoted string: `"..."` or markdown `` "`...`" ``
    fn quoted(&mut self) -> Result<String> {
        if self.eat_str("\"`") {
            let mut out = String::new();
            while !self.starts_with("`\"") {
                match self.bump() {
                    Some(c) => out.push(c),
                    None => bail!("unterminated markdown string"),
                }
            }
            self.eat_str("`\"");
            return Ok(out);
        }
        if !self.eat_str("\"") {
            bail!("expected '\"'");
        }
        let mut out = String::new();
        loop {
            match self.bump() {
                Some('"') => break,
                Some(c) => out.push(c),
                None => bail!("unterminated string"),
            }
        }
        Ok(out)
    }

    /// Read raw text until (but not including) the earliest of the given
    /// terminator strings; errors if none is found.
    fn raw_until(&mut self, terminators: &[&str]) -> Result<String> {
        let mut out = String::new();
        while !self.at_end() {
            if terminators.iter().any(|t| self.starts_with(t)) {
                return Ok(out.trim().to_string());
            }
            out.push(self.bump().unwrap());
        }
        bail!("missing closing '{}'", terminators.join("' or '"))
    }
}

/// Characters allowed in bare node identifiers (mirrors the jison NODE_ID
/// class, additionally excluding edge operator characters)
fn is_ident_char(c: char) -> bool {
    !c.is_whitespace() && !"()[]{}<>:\"-=~".contains(c)
}

/// Decode the handful of HTML entities that appear in mermaid labels
fn decode_entities(s: &str) -> String {
    let mut out = s.to_string();
    for (from, to) in [
        ("<br/>", " "),
        ("<br />", " "),
        ("<br>", " "),
        ("&nbsp;", " "),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#35;", "#"),
        ("&#59;", ";"),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// Tokenize one content line into block grammar tokens
fn tokenize_line(line: &str) -> Result<Vec<Tok>> {
    let mut sc = Scanner::new(line);
    let mut toks = Vec::new();

    loop {
        sc.skip_ws();
        let Some(c) = sc.peek() else { break };

        // Column span `:N`
        if c == ':' && sc.peek_at(1).is_some_and(|d| d.is_ascii_digit()) {
            sc.bump();
            let digits = sc.ident();
            let n: usize = digits
                .parse()
                .map_err(|_| anyhow!("invalid span ':{}'", digits))?;
            toks.push(Tok::Size(n.max(1)));
            continue;
        }

        // Edge operators
        if let Some(tok) = try_edge(&mut sc)? {
            toks.push(tok);
            continue;
        }

        if is_ident_char(c) {
            let id = sc.ident();
            match id.as_str() {
                "end" => {
                    toks.push(Tok::End);
                    continue;
                }
                "columns" => {
                    let save = sc.pos;
                    sc.skip_ws();
                    let word = sc.ident();
                    if word == "auto" {
                        toks.push(Tok::Columns(None));
                        continue;
                    }
                    if let Ok(n) = word.parse::<usize>() {
                        toks.push(Tok::Columns(Some(n.max(1))));
                        continue;
                    }
                    // Not a columns statement after all; treat as plain node
                    sc.pos = save;
                    toks.push(Tok::Node {
                        id,
                        label: None,
                        shape: None,
                    });
                    continue;
                }
                "space" => {
                    toks.push(Tok::Space);
                    continue;
                }
                "block" => {
                    if sc.peek() == Some(':') && sc.peek_at(1).is_some_and(is_ident_char) {
                        sc.bump();
                        let bid = sc.ident();
                        if bid.is_empty() {
                            bail!("expected id after 'block:'");
                        }
                        let label = match sc.peek() {
                            Some('[' | '(' | '{') => parse_shape_suffix(&mut sc)?.map(|(l, _)| l),
                            _ => None,
                        };
                        toks.push(Tok::BlockOpen {
                            id: Some(bid),
                            label,
                        });
                    } else {
                        toks.push(Tok::BlockOpen {
                            id: None,
                            label: None,
                        });
                    }
                    continue;
                }
                _ => {}
            }

            // Block arrow: id<["label"]>(dir, ...)
            if sc.starts_with("<[") {
                let (label, dirs) = parse_block_arrow(&mut sc)?;
                toks.push(Tok::Node {
                    id,
                    label: Some(label),
                    shape: Some(BlockShape::BlockArrow(dirs)),
                });
                continue;
            }

            // Shaped node: id["label"], id(("label")), ...
            if matches!(sc.peek(), Some('[' | '(' | '{' | '>')) {
                if let Some((label, shape)) = parse_shape_suffix(&mut sc)? {
                    toks.push(Tok::Node {
                        id,
                        label: Some(label),
                        shape: Some(shape),
                    });
                    continue;
                }
            }

            toks.push(Tok::Node {
                id,
                label: None,
                shape: None,
            });
            continue;
        }

        bail!("unexpected character '{}'", c);
    }

    Ok(toks)
}

/// Shape delimiter table: opener, acceptable (closer, shape) pairs
const SHAPE_DELIMS: &[(&str, &[(&str, BlockShape)])] = &[
    ("(((", &[(")))", BlockShape::DoubleCircle)]),
    ("((", &[("))", BlockShape::Circle)]),
    ("([", &[("])", BlockShape::Stadium)]),
    ("(", &[(")", BlockShape::Round)]),
    ("[[", &[("]]", BlockShape::Subroutine)]),
    ("[(", &[(")]", BlockShape::Cylinder)]),
    (
        "[/",
        &[
            ("/]", BlockShape::LeanRight),
            ("\\]", BlockShape::Trapezoid),
        ],
    ),
    (
        "[\\",
        &[
            ("\\]", BlockShape::LeanLeft),
            ("/]", BlockShape::InvTrapezoid),
        ],
    ),
    ("[", &[("]", BlockShape::Square)]),
    ("{{", &[("}}", BlockShape::Hexagon)]),
    ("{", &[("}", BlockShape::Diamond)]),
    (">", &[("]", BlockShape::Asymmetric)]),
];

/// Parse a shape-bracket suffix after a node id, e.g. `["label"]`.
///
/// Returns `None` when the next characters do not start a shape.
fn parse_shape_suffix(sc: &mut Scanner) -> Result<Option<(String, BlockShape)>> {
    let entry = SHAPE_DELIMS.iter().find(|(open, _)| sc.starts_with(open));
    let Some((open, closers)) = entry else {
        return Ok(None);
    };
    sc.eat_str(open);
    sc.skip_ws();

    let label = if sc.peek() == Some('"') {
        sc.quoted()?
    } else {
        let terminators: Vec<&str> = closers.iter().map(|(c, _)| *c).collect();
        sc.raw_until(&terminators)?
    };
    sc.skip_ws();

    for (close, shape) in closers.iter() {
        if sc.eat_str(close) {
            return Ok(Some((decode_entities(&label), shape.clone())));
        }
    }
    bail!(
        "missing closing '{}' for '{}'",
        closers
            .iter()
            .map(|(c, _)| *c)
            .collect::<Vec<_>>()
            .join("' or '"),
        open
    )
}

/// Parse a block arrow suffix: `<["label"]>(right, down)`
fn parse_block_arrow(sc: &mut Scanner) -> Result<(String, Vec<ArrowDir>)> {
    sc.eat_str("<[");
    sc.skip_ws();
    let label = if sc.peek() == Some('"') {
        sc.quoted()?
    } else {
        sc.raw_until(&["]>"])?
    };
    sc.skip_ws();
    if !sc.eat_str("]>") {
        bail!("missing ']>' in block arrow");
    }
    sc.skip_ws();
    if !sc.eat_str("(") {
        bail!("missing '(' with direction after block arrow");
    }
    let dir_text = sc.raw_until(&[")"])?;
    sc.eat_str(")");
    let mut dirs = Vec::new();
    for word in dir_text.split(|c: char| c == ',' || c.is_whitespace()) {
        let word = word.trim();
        if word.is_empty() {
            continue;
        }
        match ArrowDir::parse(word) {
            Some(d) => dirs.push(d),
            None => warn!(direction = word, "Ignoring unknown block arrow direction"),
        }
    }
    if dirs.is_empty() {
        dirs.push(ArrowDir::Right);
    }
    Ok((decode_entities(&label), dirs))
}

/// Try to lex an edge operator at the cursor: `-->`, `---`, `==>`, `-.->`,
/// `~~~`, or a labeled form `-- "label" -->`.
fn try_edge(sc: &mut Scanner) -> Result<Option<Tok>> {
    let save = sc.pos;

    // Optional leading `<` decoration (bidirectional start), ignored
    if sc.peek() == Some('<') && matches!(sc.peek_at(1), Some('-' | '=' | '.')) {
        sc.bump();
    }

    // Invisible link `~~~`
    if sc.starts_with("~~~") {
        while sc.peek() == Some('~') {
            sc.bump();
        }
        return Ok(Some(Tok::Edge {
            label: None,
            head: ArrowHead::None,
            visible: false,
        }));
    }

    let dash = match sc.peek() {
        Some('-') if matches!(sc.peek_at(1), Some('-' | '.')) => '-',
        Some('=') if sc.peek_at(1) == Some('=') => '=',
        _ => {
            sc.pos = save;
            return Ok(None);
        }
    };

    // Dotted link: `-.` ... (`-.->`, `-.-`, or dotted start-link `-.`)
    let dotted = dash == '-' && sc.peek_at(1) == Some('.');

    if dotted {
        sc.bump(); // '-'
        let mut run = 1usize; // chars in the dot/dash body after the first '-'
        while matches!(sc.peek(), Some('.' | '-')) {
            sc.bump();
            run += 1;
        }
        let head = eat_head(sc);
        if run >= 2 {
            // Full dotted link like `-.-` or `-.->`
            return Ok(Some(Tok::Edge {
                label: None,
                head,
                visible: true,
            }));
        }
        // `-.` start-link with label
        let (label, head) = eat_link_label(sc)?;
        return Ok(Some(Tok::Edge {
            label: Some(label),
            head,
            visible: true,
        }));
    }

    let mut run = 0usize;
    while sc.peek() == Some(dash) {
        sc.bump();
        run += 1;
    }
    if run < 2 {
        sc.pos = save;
        return Ok(None);
    }
    let head = eat_head(sc);
    if head != ArrowHead::None || run >= 3 {
        return Ok(Some(Tok::Edge {
            label: None,
            head,
            visible: true,
        }));
    }
    // Exactly `--` / `==` with no head: start-link with a quoted label
    let (label, head) = eat_link_label(sc)?;
    Ok(Some(Tok::Edge {
        label: Some(label),
        head,
        visible: true,
    }))
}

/// Consume an optional arrowhead character
fn eat_head(sc: &mut Scanner) -> ArrowHead {
    match sc.peek() {
        Some('>') => {
            sc.bump();
            ArrowHead::Point
        }
        Some('x') if !sc.peek_at(1).is_some_and(is_ident_char) => {
            sc.bump();
            ArrowHead::Cross
        }
        Some('o') if !sc.peek_at(1).is_some_and(is_ident_char) => {
            sc.bump();
            ArrowHead::Circle
        }
        _ => ArrowHead::None,
    }
}

/// After a start-link (`--` / `==` / `-.`), consume `"label"` and the closing
/// link operator, returning the label and arrowhead.
fn eat_link_label(sc: &mut Scanner) -> Result<(String, ArrowHead)> {
    sc.skip_ws();
    let label = if sc.peek() == Some('"') {
        sc.quoted()?
    } else {
        // Unquoted label text up to the closing operator (lenient extension)
        sc.raw_until(&["--", "==", "-.", ".-"])?
    };
    sc.skip_ws();
    let mut run = 0usize;
    while matches!(sc.peek(), Some('-' | '=' | '.')) {
        sc.bump();
        run += 1;
    }
    if run < 2 {
        bail!("expected closing link operator after edge label");
    }
    let head = eat_head(sc);
    Ok((decode_entities(&label), head))
}

/// Assemble the token stream into a [`BlockDiagram`], mirroring `blockDB`
fn build_diagram(toks: Vec<Tok>) -> Result<BlockDiagram> {
    let mut d = BlockDiagram::new();
    let mut stack = vec![d.root()];
    let mut space_count = 0usize;
    let mut anon_count = 0usize;
    let mut i = 0;

    while i < toks.len() {
        let parent = *stack.last().expect("stack never empty");
        match toks[i].clone() {
            Tok::Columns(c) => {
                d.blocks[parent].columns = c;
                i += 1;
            }
            Tok::Space => {
                let width = match toks.get(i + 1) {
                    Some(Tok::Size(n)) => {
                        i += 1;
                        *n
                    }
                    _ => 1,
                };
                // Like mermaid, `space:N` expands to N one-column fillers
                for _ in 0..width {
                    let id = format!("__space_{space_count}__");
                    space_count += 1;
                    let mut b = Block::leaf(id, BlockShape::Space);
                    b.label = String::new();
                    let idx = d.blocks.len();
                    d.blocks.push(b);
                    d.blocks[parent].children.push(idx);
                }
                i += 1;
            }
            Tok::End => {
                if stack.len() > 1 {
                    stack.pop();
                } else {
                    warn!("Ignoring 'end' with no open block");
                }
                i += 1;
            }
            Tok::BlockOpen { id, label } => {
                let bid = id.unwrap_or_else(|| {
                    anon_count += 1;
                    format!("__block_{anon_count}__")
                });
                let width = match toks.get(i + 1) {
                    Some(Tok::Size(n)) => {
                        i += 1;
                        *n
                    }
                    _ => 1,
                };
                let mut b = Block::composite(bid.clone());
                b.label = label.unwrap_or_default();
                b.width_in_columns = width;
                let idx = d.blocks.len();
                d.blocks.push(b);
                d.blocks[parent].children.push(idx);
                d.ids.insert(bid, idx);
                stack.push(idx);
                i += 1;
            }
            Tok::Node { id, label, shape } => {
                let width = match toks.get(i + 1) {
                    Some(Tok::Size(n)) => {
                        i += 1;
                        *n
                    }
                    _ => 1,
                };
                let mut prev = declare_node(&mut d, parent, id, label, shape, width);
                i += 1;
                // Edge chains: A --> B --> C
                while let (
                    Some(Tok::Edge {
                        label,
                        head,
                        visible,
                    }),
                    Some(Tok::Node {
                        id,
                        label: nlabel,
                        shape,
                    }),
                ) = (toks.get(i), toks.get(i + 1))
                {
                    let (label, head, visible) = (label.clone(), *head, *visible);
                    let (id, nlabel, shape) = (id.clone(), nlabel.clone(), shape.clone());
                    i += 2;
                    let width = match toks.get(i) {
                        Some(Tok::Size(n)) => {
                            i += 1;
                            *n
                        }
                        _ => 1,
                    };
                    let next = declare_node(&mut d, parent, id, nlabel, shape, width);
                    if visible {
                        d.edges.push(BlockEdge {
                            from: d.blocks[prev].id.clone(),
                            to: d.blocks[next].id.clone(),
                            label: label.filter(|l| !l.trim().is_empty()),
                            head,
                        });
                    }
                    prev = next;
                }
            }
            Tok::Size(n) => {
                warn!(span = n, "Ignoring stray column span");
                i += 1;
            }
            Tok::Edge { .. } => {
                bail!("edge operator without a source block");
            }
        }
    }

    Ok(d)
}

/// Declare or update a node: first mention places it in the grid; later
/// mentions only refresh label/shape (mirrors `populateBlockDatabase`).
fn declare_node(
    d: &mut BlockDiagram,
    parent: usize,
    id: String,
    label: Option<String>,
    shape: Option<BlockShape>,
    width: usize,
) -> usize {
    if let Some(idx) = d.lookup(&id) {
        if let Some(l) = label {
            d.blocks[idx].label = l;
        }
        if let Some(s) = shape {
            d.blocks[idx].shape = s;
        }
        return idx;
    }
    let mut b = Block::leaf(id.clone(), shape.unwrap_or(BlockShape::Square));
    if let Some(l) = label {
        b.label = l;
    }
    if matches!(b.shape, BlockShape::BlockArrow(_)) && b.label.trim().is_empty() {
        b.label = String::new();
    }
    b.width_in_columns = width.max(1);
    let idx = d.blocks.len();
    d.blocks.push(b);
    d.blocks[parent].children.push(idx);
    d.ids.insert(id, idx);
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> BlockDiagram {
        BlockParser::new().parse(input).unwrap()
    }

    #[test]
    fn parses_simple_row() {
        let d = parse("block\n  a b c\n");
        let root = d.root();
        assert_eq!(d.blocks[root].children.len(), 3);
        assert_eq!(d.blocks[d.lookup("a").unwrap()].label, "a");
    }

    #[test]
    fn parses_block_beta_header() {
        let d = parse("block-beta\n  a\n");
        assert!(d.lookup("a").is_some());
    }

    #[test]
    fn rejects_wrong_header() {
        assert!(BlockParser::new().parse("graph LR\n A-->B\n").is_err());
    }

    #[test]
    fn parses_columns() {
        let d = parse("block\n  columns 3\n  a b c d\n");
        assert_eq!(d.blocks[d.root()].columns, Some(3));
    }

    #[test]
    fn parses_columns_auto() {
        let d = parse("block\n  columns auto\n  a b\n");
        assert_eq!(d.blocks[d.root()].columns, None);
    }

    #[test]
    fn parses_labels_and_spans() {
        let d = parse("block\n  columns 3\n  a[\"A label\"] b:2 c:2 d\n");
        assert_eq!(d.blocks[d.lookup("a").unwrap()].label, "A label");
        assert_eq!(d.blocks[d.lookup("b").unwrap()].width_in_columns, 2);
        assert_eq!(d.blocks[d.lookup("d").unwrap()].width_in_columns, 1);
    }

    #[test]
    fn parses_shapes() {
        let cases = [
            ("a(\"x\")", BlockShape::Round),
            ("a([\"x\"])", BlockShape::Stadium),
            ("a[[\"x\"]]", BlockShape::Subroutine),
            ("a[(\"x\")]", BlockShape::Cylinder),
            ("a((\"x\"))", BlockShape::Circle),
            ("a(((\"x\")))", BlockShape::DoubleCircle),
            ("a>\"x\"]", BlockShape::Asymmetric),
            ("a{\"x\"}", BlockShape::Diamond),
            ("a{{\"x\"}}", BlockShape::Hexagon),
            ("a[/\"x\"/]", BlockShape::LeanRight),
            ("a[\\\"x\"\\]", BlockShape::LeanLeft),
            ("a[/\"x\"\\]", BlockShape::Trapezoid),
            ("a[\\\"x\"/]", BlockShape::InvTrapezoid),
        ];
        for (decl, shape) in cases {
            let d = parse(&format!("block\n  {decl}\n"));
            let b = &d.blocks[d.lookup("a").unwrap()];
            assert_eq!(b.shape, shape, "declaration {decl}");
            assert_eq!(b.label, "x", "declaration {decl}");
        }
    }

    #[test]
    fn parses_unquoted_label() {
        let d = parse("block\n  a[Hello world]\n");
        assert_eq!(d.blocks[d.lookup("a").unwrap()].label, "Hello world");
    }

    #[test]
    fn parses_space_blocks() {
        let d = parse("block\n  a space b\n");
        assert_eq!(d.blocks[d.root()].children.len(), 3);
        let d = parse("block\n  ida space:3 idb\n");
        // space:3 expands to three filler cells
        assert_eq!(d.blocks[d.root()].children.len(), 5);
    }

    #[test]
    fn parses_composite_block() {
        let d = parse("block\n  block:ID\n    A\n    B\n  end\n  C\n");
        let id = d.lookup("ID").unwrap();
        assert_eq!(d.blocks[id].shape, BlockShape::Composite);
        assert_eq!(d.blocks[id].children.len(), 2);
        assert_eq!(d.blocks[d.root()].children.len(), 2); // ID and C
    }

    #[test]
    fn parses_anonymous_composite() {
        let d = parse("block\n  block\n    D\n  end\n  A[\"wide\"]\n");
        assert_eq!(d.blocks[d.root()].children.len(), 2);
        let comp = d.blocks[d.root()].children[0];
        assert_eq!(d.blocks[comp].shape, BlockShape::Composite);
        assert_eq!(d.blocks[comp].children.len(), 1);
    }

    #[test]
    fn parses_nested_composites_with_columns() {
        let d = parse(
            "block\n  columns 3\n  a:3\n  block:group1:2\n    columns 2\n    h i j k\n  end\n  g\n",
        );
        let g1 = d.lookup("group1").unwrap();
        assert_eq!(d.blocks[g1].width_in_columns, 2);
        assert_eq!(d.blocks[g1].columns, Some(2));
        assert_eq!(d.blocks[g1].children.len(), 4);
    }

    #[test]
    fn parses_edges() {
        let d = parse("block\n  A space B\n  A-->B\n");
        assert_eq!(d.edges.len(), 1);
        assert_eq!(d.edges[0].from, "A");
        assert_eq!(d.edges[0].to, "B");
        assert_eq!(d.edges[0].head, ArrowHead::Point);
        // A and B not re-placed by the edge statement
        assert_eq!(d.blocks[d.root()].children.len(), 3);
    }

    #[test]
    fn parses_edge_label() {
        let d = parse("block\n  A space:2 B\n  A-- \"X\" -->B\n");
        assert_eq!(d.edges[0].label.as_deref(), Some("X"));
    }

    #[test]
    fn parses_edge_declaring_nodes() {
        let d = parse("block\n  id1(\"Start\")-->id2(\"Stop\")\n");
        assert_eq!(d.blocks[d.root()].children.len(), 2);
        assert_eq!(d.blocks[d.lookup("id1").unwrap()].label, "Start");
        assert_eq!(d.blocks[d.lookup("id1").unwrap()].shape, BlockShape::Round);
        assert_eq!(d.edges.len(), 1);
    }

    #[test]
    fn parses_open_and_thick_edges() {
        let d = parse("block\n  A space B\n  A --- B\n");
        assert_eq!(d.edges[0].head, ArrowHead::None);
        let d = parse("block\n  A space B\n  A ==> B\n");
        assert_eq!(d.edges[0].head, ArrowHead::Point);
    }

    #[test]
    fn invisible_edge_is_dropped() {
        let d = parse("block\n  A space B\n  A ~~~ B\n");
        assert!(d.edges.is_empty());
    }

    #[test]
    fn parses_block_arrows() {
        let d = parse("block\n  right<[\"Label\"]>(right)\n  both<[\"B\"]>(x, down)\n");
        let r = &d.blocks[d.lookup("right").unwrap()];
        assert_eq!(r.shape, BlockShape::BlockArrow(vec![ArrowDir::Right]));
        assert_eq!(r.label, "Label");
        let b = &d.blocks[d.lookup("both").unwrap()];
        assert_eq!(
            b.shape,
            BlockShape::BlockArrow(vec![ArrowDir::X, ArrowDir::Down])
        );
    }

    #[test]
    fn nbsp_labels_become_blank() {
        let d = parse("block\n  ar<[\"&nbsp;&nbsp;\"]>(down)\n");
        let b = &d.blocks[d.lookup("ar").unwrap()];
        assert!(b.label.trim().is_empty());
    }

    #[test]
    fn styling_statements_are_ignored() {
        let d = parse(
            "block\n  A space B\n  A-->B\n  classDef blue fill:#6e6ce6,stroke:#333;\n  class A blue\n  style B fill:#bbf,stroke:#f66\n",
        );
        assert_eq!(d.edges.len(), 1);
        assert_eq!(d.blocks[d.root()].children.len(), 3);
    }

    #[test]
    fn comments_and_blank_lines_tolerated() {
        let d = parse("block\n\n  %% a comment\n  a b %% trailing\n");
        assert_eq!(d.blocks[d.root()].children.len(), 2);
    }

    #[test]
    fn edge_to_composite() {
        let d = parse("block\n  columns 1\n  block:ID\n    A\n  end\n  space\n  D\n  ID --> D\n");
        assert_eq!(d.edges.len(), 1);
        assert_eq!(d.edges[0].from, "ID");
    }

    #[test]
    fn doc_intro_example_parses() {
        let d = parse(
            "block\ncolumns 1\n  db((\"DB\"))\n  blockArrowId6<[\"&nbsp;&nbsp;&nbsp;\"]>(down)\n  block:ID\n    A\n    B[\"A wide one in the middle\"]\n    C\n  end\n  space\n  D\n  ID --> D\n  C --> D\n  style B fill:#969,stroke:#333,stroke-width:4px\n",
        );
        assert_eq!(d.edges.len(), 2);
        assert!(d.lookup("db").is_some());
        assert!(d.lookup("blockArrowId6").is_some());
        let id = d.lookup("ID").unwrap();
        assert_eq!(d.blocks[id].children.len(), 3);
    }
}
