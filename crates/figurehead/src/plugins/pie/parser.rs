//! Pie chart parser
//!
//! Parses the mermaid `pie` grammar:
//!
//! ```text
//! pie [showData] [title <text>]
//!     "Label" : <positive number>
//! ```
//!
//! Comments (`%%`), blank lines, `\r\n` endings, indentation, YAML frontmatter,
//! and accessibility statements (`accTitle`/`accDescr`) are all tolerated.

use super::database::PieChart;
use crate::core::chumsky_utils::inline_whitespace;
use anyhow::{anyhow, bail, Result};
use chumsky::prelude::*;
use tracing::{debug, span, trace, Level};

/// Chumsky-based parser for pie chart markup
pub struct PieParser;

impl PieParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse pie markup into a [`PieChart`]
    pub fn parse(&self, input: &str) -> Result<PieChart> {
        let parse_span = span!(Level::INFO, "parse_pie", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting pie parsing");

        let mut chart = PieChart::new();
        let mut lines = content_lines(input).into_iter().peekable();

        // Header line: pie [showData] [title <text>]
        let (header_no, header) = lines
            .next()
            .ok_or_else(|| anyhow!("Empty input: expected 'pie' header"))?;
        let rest = header
            .strip_prefix("pie")
            .filter(|r| r.is_empty() || r.starts_with(char::is_whitespace))
            .ok_or_else(|| {
                anyhow!(
                    "Line {}: expected 'pie' header, found '{}'",
                    header_no,
                    header
                )
            })?
            .trim();
        let rest = match rest.strip_prefix("showData") {
            Some(r) if r.is_empty() || r.starts_with(char::is_whitespace) => {
                chart.show_data = true;
                r.trim()
            }
            _ => rest,
        };
        if let Some(title) = parse_title(rest) {
            chart.title = Some(title);
        } else if !rest.is_empty() {
            bail!(
                "Line {}: unexpected text after 'pie' header: '{}'",
                header_no,
                rest
            );
        }

        let mut in_acc_block = false;

        for (line_no, line) in lines {
            if in_acc_block {
                if line.contains('}') {
                    in_acc_block = false;
                }
                continue;
            }
            if let Some(title) = parse_title(&line) {
                chart.title = Some(title);
                continue;
            }
            if let Some(rest) = strip_acc_statement(&line) {
                if rest.trim_start().starts_with('{') && !rest.contains('}') {
                    in_acc_block = true;
                }
                continue;
            }
            if line == "showData" {
                // Lenient: mermaid only allows showData on the header line,
                // but accepting it here is harmless.
                chart.show_data = true;
                continue;
            }
            match section_parser().parse(line.as_str()).into_result() {
                Ok((label, value)) => {
                    if value < 0.0 {
                        bail!(
                            "Line {}: negative value {} for slice \"{}\" is not allowed",
                            line_no,
                            value,
                            label
                        );
                    }
                    trace!(label = %label, value, "Parsed pie slice");
                    chart.add_slice(label, value);
                }
                Err(_) => {
                    bail!("Line {}: invalid pie statement: '{}'", line_no, line);
                }
            }
        }

        debug!(
            slice_count = chart.slices.len(),
            show_data = chart.show_data,
            "Pie parsing completed"
        );
        Ok(chart)
    }
}

impl Default for PieParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Chumsky parser for a `"label" : value` section line
fn section_parser<'src>() -> impl Parser<'src, &'src str, (String, f64)> {
    let label = just('"')
        .ignore_then(none_of('"').repeated().collect::<String>())
        .then_ignore(just('"'));
    let number = just('-')
        .or_not()
        .then(text::digits(10))
        .then(just('.').then(text::digits(10)).or_not())
        .to_slice()
        .map(|s: &str| s.parse::<f64>().unwrap_or(f64::NAN));
    label
        .then_ignore(inline_whitespace())
        .then_ignore(just(':'))
        .then_ignore(inline_whitespace())
        .then(number)
        .then_ignore(inline_whitespace())
        .then_ignore(end())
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

/// Extract meaningful content lines from raw markup.
///
/// Handles `\r\n`, indentation, blank lines, `%%` comment lines, inline `%%`
/// comments (quote-aware), and a leading YAML frontmatter block delimited by
/// `---` lines. Returns `(1-based line number, trimmed content)` pairs.
pub(crate) fn content_lines(input: &str) -> Vec<(usize, String)> {
    let mut result = Vec::new();
    let mut in_frontmatter = false;
    let mut seen_content = false;

    for (idx, raw) in input.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim_end_matches('\r').trim();

        if in_frontmatter {
            if trimmed == "---" {
                in_frontmatter = false;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            continue;
        }
        if !seen_content && trimmed == "---" {
            in_frontmatter = true;
            continue;
        }

        let stripped = strip_inline_comment(trimmed).trim().to_string();
        if stripped.is_empty() {
            continue;
        }
        seen_content = true;
        result.push((line_no, stripped));
    }
    result
}

/// Remove a trailing `%% ...` comment, ignoring `%%` inside quoted strings
fn strip_inline_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut prev_percent = false;
    for (byte_idx, ch) in line.char_indices() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                prev_percent = false;
            }
            '%' if !in_quotes => {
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
    fn parses_basic_chart() {
        let chart = PieParser::new()
            .parse("pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n")
            .unwrap();
        assert_eq!(chart.title.as_deref(), Some("Pets"));
        assert_eq!(chart.slices.len(), 2);
        assert_eq!(chart.slices[0].label, "Dogs");
        assert_eq!(chart.slices[0].value, 386.0);
    }

    #[test]
    fn show_data_flag_on_header() {
        let chart = PieParser::new()
            .parse("pie showData\n  \"A\" : 1\n")
            .unwrap();
        assert!(chart.show_data);
    }

    #[test]
    fn show_data_with_title_on_header() {
        let chart = PieParser::new()
            .parse("pie showData title Everything\n  \"A\" : 1\n")
            .unwrap();
        assert!(chart.show_data);
        assert_eq!(chart.title.as_deref(), Some("Everything"));
    }

    #[test]
    fn rejects_garbage_after_header() {
        assert!(PieParser::new().parse("pie nonsense here\n").is_err());
    }

    #[test]
    fn decimal_values() {
        let chart = PieParser::new().parse("pie\n  \"A\" : 42.96\n").unwrap();
        assert_eq!(chart.slices[0].value, 42.96);
    }

    #[test]
    fn negative_value_is_error() {
        assert!(PieParser::new().parse("pie\n  \"A\" : -1\n").is_err());
    }

    #[test]
    fn label_keyword_lookalikes_do_not_confuse() {
        // 'titles' should not be treated as a title statement
        assert!(PieParser::new().parse("pie\n  titles xyz\n").is_err());
    }

    #[test]
    fn inline_comment_stripping_is_quote_aware() {
        assert_eq!(strip_inline_comment("\"a %% b\" : 1"), "\"a %% b\" : 1");
        assert_eq!(strip_inline_comment("\"a\" : 1 %% note"), "\"a\" : 1 ");
    }

    #[test]
    fn frontmatter_is_skipped() {
        let lines = content_lines("---\ntitle: x\n---\npie\n");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].1, "pie");
    }
}
