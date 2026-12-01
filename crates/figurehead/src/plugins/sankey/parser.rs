//! Sankey diagram parser
//!
//! Parses the mermaid `sankey` grammar: a `sankey`/`sankey-beta` header line
//! followed by RFC4180 CSV rows with exactly three columns:
//!
//! ```text
//! sankey-beta
//! source,target,value
//! "quoted, source",target,3.5
//! ```
//!
//! Quoted fields may contain commas; `""` escapes a quote inside a quoted
//! field. Blank lines, `%%` comments, `\r\n` endings, indentation, and YAML
//! frontmatter are tolerated.

use super::database::SankeyDiagram;
use crate::core::Source;
use crate::plugins::pie::content_lines;
use anyhow::{anyhow, bail, Result};
use chumsky::prelude::*;
use tracing::{debug, span, trace, Level};

const KEYWORDS: &[&str] = &["sankey", "sankey-beta"];

/// Chumsky-based parser for sankey markup
pub struct SankeyParser;

impl SankeyParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse sankey markup into a [`SankeyDiagram`]
    pub fn parse(&self, input: &str) -> Result<SankeyDiagram> {
        let parse_span = span!(Level::INFO, "parse_sankey", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting sankey parsing");

        let source = Source::new(input);
        let mut lines = content_lines(&source).map(|line| (line.number, line.text));

        let (header_no, header) = lines
            .next()
            .ok_or_else(|| anyhow!("Empty input: expected 'sankey' header"))?;
        let keyword = header.split_whitespace().next().unwrap_or("");
        if !KEYWORDS.contains(&keyword) {
            bail!(
                "Line {}: expected 'sankey' or 'sankey-beta' header, found '{}'",
                header_no,
                header
            );
        }
        let rest = header[keyword.len()..].trim();
        if !rest.is_empty() {
            bail!(
                "Line {}: unexpected text after '{}' header: '{}'",
                header_no,
                keyword,
                rest
            );
        }

        let mut diagram = SankeyDiagram::new();
        for (line_no, line) in lines {
            let fields = csv_row_parser()
                .parse(line)
                .into_result()
                .map_err(|_| anyhow!("Line {}: invalid CSV row: '{}'", line_no, line))?;
            if fields.len() != 3 {
                bail!(
                    "Line {}: sankey rows must have exactly 3 columns (source,target,value), found {}",
                    line_no,
                    fields.len()
                );
            }
            let source = fields[0].trim().to_string();
            let target = fields[1].trim().to_string();
            let value_text = fields[2].trim();
            let value: f64 = value_text.parse().map_err(|_| {
                anyhow!(
                    "Line {}: invalid flow value '{}' (expected a number)",
                    line_no,
                    value_text
                )
            })?;
            if !value.is_finite() || value < 0.0 {
                bail!(
                    "Line {}: flow value must be a non-negative number, found '{}'",
                    line_no,
                    value_text
                );
            }
            if source.is_empty() || target.is_empty() {
                bail!("Line {}: source and target must not be empty", line_no);
            }
            trace!(source = %source, target = %target, value, "Parsed sankey link");
            diagram.add_link(source, target, value);
        }

        debug!(link_count = diagram.links.len(), "Sankey parsing completed");
        Ok(diagram)
    }
}

impl Default for SankeyParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Chumsky parser for one RFC4180 CSV row (comma-separated, quote-aware)
fn csv_row_parser<'src>() -> impl Parser<'src, &'src str, Vec<String>> {
    let quoted = just('"')
        .ignore_then(
            choice((just("\"\"").to('"'), none_of('"')))
                .repeated()
                .collect::<String>(),
        )
        .then_ignore(just('"'));
    let unquoted = none_of(",").repeated().collect::<String>();
    // A field is quoted (possibly padded with spaces) or a raw unquoted run.
    let field = just(' ')
        .repeated()
        .ignore_then(quoted)
        .then_ignore(just(' ').repeated())
        .or(unquoted);
    field
        .separated_by(just(','))
        .collect::<Vec<String>>()
        .then_ignore(end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_rows() {
        let d = SankeyParser::new()
            .parse("sankey-beta\nA,B,10\nB,C,5.5\n")
            .unwrap();
        assert_eq!(d.links.len(), 2);
        assert_eq!(d.links[0].source, "A");
        assert_eq!(d.links[0].target, "B");
        assert_eq!(d.links[0].value, 10.0);
        assert_eq!(d.links[1].value, 5.5);
    }

    #[test]
    fn accepts_plain_sankey_header() {
        assert!(SankeyParser::new().parse("sankey\nA,B,1\n").is_ok());
    }

    #[test]
    fn quoted_fields_with_commas_and_escaped_quotes() {
        let d = SankeyParser::new()
            .parse("sankey-beta\n\"Pumped heat, stored\",\"He said \"\"hi\"\"\",7\n")
            .unwrap();
        assert_eq!(d.links[0].source, "Pumped heat, stored");
        assert_eq!(d.links[0].target, "He said \"hi\"");
    }

    #[test]
    fn labels_with_spaces_and_apostrophes() {
        let d = SankeyParser::new()
            .parse("sankey\nAgricultural 'waste',Bio-conversion,124.729\n")
            .unwrap();
        assert_eq!(d.links[0].source, "Agricultural 'waste'");
        assert_eq!(d.links[0].target, "Bio-conversion");
    }

    #[test]
    fn blank_lines_and_comments_tolerated() {
        let d = SankeyParser::new()
            .parse("sankey-beta\n\n%% comment\nA,B,1\n\nB,C,2\n")
            .unwrap();
        assert_eq!(d.links.len(), 2);
    }

    #[test]
    fn crlf_and_indentation() {
        let d = SankeyParser::new()
            .parse("sankey-beta\r\n  A,B,1\r\n")
            .unwrap();
        assert_eq!(d.links.len(), 1);
    }

    #[test]
    fn frontmatter_is_skipped() {
        let d = SankeyParser::new()
            .parse("---\ntitle: Flows\n---\nsankey-beta\nA,B,1\n")
            .unwrap();
        assert_eq!(d.links.len(), 1);
    }

    #[test]
    fn wrong_column_count_is_error() {
        assert!(SankeyParser::new().parse("sankey-beta\nA,B\n").is_err());
        assert!(SankeyParser::new().parse("sankey-beta\nA,B,1,2\n").is_err());
    }

    #[test]
    fn invalid_value_is_error() {
        assert!(SankeyParser::new().parse("sankey-beta\nA,B,ten\n").is_err());
        assert!(SankeyParser::new().parse("sankey-beta\nA,B,-3\n").is_err());
    }

    #[test]
    fn missing_header_is_error() {
        assert!(SankeyParser::new().parse("A,B,1\n").is_err());
        assert!(SankeyParser::new().parse("").is_err());
    }

    #[test]
    fn garbage_after_header_is_error() {
        assert!(SankeyParser::new()
            .parse("sankey nonsense\nA,B,1\n")
            .is_err());
    }
}
