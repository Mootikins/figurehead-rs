//! Treemap parser
//!
//! Parses the mermaid `treemap-beta` grammar (langium:
//! `packages/parser/src/language/treemap/treemap.langium`):
//!
//! ```text
//! treemap-beta
//! "Section"
//!     "Leaf": 12
//!     "Other Leaf": 34:::className
//! classDef className fill:red;
//! ```
//!
//! Hierarchy is defined by indentation (like mindmap). Sections are quoted
//! names without a value; leaves are quoted names followed by `:` (or `,`)
//! and a number. `:::class` selectors and `classDef` statements are parsed
//! and ignored (terminal-meaningless). Comments (`%%`), blank lines, CRLF,
//! and YAML frontmatter are tolerated.

use crate::core::chumsky_utils::inline_whitespace;
use anyhow::{bail, Result};
use chumsky::prelude::*;
use tracing::{debug, span, trace, Level};

/// One parsed treemap row
#[derive(Debug, Clone, PartialEq)]
pub struct TreemapRow {
    /// Indentation level (leading whitespace character count, mermaid's rule)
    pub indent: usize,
    /// Node name (quotes removed)
    pub name: String,
    /// Leaf value; `None` for section nodes
    pub value: Option<f64>,
}

/// Result of parsing a treemap document
#[derive(Debug, Default)]
pub struct ParsedTreemap {
    /// Diagram title from a `title` statement
    pub title: Option<String>,
    /// Rows in source order
    pub rows: Vec<TreemapRow>,
}

/// Parser for treemap markup
#[derive(Debug, Default)]
pub struct TreemapParser;

const HEADER_KEYWORDS: &[&str] = &["treemap-beta", "treemap"];

impl TreemapParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse treemap markup into rows plus title
    pub fn parse(&self, input: &str) -> Result<ParsedTreemap> {
        let parse_span = span!(Level::INFO, "parse_treemap", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting treemap parsing");

        let lines: Vec<&str> = input.lines().map(|l| l.trim_end_matches('\r')).collect();
        let mut i = skip_frontmatter(&lines);

        // Locate the header line.
        let mut found_header = false;
        while let Some(line) = lines.get(i) {
            let trimmed = line.trim();
            i += 1;
            if trimmed.is_empty() || trimmed.starts_with("%%") {
                continue;
            }
            let word = trimmed.split_whitespace().next().unwrap_or("");
            if HEADER_KEYWORDS.contains(&word) {
                found_header = true;
                break;
            }
            bail!(
                "Line {}: treemap diagram must start with 'treemap-beta' (found '{}')",
                i,
                trimmed
            );
        }
        if !found_header {
            bail!("Empty input: expected 'treemap-beta' header");
        }

        let mut parsed = ParsedTreemap::default();
        let mut in_acc_block = false;

        for (offset, raw) in lines[i..].iter().enumerate() {
            let line_no = i + offset + 1;
            let line = strip_inline_comment(raw);
            let trimmed = line.trim();
            if in_acc_block {
                if trimmed.contains('}') {
                    in_acc_block = false;
                }
                continue;
            }
            if trimmed.is_empty() || trimmed.starts_with("%%") {
                continue;
            }
            // title / accTitle / accDescr statements
            if let Some(rest) = parse_title(trimmed) {
                parsed.title = Some(rest);
                continue;
            }
            if let Some(rest) = strip_acc_statement(trimmed) {
                if rest.trim_start().starts_with('{') && !rest.contains('}') {
                    in_acc_block = true;
                }
                continue;
            }
            // classDef statements: parse-and-ignore
            if is_class_def(trimmed) {
                trace!(line = line_no, "Ignoring classDef statement");
                continue;
            }

            let indent = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            match item_parser().parse(trimmed).into_result() {
                Ok((_, Some(v))) if v.is_nan() => {
                    bail!("Line {}: invalid number in: '{}'", line_no, trimmed);
                }
                Ok((name, value)) => {
                    trace!(
                        node_name = %name,
                        node_value = ?value,
                        indent,
                        "Parsed treemap row"
                    );
                    parsed.rows.push(TreemapRow {
                        indent,
                        name,
                        value,
                    });
                }
                Err(_) => {
                    bail!("Line {}: invalid treemap statement: '{}'", line_no, trimmed);
                }
            }
        }

        debug!(
            row_count = parsed.rows.len(),
            has_title = parsed.title.is_some(),
            "Treemap parsing completed"
        );
        Ok(parsed)
    }
}

