//! Quadrant chart parser
//!
//! Line-oriented parser for the mermaid `quadrantChart` grammar. Keyword
//! statements (`title`, `x-axis`, `y-axis`, `quadrant-N`) are matched by
//! prefix; point statements (`Name[:::class]: [x, y] <styles>`) are parsed
//! with chumsky. Styling constructs (`classDef`, `:::class`, trailing style
//! properties) are parsed and ignored, as are accessibility statements.

use anyhow::{anyhow, Result};
use chumsky::prelude::*;
use tracing::{debug, span, trace, warn, Level};

use super::database::{QuadrantDatabase, QuadrantPoint};

/// Parser for `quadrantChart` markup
#[derive(Debug, Default)]
pub struct QuadrantParser;

/// A point statement as recognized by the chumsky grammar
#[derive(Debug, Clone, PartialEq)]
struct RawPoint {
    name: String,
    /// `:::class` styling class — parsed and ignored
    class: Option<String>,
    x: f64,
    y: f64,
}

impl QuadrantParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse quadrant chart markup into a [`QuadrantDatabase`]
    pub fn parse(&self, input: &str) -> Result<QuadrantDatabase> {
        let parse_span = span!(Level::INFO, "parse_quadrant", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting quadrant chart parsing");

        let mut db = QuadrantDatabase::new();
        let mut seen_header = false;
        let mut in_frontmatter = false;
        let mut frontmatter_done = false;
        let mut in_acc_descr_block = false;

        for (line_no, raw_line) in input.lines().enumerate() {
            let line = raw_line.trim_end_matches('\r').trim();

            // Tolerate a YAML frontmatter block delimited by `---` at the top
            if !seen_header && !frontmatter_done {
                if in_frontmatter {
                    if line == "---" {
                        in_frontmatter = false;
                        frontmatter_done = true;
                    }
                    continue;
                }
                if line == "---" {
                    in_frontmatter = true;
                    continue;
                }
            }

            // Multi-line accDescr { ... } block: skip until closing brace
            if in_acc_descr_block {
                if line.contains('}') {
                    in_acc_descr_block = false;
                }
                continue;
            }

            if line.is_empty() || line.starts_with("%%") {
                continue;
            }

            if !seen_header {
                if strip_keyword_ci(line, "quadrantChart").is_some() {
                    seen_header = true;
                    continue;
                }
                return Err(anyhow!(
                    "line {}: expected 'quadrantChart' header, found '{}'",
                    line_no + 1,
                    line
                ));
            }

            self.parse_statement(line, line_no + 1, &mut db, &mut in_acc_descr_block)?;
        }

        if !seen_header {
            return Err(anyhow!("missing 'quadrantChart' header"));
        }

        debug!(
            points = db.points.len(),
            has_title = db.title.is_some(),
            "Quadrant chart parsing completed"
        );
        Ok(db)
    }

    /// Parse a single non-empty statement line
    fn parse_statement(
        &self,
        line: &str,
        line_no: usize,
        db: &mut QuadrantDatabase,
        in_acc_descr_block: &mut bool,
    ) -> Result<()> {
        // title <text>
        if let Some(rest) = strip_keyword_ci(line, "title") {
            db.title = non_empty(strip_quotes(rest));
            trace!(title = ?db.title, "Parsed title");
            return Ok(());
        }

        // x-axis <left> [--> <right>]
        if let Some(rest) = strip_keyword_ci(line, "x-axis") {
            let (left, right) = split_axis_text(rest);
            db.x_left = non_empty(left);
            db.x_right = right.and_then(non_empty);
            trace!(left = ?db.x_left, right = ?db.x_right, "Parsed x-axis");
            return Ok(());
        }

        // y-axis <bottom> [--> <top>]
        if let Some(rest) = strip_keyword_ci(line, "y-axis") {
            let (bottom, top) = split_axis_text(rest);
            db.y_bottom = non_empty(bottom);
            db.y_top = top.and_then(non_empty);
            trace!(bottom = ?db.y_bottom, top = ?db.y_top, "Parsed y-axis");
            return Ok(());
        }

        // quadrant-1 .. quadrant-4 <text>
        for idx in 1..=4usize {
            let keyword = format!("quadrant-{idx}");
            if let Some(rest) = strip_keyword_ci(line, &keyword) {
                db.quadrant_labels[idx - 1] = non_empty(strip_quotes(rest));
                trace!(quadrant = idx, label = ?db.quadrant_labels[idx - 1], "Parsed quadrant label");
                return Ok(());
            }
        }

        // classDef <name> <styles> — styling, parse and ignore
        if strip_keyword_ci(line, "classDef").is_some() {
            trace!(line, "Ignoring classDef statement");
            return Ok(());
        }

        // Accessibility statements — parse and ignore
        if let Some(rest) = strip_keyword_ci_raw(line, "accDescr") {
            let rest = rest.trim_start();
            if rest.starts_with('{') && !rest.contains('}') {
                *in_acc_descr_block = true;
            }
            trace!("Ignoring accDescr statement");
            return Ok(());
        }
        if strip_keyword_ci_raw(line, "accTitle").is_some() {
            trace!("Ignoring accTitle statement");
            return Ok(());
        }

        // Point statement: Name[:::class]: [x, y] <optional styles>
        match point_parser().parse(line).into_result() {
            Ok(raw) => {
                if !(0.0..=1.0).contains(&raw.x) || !(0.0..=1.0).contains(&raw.y) {
                    return Err(anyhow!(
                        "line {line_no}: point '{}' coordinates [{}, {}] must be between 0 and 1",
                        raw.name,
                        raw.x,
                        raw.y
                    ));
                }
                if raw.class.is_some() {
                    trace!(class = ?raw.class, "Ignoring point styling class");
                }
                trace!(name = %raw.name, x = raw.x, y = raw.y, "Parsed point");
                db.points.push(QuadrantPoint {
                    name: raw.name,
                    x: raw.x,
                    y: raw.y,
                });
                Ok(())
            }
            Err(errors) => {
                warn!(line, "Unrecognized quadrant chart statement");
                let detail = errors
                    .first()
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "invalid statement".to_string());
                Err(anyhow!(
                    "line {line_no}: unrecognized quadrant chart statement '{line}': {detail}"
                ))
            }
        }
    }
}

