//! Packet diagram parser
//!
//! Parses the mermaid `packet` / `packet-beta` grammar:
//!
//! ```text
//! packet
//! title <text>
//! start-end: "Label"
//! start: "Label"
//! +bits: "Label"
//! ```
//!
//! Comments (`%%`, including inline), blank lines, `\r\n` endings,
//! indentation, YAML frontmatter, and accessibility statements are tolerated.

use super::database::{PacketDiagram, RawField};
use crate::core::chumsky_utils::inline_whitespace;
use crate::plugins::pie::content_lines;
use anyhow::{anyhow, bail, Result};
use chumsky::prelude::*;
use tracing::{debug, span, trace, Level};

/// Chumsky-based parser for packet diagram markup
pub struct PacketParser;

impl PacketParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse packet markup into a [`PacketDiagram`]
    pub fn parse(&self, input: &str) -> Result<PacketDiagram> {
        let parse_span = span!(Level::INFO, "parse_packet", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting packet parsing");

        let mut diagram = PacketDiagram::new();
        let mut lines = content_lines(input).into_iter();

        let (header_no, header) = lines
            .next()
            .ok_or_else(|| anyhow!("Empty input: expected 'packet' header"))?;
        let keyword = header.split_whitespace().next().unwrap_or("");
        if keyword != "packet" && keyword != "packet-beta" {
            bail!(
                "Line {}: expected 'packet' or 'packet-beta' header, found '{}'",
                header_no,
                header
            );
        }
        let rest = header[keyword.len()..].trim();
        if let Some(title) = parse_title(rest) {
            diagram.title = Some(title);
        } else if !rest.is_empty() {
            bail!(
                "Line {}: unexpected text after '{}' header: '{}'",
                header_no,
                keyword,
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
                diagram.title = Some(title);
                continue;
            }
            if let Some(rest) = strip_acc_statement(&line) {
                if rest.trim_start().starts_with('{') && !rest.contains('}') {
                    in_acc_block = true;
                }
                continue;
            }
            match field_parser().parse(line.as_str()).into_result() {
                Ok(raw) => {
                    trace!(line_no, ?raw, "Parsed packet field");
                    diagram.push_raw(raw, line_no)?;
                }
                Err(_) => {
                    bail!("Line {}: invalid packet statement: '{}'", line_no, line);
                }
            }
        }

        debug!(
            field_count = diagram.fields.len(),
            total_bits = diagram.last_bit().map(|b| b + 1).unwrap_or(0),
            "Packet parsing completed"
        );
        Ok(diagram)
    }
}

impl Default for PacketParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Chumsky parser for a single field line:
/// `start[-end]: "Label"` or `+bits: "Label"`
fn field_parser<'src>() -> impl Parser<'src, &'src str, RawField> {
    // digits() guarantees numeric input; overflow saturates to u64::MAX which
    // then fails contiguity validation with a clear error.
    let number = text::digits(10)
        .to_slice()
        .map(|s: &str| s.parse::<u64>().unwrap_or(u64::MAX));
    let label = just('"')
        .ignore_then(none_of('"').repeated().collect::<String>())
        .then_ignore(just('"'));

    let range = number
        .then(just('-').ignore_then(number).or_not())
        .map(|(start, end)| (Some(start), end, None));
    let bits = just('+')
        .ignore_then(number)
        .map(|bits| (None, None, Some(bits)));

    bits.or(range)
        .then_ignore(inline_whitespace())
        .then_ignore(just(':'))
        .then_ignore(inline_whitespace())
        .then(label)
        .then_ignore(inline_whitespace())
        .then_ignore(end())
        .map(|((start, range_end, bits), label)| match (start, bits) {
            (Some(start), _) => RawField::Range {
                start,
                end: range_end,
                label,
            },
            (None, Some(bits)) => RawField::Bits { bits, label },
            _ => unreachable!("parser produces either a range or a bit count"),
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_range_and_single_bit() {
        let d = PacketParser::new()
            .parse("packet\n0-15: \"Source Port\"\n16: \"Flag\"\n")
            .unwrap();
        assert_eq!(d.fields.len(), 2);
        assert_eq!(d.fields[0].start, 0);
        assert_eq!(d.fields[0].end, 15);
        assert_eq!(d.fields[1].start, 16);
        assert_eq!(d.fields[1].end, 16);
    }

    #[test]
    fn parses_plus_bits() {
        let d = PacketParser::new()
            .parse("packet\n+16: \"A\"\n+8: \"B\"\n")
            .unwrap();
        assert_eq!(d.fields[1].start, 16);
        assert_eq!(d.fields[1].end, 23);
    }

    #[test]
    fn mix_and_match_forms() {
        let d = PacketParser::new()
            .parse("packet\n+1: \"A\"\n+8: \"B\"\n9-15: \"C\"\n")
            .unwrap();
        assert_eq!(d.fields[2].start, 9);
        assert_eq!(d.fields[2].end, 15);
    }

    #[test]
    fn packet_beta_header() {
        assert!(PacketParser::new()
            .parse("packet-beta\n0-7: \"A\"\n")
            .is_ok());
    }

    #[test]
    fn title_statement() {
        let d = PacketParser::new()
            .parse("packet\ntitle UDP Packet\n0-7: \"A\"\n")
            .unwrap();
        assert_eq!(d.title.as_deref(), Some("UDP Packet"));
    }

    #[test]
    fn unknown_statement_is_error() {
        assert!(PacketParser::new().parse("packet\nnot a field\n").is_err());
    }

    #[test]
    fn inline_comment_after_field() {
        let d = PacketParser::new()
            .parse("packet\n0: \"F\" %% single bit\n")
            .unwrap();
        assert_eq!(d.fields[0].label, "F");
    }
}