/// Chumsky parser for one item line: `"name"` or `"name": value`,
/// each optionally followed by `:::classSelector`.
fn item_parser<'src>() -> impl Parser<'src, &'src str, (String, Option<f64>)> {
    let dquoted = just('"')
        .ignore_then(none_of('"').repeated().collect::<String>())
        .then_ignore(just('"'));
    let squoted = just('\'')
        .ignore_then(none_of('\'').repeated().collect::<String>())
        .then_ignore(just('\''));
    let name = dquoted.or(squoted);

    // NUMBER2: /[0-9_\.\,]+/ — mermaid strips commas before parseFloat.
    // Unparseable digit soup (e.g. "1.2.3") becomes NaN and is rejected by
    // the caller as an invalid statement.
    let number = one_of("0123456789_.,")
        .repeated()
        .at_least(1)
        .collect::<String>()
        .map(|s: String| s.replace([',', '_'], "").parse::<f64>().unwrap_or(f64::NAN));

    let class_selector = just(":::").ignore_then(
        any()
            .filter(|c: &char| c.is_ascii_alphanumeric() || *c == '_')
            .repeated()
            .at_least(1)
            .ignored(),
    );

    // Leaf: name (":" | ",") value [:::class]
    let leaf = name
        .clone()
        .then_ignore(inline_whitespace())
        .then_ignore(one_of(":,"))
        .then_ignore(inline_whitespace())
        .then(number)
        .then_ignore(inline_whitespace())
        .then_ignore(class_selector.clone().or_not())
        .then_ignore(inline_whitespace())
        .then_ignore(end())
        .map(|(n, v)| (n, Some(v)));

    // Section: name [:::class]
    let section = name
        .then_ignore(inline_whitespace())
        .then_ignore(class_selector.or_not())
        .then_ignore(inline_whitespace())
        .then_ignore(end())
        .map(|n| (n, None));

    leaf.or(section)
}

/// Detect a `classDef name styles;` statement
fn is_class_def(line: &str) -> bool {
    line.strip_prefix("classDef")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// Parse a `title <text>` statement, returning the title text
fn parse_title(line: &str) -> Option<String> {
    let rest = line.strip_prefix("title")?;
    if rest.is_empty() {
        return Some(String::new());
    }
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim().to_string())
}

