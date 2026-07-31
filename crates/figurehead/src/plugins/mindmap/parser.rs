//! Line/indent-based parser for mermaid mindmap markup
//!
//! Mindmaps are not a token grammar in mermaid: each line is a node whose
//! depth is defined by its indentation relative to previous lines. This
//! parser mirrors the jison lexer in
//! `mermaid/packages/mermaid/src/diagrams/mindmap/parser/mindmap.jison`.

use crate::core::wrap_label;
use thiserror::Error;
use tracing::{debug, span, trace, Level};

/// Maximum label width before wrapping (mermaid wraps markdown strings)
const MAX_LABEL_WIDTH: usize = 40;

/// Parse errors for mindmap markup
#[derive(Debug, Error)]
pub enum MindmapParseError {
    /// Input does not begin with the `mindmap` keyword
    #[error("mindmap diagram must start with the 'mindmap' keyword")]
    MissingHeader,
    /// A shaped node was opened but never closed
    #[error("line {line}: unclosed {shape} node (expected {expected:?})")]
    UnclosedNode {
        /// 1-based source line
        line: usize,
        /// Human name of the shape
        shape: &'static str,
        /// The closing delimiter that was expected
        expected: &'static str,
    },
    /// A markdown string (`"` + backtick) was never terminated
    #[error("line {line}: unterminated markdown string")]
    UnterminatedMarkdownString {
        /// 1-based source line
        line: usize,
    },
    /// An unexpected delimiter was found
    #[error("line {line}: unexpected {found:?} in node text")]
    UnexpectedDelimiter {
        /// 1-based source line
        line: usize,
        /// The offending character
        found: char,
    },
}

/// Shape of a mindmap node, mirroring mermaid's `nodeType`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeShape {
    /// Bare text, no border
    Default,
    /// `id[text]`
    Square,
    /// `id(text)`
    Rounded,
    /// `id((text))`
    Circle,
    /// `id))text((`
    Bang,
    /// `id)text(`
    Cloud,
    /// `id{{text}}`
    Hexagon,
}

impl NodeShape {
    fn name(&self) -> &'static str {
        match self {
            NodeShape::Default => "default",
            NodeShape::Square => "square",
            NodeShape::Rounded => "rounded",
            NodeShape::Circle => "circle",
            NodeShape::Bang => "bang",
            NodeShape::Cloud => "cloud",
            NodeShape::Hexagon => "hexagon",
        }
    }
}

/// One parsed node statement
#[derive(Debug, Clone)]
pub struct ParsedStatement {
    /// Raw indentation (whitespace character count before the node text)
    pub indent: usize,
    /// Node id (equals the label text when no shape was given)
    pub id: String,
    /// Label lines after quote/markdown/`<br>` processing and wrapping
    pub label: Vec<String>,
    /// Node shape
    pub shape: NodeShape,
}

/// Parser for mindmap markup
#[derive(Debug, Default)]
pub struct MindmapParser;