/// Chumsky parser for a point statement line:
/// `Name[:::class]: [x, y]` with an optional trailing style tail
/// (`radius: N, color: #hex, ...`) that is accepted and discarded.
fn point_parser<'src>() -> impl Parser<'src, &'src str, RawPoint, extra::Err<Rich<'src, char>>> {
    let ws = one_of(" \t").repeated().ignored();

    let quoted_name = just('"')
        .ignore_then(none_of('"').repeated().collect::<String>())
        .then_ignore(just('"'));
    let bare_name = none_of(':')
        .repeated()
        .at_least(1)
        .collect::<String>()
        .map(|s| s.trim().to_string());
    let name = quoted_name.or(bare_name);

    let class_name = just(":::").ignore_then(
        any()
            .filter(|c: &char| c.is_alphanumeric() || *c == '_' || *c == '-')
            .repeated()
            .at_least(1)
            .collect::<String>(),
    );

    let number = one_of("0123456789.")
        .repeated()
        .at_least(1)
        .to_slice()
        .try_map(|s: &str, span| {
            s.parse::<f64>()
                .map_err(|_| Rich::custom(span, format!("invalid coordinate '{s}'")))
        });

    ws.ignore_then(name)
        .then(class_name.or_not())
        .then_ignore(just(':'))
        .then_ignore(ws)
        .then_ignore(just('['))
        .then_ignore(ws)
        .then(number)
        .then_ignore(ws.then(just(',')).then(ws))
        .then(number)
        .then_ignore(ws)
        .then_ignore(just(']'))
        // Trailing style properties: parse and ignore
        .then_ignore(any().repeated())
        .then_ignore(end())
        .map(|(((name, class), x), y)| RawPoint { name, class, x, y })
}

/// Strip a case-insensitive keyword that must be followed by whitespace or
/// end-of-line; returns the trimmed remainder.
fn strip_keyword_ci<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let head = line.get(..keyword.len())?;
    if !head.eq_ignore_ascii_case(keyword) {
        return None;
    }
    let rest = &line[keyword.len()..];
    match rest.chars().next() {
        None => Some(""),
        Some(c) if c.is_whitespace() => Some(rest.trim()),
        _ => None,
    }
}

/// Strip a case-insensitive keyword that may be followed by any character
/// (used for `accTitle:` / `accDescr:` / `accDescr {`).
fn strip_keyword_ci_raw<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let head = line.get(..keyword.len())?;
    if head.eq_ignore_ascii_case(keyword) {
        Some(&line[keyword.len()..])
    } else {
        None
    }
}

/// Split axis text on the `--+>` delimiter (two or more dashes then `>`)
/// returning (first, Some(second)) or (whole, None).
fn split_axis_text(text: &str) -> (String, Option<String>) {
    let chars: Vec<char> = text.chars().collect();
    let mut dash_run = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '-' => dash_run += 1,
            '>' if dash_run >= 2 => {
                let left: String = chars[..i - dash_run].iter().collect();
                let right: String = chars[i + 1..].iter().collect();
                return (strip_quotes(&left), Some(strip_quotes(&right)));
            }
            _ => dash_run = 0,
        }
    }
    (strip_quotes(text), None)
}

/// Trim text and strip surrounding double quotes and markdown backticks
fn strip_quotes(text: &str) -> String {
    let mut t = text.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t = &t[1..t.len() - 1];
    }
    let t = t.trim();
    let t = if t.len() >= 2 && t.starts_with('`') && t.ends_with('`') {
        &t[1..t.len() - 1]
    } else {
        t
    };
    t.trim().to_string()
}