/// Detect `accTitle:` / `accDescr:` / `accDescr {` statements (parse-and-ignore)
fn strip_acc_statement(line: &str) -> Option<&str> {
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

/// Skip a leading YAML frontmatter block, returning the first body line index
fn skip_frontmatter(lines: &[&str]) -> usize {
    let mut i = 0;
    while lines.get(i).is_some_and(|l| l.trim().is_empty()) {
        i += 1;
    }
    if lines.get(i).map(|l| l.trim()) != Some("---") {
        return 0;
    }
    let mut j = i + 1;
    while let Some(line) = lines.get(j) {
        if line.trim() == "---" {
            return j + 1;
        }
        j += 1;
    }
    0
}

/// Remove a trailing `%% ...` comment, ignoring `%%` inside quoted strings
fn strip_inline_comment(line: &str) -> &str {
    let mut in_dquotes = false;
    let mut in_squotes = false;
    let mut prev_percent = false;
    for (byte_idx, ch) in line.char_indices() {
        match ch {
            '"' if !in_squotes => {
                in_dquotes = !in_dquotes;
                prev_percent = false;
            }
            '\'' if !in_dquotes => {
                in_squotes = !in_squotes;
                prev_percent = false;
            }
            '%' if !in_dquotes && !in_squotes => {
                if prev_percent {
                    return &line[..byte_idx - 1];
                }
                prev_percent = true;
            }
            _ => prev_percent = false,
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_hierarchy() {
        let parsed = TreemapParser::new()
            .parse("treemap-beta\n\"Section 1\"\n    \"Leaf 1.1\": 12\n")
            .unwrap();
        assert_eq!(parsed.rows.len(), 2);
        assert_eq!(parsed.rows[0].name, "Section 1");
        assert_eq!(parsed.rows[0].value, None);
        assert_eq!(parsed.rows[0].indent, 0);
        assert_eq!(parsed.rows[1].name, "Leaf 1.1");
        assert_eq!(parsed.rows[1].value, Some(12.0));
        assert_eq!(parsed.rows[1].indent, 4);
    }

    #[test]
    fn accepts_bare_treemap_keyword() {
        assert!(TreemapParser::new().parse("treemap\n\"A\": 1\n").is_ok());
    }

    #[test]
    fn rejects_missing_header() {
        assert!(TreemapParser::new().parse("\"A\": 1\n").is_err());
        assert!(TreemapParser::new().parse("").is_err());
    }

    #[test]
    fn comma_separator_and_grouped_number() {
        let parsed = TreemapParser::new()
            .parse("treemap-beta\n\"A\", 1,000\n")
            .unwrap();
        assert_eq!(parsed.rows[0].value, Some(1000.0));
    }

    #[test]
    fn decimal_values() {
        let parsed = TreemapParser::new()
            .parse("treemap-beta\n\"Company A\": 0.35\n")
            .unwrap();
        assert_eq!(parsed.rows[0].value, Some(0.35));
    }

    #[test]
    fn class_selectors_are_ignored() {
        let parsed = TreemapParser::new()
            .parse(
                "treemap-beta\n\"S\":::class1\n  \"L\": 20:::class1\nclassDef class1 fill:red;\n",
            )
            .unwrap();
        assert_eq!(parsed.rows.len(), 2);
        assert_eq!(parsed.rows[0].value, None);
        assert_eq!(parsed.rows[1].value, Some(20.0));
    }

    #[test]
    fn single_quoted_names() {
        let parsed = TreemapParser::new()
            .parse("treemap-beta\n'A': 5\n")
            .unwrap();
        assert_eq!(parsed.rows[0].name, "A");
    }

    #[test]
    fn title_and_acc_statements() {
        let parsed = TreemapParser::new()
            .parse(
                "treemap-beta\ntitle My Map\naccTitle: acc\naccDescr { multi\nline }\n\"A\": 1\n",
            )
            .unwrap();
        assert_eq!(parsed.title.as_deref(), Some("My Map"));
        assert_eq!(parsed.rows.len(), 1);
    }

    #[test]
    fn comments_blank_lines_and_crlf() {
        let parsed = TreemapParser::new()
            .parse("%% intro\r\ntreemap-beta\r\n\r\n\"A\": 1 %% trailing\r\n")
            .unwrap();
        assert_eq!(parsed.rows.len(), 1);
        assert_eq!(parsed.rows[0].value, Some(1.0));
    }

    #[test]
    fn frontmatter_is_skipped() {
        let parsed = TreemapParser::new()
            .parse("---\ntitle: X\n---\ntreemap-beta\n\"A\": 1\n")
            .unwrap();
        assert_eq!(parsed.rows.len(), 1);
    }

    #[test]
    fn invalid_statement_is_error() {
        assert!(TreemapParser::new()
            .parse("treemap-beta\nunquoted name\n")
            .is_err());
    }

    #[test]
    fn percent_inside_quotes_is_not_comment() {
        let parsed = TreemapParser::new()
            .parse("treemap-beta\n\"a %% b\": 1\n")
            .unwrap();
        assert_eq!(parsed.rows[0].name, "a %% b");
    }
}