impl MindmapParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse mindmap markup into a list of node statements.
    ///
    /// Tolerates `%%` comments, blank lines, CRLF line endings, and a YAML
    /// frontmatter block. Icon (`::icon(...)`) and class (`:::name`)
    /// decorations are parsed and ignored.
    pub fn parse(&self, input: &str) -> Result<Vec<ParsedStatement>, MindmapParseError> {
        let parse_span = span!(Level::INFO, "parse_mindmap", input_len = input.len());
        let _enter = parse_span.enter();

        let lines: Vec<&str> = input.lines().map(|l| l.trim_end_matches('\r')).collect();
        let mut i = skip_frontmatter(&lines);

        // Locate the `mindmap` header (skipping blank/comment lines).
        let mut header_rest: Option<(usize, &str)> = None;
        loop {
            let Some(line) = lines.get(i) else {
                return Err(MindmapParseError::MissingHeader);
            };
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("%%") {
                i += 1;
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower == "mindmap" {
                i += 1;
                break;
            }
            if let Some(rest) = lower.strip_prefix("mindmap") {
                if rest.starts_with(char::is_whitespace) {
                    // Node on the same line as the header, e.g. `mindmap root((x))`
                    let raw_rest = &trimmed["mindmap".len()..];
                    header_rest = Some((i + 1, raw_rest));
                    i += 1;
                    break;
                }
            }
            return Err(MindmapParseError::MissingHeader);
        }

        let mut statements = Vec::new();

        if let Some((line_no, rest)) = header_rest {
            if !rest.trim().is_empty() {
                let indent = leading_whitespace(rest);
                let (stmt, consumed) =
                    self.parse_statement_line(rest, indent, line_no, &lines, i)?;
                i += consumed;
                if let Some(stmt) = stmt {
                    statements.push(stmt);
                }
            }
        }

        while i < lines.len() {
            let line_no = i + 1;
            let line = lines[i];
            let trimmed = line.trim();
            i += 1;
            if trimmed.is_empty() || trimmed.starts_with("%%") {
                continue;
            }
            if trimmed.starts_with(":::") || trimmed.starts_with("::icon(") {
                // Decoration for the previous node: parse-and-ignore.
                trace!(decoration = %trimmed, "Ignoring node decoration");
                continue;
            }
            let indent = leading_whitespace(line);
            let (stmt, consumed) = self.parse_statement_line(line, indent, line_no, &lines, i)?;
            i += consumed;
            if let Some(stmt) = stmt {
                statements.push(stmt);
            }
        }

        debug!(node_count = statements.len(), "Mindmap parsing completed");
        Ok(statements)
    }

    /// Parse a single node statement. Markdown strings may span multiple
    /// source lines; returns the number of extra lines consumed.
    fn parse_statement_line(
        &self,
        line: &str,
        indent: usize,
        line_no: usize,
        lines: &[&str],
        next_index: usize,
    ) -> Result<(Option<ParsedStatement>, usize), MindmapParseError> {
        let mut text = line.trim().to_string();
        let mut consumed = 0usize;

        loop {
            match parse_node_text(&text, line_no) {
                Ok(node) => {
                    trace!(
                        node_id = %node.id,
                        node_shape = node.shape.name(),
                        indent,
                        "Parsed node"
                    );
                    return Ok((
                        Some(ParsedStatement {
                            indent,
                            id: node.id,
                            label: node.label,
                            shape: node.shape,
                        }),
                        consumed,
                    ));
                }
                Err(MindmapParseError::UnterminatedMarkdownString { .. }) => {
                    // The markdown string continues on the next source line.
                    match lines.get(next_index + consumed) {
                        Some(next_line) => {
                            text.push('\n');
                            text.push_str(next_line.trim_end_matches('\r'));
                            consumed += 1;
                        }
                        None => {
                            return Err(MindmapParseError::UnterminatedMarkdownString {
                                line: line_no,
                            })
                        }
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// A node parsed from statement text (before indentation handling)
struct RawNode {
    id: String,
    label: Vec<String>,
    shape: NodeShape,
}

/// Parse the text of a node statement: `id`, `id[label]`, `((label))`, ...
fn parse_node_text(text: &str, line_no: usize) -> Result<RawNode, MindmapParseError> {
    // Find the first shape delimiter character (mermaid's NODE_ID token is
    // any run of characters excluding `(`, `[`, `)`, `{`, `}`).
    let delim_pos = text.find(['(', '[', ')', '{', '}']);

    let Some(pos) = delim_pos else {
        // Bare node: id and label are the text itself.
        let label_text = text.trim().to_string();
        return Ok(RawNode {
            id: label_text.clone(),
            label: make_label(&label_text, false),
            shape: NodeShape::Default,
        });
    };

    let id = text[..pos].trim().to_string();
    let rest = &text[pos..];

    let (shape, open_len, close): (NodeShape, usize, &'static str) = if rest.starts_with("((") {
        (NodeShape::Circle, 2, "))")
    } else if rest.starts_with("))") {
        (NodeShape::Bang, 2, "((")
    } else if rest.starts_with("{{") {
        (NodeShape::Hexagon, 2, "}}")
    } else if rest.starts_with('[') {
        (NodeShape::Square, 1, "]")
    } else if rest.starts_with('(') {
        (NodeShape::Rounded, 1, ")")
    } else if rest.starts_with(')') {
        (NodeShape::Cloud, 1, "(")
    } else {
        // A lone `{` or `}` — mermaid's lexer has no rule for these.
        return Err(MindmapParseError::UnexpectedDelimiter {
            line: line_no,
            found: rest.chars().next().unwrap_or('{'),
        });
    };

    let content = &rest[open_len..];

    // Quoted content: plain `"..."` or markdown `"`...`"` strings.
    let (inner, markdown, after_content) = if let Some(q) = content.strip_prefix("\"`") {
        match q.find("`\"") {
            Some(end) => (&q[..end], true, &q[end + 2..]),
            None => {
                return Err(MindmapParseError::UnterminatedMarkdownString { line: line_no });
            }
        }
    } else if let Some(q) = content.strip_prefix('"') {
        match q.find('"') {
            Some(end) => (&q[..end], false, &q[end + 1..]),
            None => {
                // Treat an unterminated plain quote as literal content.
                (content, false, "")
            }
        }
    } else {
        match content.find(close) {
            Some(end) => (&content[..end], false, &content[end..]),
            None => {
                return Err(MindmapParseError::UnclosedNode {
                    line: line_no,
                    shape: shape.name(),
                    expected: close,
                });
            }
        }
    };

    // For quoted content, verify the closing delimiter follows; anything
    // after the close (e.g. `:::class` or `::icon(...)`) is ignored.
    if (markdown || after_content.len() != content.len()) && !after_content.starts_with(close) {
        // Quoted string not immediately followed by the shape close: be
        // tolerant only if the close appears later; otherwise error.
        if !after_content.contains(close) {
            return Err(MindmapParseError::UnclosedNode {
                line: line_no,
                shape: shape.name(),
                expected: close,
            });
        }
    }

    let label = make_label(inner, markdown);
    let id = if id.is_empty() {
        label.first().cloned().unwrap_or_default()
    } else {
        id
    };

    Ok(RawNode { id, label, shape })
}

/// Convert raw label text into display lines: handle `<br>` tags, markdown
/// bold/italic markers, and wrap long lines.
fn make_label(text: &str, markdown: bool) -> Vec<String> {
    let mut s = replace_br_tags(text);
    if markdown {
        s = s.replace("**", "").replace('*', "");
    }
    let mut lines: Vec<String> = s
        .split('\n')
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .flat_map(|l| wrap_label(&l, MAX_LABEL_WIDTH))
        .collect();
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Replace `<br>`, `<br/>`, and `<br />` (case-insensitive) with newlines
fn replace_br_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.to_ascii_lowercase().find("<br") {
        let after = &rest[pos + 3..];
        let close = after.find('>');
        // Only treat as a break tag if the remainder up to `>` is `/` or ` /`
        match close {
            Some(c) if after[..c].trim() == "/" || after[..c].trim().is_empty() => {
                out.push_str(&rest[..pos]);
                out.push('\n');
                rest = &after[c + 1..];
            }
            _ => {
                out.push_str(&rest[..pos + 3]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Count leading whitespace characters (mermaid counts characters, tab = 1)
fn leading_whitespace(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

/// Skip a YAML frontmatter block (`---` ... `---`) at the top of the input,
/// returning the index of the first line after it.
fn skip_frontmatter(lines: &[&str]) -> usize {
    let mut i = 0;
    while i < lines.len() && lines[i].trim().is_empty() {
        i += 1;
    }
    if i < lines.len() && lines[i].trim() == "---" {
        let mut j = i + 1;
        while j < lines.len() {
            if lines[j].trim() == "---" {
                return j + 1;
            }
            j += 1;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Vec<ParsedStatement> {
        MindmapParser::new().parse(input).unwrap()
    }

    #[test]
    fn parses_simple_tree() {
        let stmts = parse("mindmap\nRoot\n    A\n      B\n      C\n");
        assert_eq!(stmts.len(), 4);
        assert_eq!(stmts[0].indent, 0);
        assert_eq!(stmts[1].indent, 4);
        assert_eq!(stmts[2].indent, 6);
        assert_eq!(stmts[0].label, vec!["Root"]);
    }

    #[test]
    fn parses_all_shapes() {
        let stmts = parse(
            "mindmap\n  r((c))\n    a[sq]\n    b(rd)\n    c))bg((\n    d)cl(\n    e{{hx}}\n    f\n",
        );
        let shapes: Vec<NodeShape> = stmts.iter().map(|s| s.shape).collect();
        assert_eq!(
            shapes,
            vec![
                NodeShape::Circle,
                NodeShape::Square,
                NodeShape::Rounded,
                NodeShape::Bang,
                NodeShape::Cloud,
                NodeShape::Hexagon,
                NodeShape::Default,
            ]
        );
        assert_eq!(stmts[0].label, vec!["c"]);
        assert_eq!(stmts[3].label, vec!["bg"]);
        assert_eq!(stmts[4].label, vec!["cl"]);
    }

    #[test]
    fn ignores_decorations() {
        let stmts = parse("mindmap\nRoot\n  A\n  ::icon(fa fa-book)\n  :::urgent large\n  B\n");
        assert_eq!(stmts.len(), 3);
    }

    #[test]
    fn header_may_carry_first_node() {
        let stmts = parse("mindmap root((x))\n  A\n");
        assert_eq!(stmts.len(), 2);
        assert_eq!(stmts[0].label, vec!["x"]);
        assert_eq!(stmts[0].indent, 1);
        assert_eq!(stmts[1].indent, 2);
    }

    #[test]
    fn multiline_markdown_string() {
        let stmts = parse("mindmap\n  id1[\"`**Bold** line\nsecond line`\"]\n");
        assert_eq!(stmts.len(), 1);
        assert_eq!(stmts[0].label, vec!["Bold line", "second line"]);
    }

    #[test]
    fn br_tags_become_lines() {
        let stmts = parse("mindmap\n  a<br/>b<br>c<br />d\n");
        assert_eq!(stmts[0].label, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn unclosed_shape_is_error() {
        let err = MindmapParser::new()
            .parse("mindmap\n  a[oops\n")
            .unwrap_err();
        assert!(matches!(err, MindmapParseError::UnclosedNode { .. }));
    }

    #[test]
    fn missing_header_is_error() {
        let err = MindmapParser::new().parse("flowchart LR\n").unwrap_err();
        assert!(matches!(err, MindmapParseError::MissingHeader));
    }

    #[test]
    fn long_labels_wrap() {
        let stmts =
            parse("mindmap\n  British popular psychology author Tony Buzan and more words here\n");
        assert!(stmts[0].label.len() > 1);
    }
}