/// Convert an owned string to `None` when empty
fn non_empty(s: String) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> QuadrantDatabase {
        QuadrantParser::new().parse(input).unwrap()
    }

    #[test]
    fn test_header_only() {
        let db = parse("quadrantChart");
        assert!(!db.has_points());
    }

    #[test]
    fn test_missing_header_is_error() {
        assert!(QuadrantParser::new().parse("pie\n a: 1").is_err());
        assert!(QuadrantParser::new().parse("").is_err());
    }

    #[test]
    fn test_title() {
        let db = parse("quadrantChart\n title My Chart");
        assert_eq!(db.title.as_deref(), Some("My Chart"));
    }

    #[test]
    fn test_x_axis_both() {
        let db = parse("quadrantChart\n x-axis Low Reach --> High Reach");
        assert_eq!(db.x_left.as_deref(), Some("Low Reach"));
        assert_eq!(db.x_right.as_deref(), Some("High Reach"));
    }

    #[test]
    fn test_x_axis_left_only() {
        let db = parse("quadrantChart\n x-axis Urgent");
        assert_eq!(db.x_left.as_deref(), Some("Urgent"));
        assert!(db.x_right.is_none());
    }

    #[test]
    fn test_y_axis_quoted_text() {
        let db = parse("quadrantChart\n y-axis Not Important --> \"Important\"");
        assert_eq!(db.y_bottom.as_deref(), Some("Not Important"));
        assert_eq!(db.y_top.as_deref(), Some("Important"));
    }

    #[test]
    fn test_axis_delimiter_extra_dashes() {
        let db = parse("quadrantChart\n x-axis Left ---> Right");
        assert_eq!(db.x_left.as_deref(), Some("Left"));
        assert_eq!(db.x_right.as_deref(), Some("Right"));
    }

    #[test]
    fn test_quadrant_labels() {
        let db = parse(
            "quadrantChart\n quadrant-1 One\n quadrant-2 Two\n quadrant-3 Three\n quadrant-4 Four",
        );
        assert_eq!(db.quadrant_labels[0].as_deref(), Some("One"));
        assert_eq!(db.quadrant_labels[1].as_deref(), Some("Two"));
        assert_eq!(db.quadrant_labels[2].as_deref(), Some("Three"));
        assert_eq!(db.quadrant_labels[3].as_deref(), Some("Four"));
    }

    #[test]
    fn test_simple_point() {
        let db = parse("quadrantChart\n Campaign A: [0.3, 0.6]");
        assert_eq!(db.points.len(), 1);
        assert_eq!(db.points[0].name, "Campaign A");
        assert!((db.points[0].x - 0.3).abs() < 1e-9);
        assert!((db.points[0].y - 0.6).abs() < 1e-9);
    }

    #[test]
    fn test_point_with_class_and_styles() {
        let db =
            parse("quadrantChart\n Campaign B:::class1: [0.8, 0.1] color: #ff3300, radius: 10");
        assert_eq!(db.points.len(), 1);
        assert_eq!(db.points[0].name, "Campaign B");
        assert!((db.points[0].x - 0.8).abs() < 1e-9);
    }

    #[test]
    fn test_point_integer_bounds() {
        let db = parse("quadrantChart\n A: [0, 1]");
        assert_eq!(db.points[0].x, 0.0);
        assert_eq!(db.points[0].y, 1.0);
    }

    #[test]
    fn test_point_out_of_range() {
        assert!(QuadrantParser::new()
            .parse("quadrantChart\n A: [1.5, 0.5]")
            .is_err());
        assert!(QuadrantParser::new()
            .parse("quadrantChart\n A: [0.5, 2]")
            .is_err());
    }

    #[test]
    fn test_classdef_ignored() {
        let db = parse("quadrantChart\n classDef class1 color: #109060");
        assert!(!db.has_points());
    }

    #[test]
    fn test_acc_statements_ignored() {
        let db = parse("quadrantChart\n accTitle: hidden\n accDescr: also hidden\n title Shown");
        assert_eq!(db.title.as_deref(), Some("Shown"));
    }

    #[test]
    fn test_acc_descr_multiline_ignored() {
        let db = parse("quadrantChart\n accDescr {\n multi\n line\n }\n title After");
        assert_eq!(db.title.as_deref(), Some("After"));
    }

    #[test]
    fn test_comments_blank_lines_crlf() {
        let db = parse("quadrantChart\r\n%% comment\r\n\r\n  title T\r\n A: [0.5, 0.5]\r\n");
        assert_eq!(db.title.as_deref(), Some("T"));
        assert_eq!(db.points.len(), 1);
    }

    #[test]
    fn test_frontmatter_tolerated() {
        let db = parse("---\nconfig:\n  theme: dark\n---\nquadrantChart\n title T");
        assert_eq!(db.title.as_deref(), Some("T"));
    }

    #[test]
    fn test_unknown_statement_is_error() {
        assert!(QuadrantParser::new()
            .parse("quadrantChart\n not a valid statement")
            .is_err());
    }
}
