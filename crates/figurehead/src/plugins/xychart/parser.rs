//! Parser for mermaid xychart syntax
//!
//! Statement grammar (mirrors upstream `xychart.jison`):
//! - header: `xychart` | `xychart-beta`, optional `horizontal` | `vertical`
//! - `title <text>`
//! - `x-axis [title] min --> max` (numeric) or `x-axis [title] [a, "b c", ...]`
//! - `y-axis [title] [min --> max]`
//! - `line [title] [n, n, ...]` and `bar [title] [n, n, ...]`
//! - `accTitle:` / `accDescr:` / `accDescr { ... }` are parsed and ignored
//!
//! The driver is line-oriented (statements never span lines upstream either);
//! each statement body is parsed with chumsky combinators.

use super::database::{Series, SeriesKind, XAxis, XyChartDatabase};
use chumsky::prelude::*;
use thiserror::Error;
use tracing::{debug, span, trace, Level};

/// Errors produced while parsing xychart markup
#[derive(Debug, Error)]
pub enum XyChartError {
    #[error("xychart parse error at line {line}: {message}")]
    Syntax { line: usize, message: String },
    #[error("missing `xychart` header")]
    MissingHeader,
    #[error("xychart has no data series (add `line [...]` or `bar [...]`)")]
    NoData,
}

/// XyChart syntax parser
#[derive(Debug, Default)]
pub struct XyChartParser;

impl XyChartParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse full xychart markup into a database
    pub fn parse(&self, input: &str) -> Result<XyChartDatabase, XyChartError> {
        let parse_span = span!(Level::INFO, "parse_xychart", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting xychart parsing");

        let mut db = XyChartDatabase::new();
        let mut seen_header = false;
        let mut in_acc_descr_block = false;
        let mut in_frontmatter = false;
        let mut frontmatter_done = false;

        for (idx, raw) in input.lines().enumerate() {
            let line_no = idx + 1;
            let line = raw.trim_end_matches('\r');

            if in_acc_descr_block {
                if line.contains('}') {
                    in_acc_descr_block = false;
                }
                continue;
            }

            let stripped = strip_inline_comment(line);
            let trimmed = stripped.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Tolerate (skip) a YAML frontmatter block before the header
            if !seen_header && !frontmatter_done {
                if in_frontmatter {
                    if trimmed == "---" {
                        in_frontmatter = false;
                        frontmatter_done = true;
                    }
                    continue;
                }
                if trimmed == "---" {
                    in_frontmatter = true;
                    continue;
                }
            }

            for stmt in split_statements(trimmed) {
                let stmt = stmt.trim();
                if stmt.is_empty() {
                    continue;
                }
                if !seen_header {
                    parse_header(stmt, line_no, &mut db)?;
                    seen_header = true;
                    continue;
                }
                if let StatementOutcome::EnterAccDescrBlock =
                    parse_statement(stmt, line_no, &mut db)?
                {
                    in_acc_descr_block = true;
                }
            }
        }

        if !seen_header {
            return Err(XyChartError::MissingHeader);
        }
        if db.series.is_empty() {
            return Err(XyChartError::NoData);
        }

        debug!(
            series_count = db.series.len(),
            point_count = db.point_count(),
            orientation = ?db.orientation,
            "Parsed xychart"
        );
        Ok(db)
    }
}

enum StatementOutcome {
    Done,
    EnterAccDescrBlock,
}

fn syntax_err(line: usize, message: impl Into<String>) -> XyChartError {
    XyChartError::Syntax {
        line,
        message: message.into(),
    }
}

/// Strip an inline `%% ...` comment (outside of double quotes)
fn strip_inline_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quote = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_quote = !in_quote,
            b'%' if !in_quote && i + 1 < bytes.len() && bytes[i + 1] == b'%' => {
                return &line[..i];
            }
            _ => {}
        }
        i += 1;
    }
    line
}

/// Split a line into `;`-separated statements (outside quotes/brackets)
fn split_statements(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_quote = false;
    let mut depth = 0usize;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            '[' if !in_quote => depth += 1,
            ']' if !in_quote => depth = depth.saturating_sub(1),
            ';' if !in_quote && depth == 0 => {
                parts.push(&line[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&line[start..]);
    parts
}

/// Case-insensitively strip a statement keyword, requiring a token boundary
fn strip_keyword<'a>(stmt: &'a str, kw: &str) -> Option<&'a str> {
    if stmt.len() >= kw.len() && stmt[..kw.len()].eq_ignore_ascii_case(kw) {
        let rest = &stmt[kw.len()..];
        if rest.is_empty() || rest.starts_with([' ', '\t', '"', '[']) {
            return Some(rest);
        }
    }
    None
}

fn parse_header(stmt: &str, line_no: usize, db: &mut XyChartDatabase) -> Result<(), XyChartError> {
    let mut words = stmt.split_whitespace();
    let head = words.next().unwrap_or("").to_ascii_lowercase();
    if head != "xychart" && head != "xychart-beta" {
        return Err(syntax_err(
            line_no,
            format!("expected `xychart` or `xychart-beta` header, found `{stmt}`"),
        ));
    }
    for word in words {
        match word.to_ascii_lowercase().as_str() {
            "horizontal" => db.orientation = super::database::Orientation::Horizontal,
            "vertical" => db.orientation = super::database::Orientation::Vertical,
            other => {
                return Err(syntax_err(
                    line_no,
                    format!("unexpected token `{other}` after xychart header (expected `horizontal` or `vertical`)"),
                ));
            }
        }
    }
    Ok(())
}

fn parse_statement(
    stmt: &str,
    line_no: usize,
    db: &mut XyChartDatabase,
) -> Result<StatementOutcome, XyChartError> {
    // Accessibility statements: parse and ignore
    if let Some(outcome) = try_accessibility(stmt) {
        return Ok(outcome);
    }

    if let Some(rest) = strip_keyword(stmt, "x-axis") {
        db.x_axis = x_axis_rest()
            .parse(rest)
            .into_result()
            .map_err(|_| syntax_err(line_no, format!("invalid x-axis statement: `{stmt}`")))?;
        trace!(x_axis = ?db.x_axis, "Parsed x-axis");
        return Ok(StatementOutcome::Done);
    }
    if let Some(rest) = strip_keyword(stmt, "y-axis") {
        let (title, range) = y_axis_rest()
            .parse(rest)
            .into_result()
            .map_err(|_| syntax_err(line_no, format!("invalid y-axis statement: `{stmt}`")))?;
        db.y_axis.title = title;
        db.y_axis.range = range;
        trace!(y_axis = ?db.y_axis, "Parsed y-axis");
        return Ok(StatementOutcome::Done);
    }
    if let Some(rest) = strip_keyword(stmt, "title") {
        db.title = Some(parse_title(rest));
        return Ok(StatementOutcome::Done);
    }
    for (kw, kind) in [("line", SeriesKind::Line), ("bar", SeriesKind::Bar)] {
        if let Some(rest) = strip_keyword(stmt, kw) {
            let (name, values) = data_rest().parse(rest).into_result().map_err(|_| {
                syntax_err(line_no, format!("invalid {kw} data statement: `{stmt}`"))
            })?;
            trace!(kind = kw, count = values.len(), "Parsed data series");
            db.series.push(Series { kind, name, values });
            return Ok(StatementOutcome::Done);
        }
    }

    Err(syntax_err(
        line_no,
        format!("unknown xychart statement: `{stmt}`"),
    ))
}

/// Handle accTitle / accDescr statements (graceful ignore)
fn try_accessibility(stmt: &str) -> Option<StatementOutcome> {
    let lower = stmt.to_ascii_lowercase();
    if lower.starts_with("acctitle") {
        return Some(StatementOutcome::Done);
    }
    if let Some(rest) = lower.strip_prefix("accdescr") {
        let rest = rest.trim_start();
        if rest.starts_with('{') && !rest.contains('}') {
            return Some(StatementOutcome::EnterAccDescrBlock);
        }
        return Some(StatementOutcome::Done);
    }
    None
}

/// Title text: quoted string or the raw remainder of the line
fn parse_title(rest: &str) -> String {
    let rest = rest.trim();
    if let Ok(text) = quoted()
        .then_ignore(iws())
        .then_ignore(end())
        .parse(rest)
        .into_result()
    {
        return text;
    }
    rest.to_string()
}

// ---------------------------------------------------------------------------
// Chumsky combinators
// ---------------------------------------------------------------------------

/// Inline whitespace (spaces/tabs)
fn iws<'src>() -> impl Parser<'src, &'src str, ()> + Clone {
    one_of(" \t").repeated().ignored()
}

/// Signed decimal number: `[+-]?(\d+(\.\d+)?|\.\d+)`
fn number<'src>() -> impl Parser<'src, &'src str, f64> + Clone {
    let digits = one_of("0123456789").repeated().at_least(1);
    one_of("+-")
        .or_not()
        .then(choice((
            digits.then(just('.').then(digits).or_not()).ignored(),
            just('.').then(digits).ignored(),
        )))
        .to_slice()
        .map(|s: &str| s.parse().unwrap_or(0.0))
}

/// Double-quoted string (no escapes, per upstream lexer)
fn quoted<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    just('"')
        .ignore_then(none_of('"').repeated().collect::<String>())
        .then_ignore(just('"'))
}

/// Bare text token: mermaid alphaNum token characters
fn bare_text<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    any()
        .filter(|c: &char| c.is_alphanumeric() || "&+=*.#-_".contains(*c))
        .repeated()
        .at_least(1)
        .collect::<String>()
}

/// Axis/series title text: quoted or bare
fn text_value<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    choice((quoted(), bare_text()))
}

/// `[n, n, ...]` list of numbers
fn number_list<'src>() -> impl Parser<'src, &'src str, Vec<f64>> + Clone {
    just('[')
        .ignore_then(
            number()
                .padded_by(iws())
                .separated_by(just(','))
                .at_least(1)
                .collect::<Vec<_>>(),
        )
        .then_ignore(just(']'))
}

/// One categorical band entry: quoted, or lenient run up to `,`/`]`
fn band_item<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    choice((
        quoted(),
        none_of(",]\"")
            .repeated()
            .at_least(1)
            .collect::<String>()
            .map(|s| s.trim().to_string()),
    ))
}

/// `[a, "b c", ...]` list of categories
fn band_list<'src>() -> impl Parser<'src, &'src str, Vec<String>> + Clone {
    just('[')
        .ignore_then(
            band_item()
                .padded_by(iws())
                .separated_by(just(','))
                .at_least(1)
                .collect::<Vec<_>>(),
        )
        .then_ignore(just(']'))
}

/// `min --> max` numeric range
fn range<'src>() -> impl Parser<'src, &'src str, (f64, f64)> + Clone {
    number()
        .then_ignore(just("-->").padded_by(iws()))
        .then(number())
}

/// Everything after `x-axis`
fn x_axis_rest<'src>() -> impl Parser<'src, &'src str, XAxis> {
    let done = iws().then(end());
    choice((
        range()
            .padded_by(iws())
            .then_ignore(end())
            .map(|(min, max)| XAxis::Range {
                title: None,
                min,
                max,
            }),
        band_list()
            .padded_by(iws())
            .then_ignore(end())
            .map(|categories| XAxis::Band {
                title: None,
                categories,
            }),
        iws()
            .ignore_then(text_value())
            .then_ignore(iws())
            .then(range())
            .then_ignore(done.clone())
            .map(|(title, (min, max))| XAxis::Range {
                title: Some(title),
                min,
                max,
            }),
        iws()
            .ignore_then(text_value())
            .then_ignore(iws())
            .then(band_list())
            .then_ignore(done.clone())
            .map(|(title, categories)| XAxis::Band {
                title: Some(title),
                categories,
            }),
        iws()
            .ignore_then(text_value())
            .then_ignore(done)
            .map(|title| XAxis::Band {
                title: Some(title),
                categories: Vec::new(),
            }),
    ))
}

/// Everything after `y-axis`: optional title, optional range
#[allow(clippy::type_complexity)]
fn y_axis_rest<'src>() -> impl Parser<'src, &'src str, (Option<String>, Option<(f64, f64)>)> {
    let done = iws().then(end());
    choice((
        range()
            .padded_by(iws())
            .then_ignore(end())
            .map(|r| (None, Some(r))),
        iws()
            .ignore_then(text_value())
            .then_ignore(iws())
            .then(range())
            .then_ignore(done.clone())
            .map(|(t, r)| (Some(t), Some(r))),
        iws()
            .ignore_then(text_value())
            .then_ignore(done.clone())
            .map(|t| (Some(t), None)),
        done.map(|_| (None, None)),
    ))
}

/// Everything after `line`/`bar`: optional dataset name, then `[values]`
#[allow(clippy::type_complexity)]
fn data_rest<'src>() -> impl Parser<'src, &'src str, (Option<String>, Vec<f64>)> {
    let done = iws().then(end());
    choice((
        number_list()
            .padded_by(iws())
            .then_ignore(end())
            .map(|v| (None, v)),
        iws()
            .ignore_then(text_value())
            .then_ignore(iws())
            .then(number_list())
            .then_ignore(done)
            .map(|(t, v)| (Some(t), v)),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::database::Orientation;
    use super::*;

    fn parse(input: &str) -> XyChartDatabase {
        XyChartParser::new().parse(input).expect("should parse")
    }

    #[test]
    fn parses_simplest_chart() {
        let db = parse("xychart\n    line [+1.3, .6, 2.4, -.34]");
        assert_eq!(db.series.len(), 1);
        assert_eq!(db.series[0].kind, SeriesKind::Line);
        assert_eq!(db.series[0].values, vec![1.3, 0.6, 2.4, -0.34]);
    }

    #[test]
    fn parses_full_doc_example() {
        let db = parse(
            "xychart\n    title \"Sales Revenue\"\n    x-axis [jan, feb, mar]\n    y-axis \"Revenue (in $)\" 4000 --> 11000\n    bar [5000, 6000, 7500]\n    line [5000, 6000, 7500]",
        );
        assert_eq!(db.title.as_deref(), Some("Sales Revenue"));
        assert_eq!(db.y_axis.title.as_deref(), Some("Revenue (in $)"));
        assert_eq!(db.y_axis.range, Some((4000.0, 11000.0)));
        assert_eq!(
            db.x_axis,
            XAxis::Band {
                title: None,
                categories: vec!["jan".into(), "feb".into(), "mar".into()]
            }
        );
        assert_eq!(db.series.len(), 2);
    }

    #[test]
    fn parses_orientation() {
        let db = parse("xychart horizontal\n bar [1]");
        assert_eq!(db.orientation, Orientation::Horizontal);
        let db = parse("xychart-beta vertical\n bar [1]");
        assert_eq!(db.orientation, Orientation::Vertical);
    }

    #[test]
    fn parses_numeric_x_axis() {
        let db = parse("xychart\n x-axis 0 --> 100\n line [1, 2]");
        assert_eq!(
            db.x_axis,
            XAxis::Range {
                title: None,
                min: 0.0,
                max: 100.0
            }
        );
    }

    #[test]
    fn parses_x_axis_title_and_band() {
        let db = parse("xychart\n x-axis \"months of year\" [jan, \"cold feb\"]\n bar [1, 2]");
        assert_eq!(
            db.x_axis,
            XAxis::Band {
                title: Some("months of year".into()),
                categories: vec!["jan".into(), "cold feb".into()]
            }
        );
    }

    #[test]
    fn parses_y_axis_title_only() {
        let db = parse("xychart\n y-axis Price\n bar [1]");
        assert_eq!(db.y_axis.title.as_deref(), Some("Price"));
        assert_eq!(db.y_axis.range, None);
    }

    #[test]
    fn parses_named_series() {
        let db = parse("xychart\n line \"revenue\" [1, 2]\n bar profit [3, 4]");
        assert_eq!(db.series[0].name.as_deref(), Some("revenue"));
        assert_eq!(db.series[1].name.as_deref(), Some("profit"));
    }

    #[test]
    fn header_required() {
        let err = XyChartParser::new().parse("pie\n \"a\": 1").unwrap_err();
        assert!(matches!(err, XyChartError::Syntax { .. }));
    }

    #[test]
    fn unknown_statement_errors_with_line() {
        let err = XyChartParser::new()
            .parse("xychart\n bogus stuff\n bar [1]")
            .unwrap_err();
        match err {
            XyChartError::Syntax { line, .. } => assert_eq!(line, 2),
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn case_insensitive_keywords() {
        let db = parse("XYCHART\n TITLE Hello\n BAR [1, 2]");
        assert_eq!(db.title.as_deref(), Some("Hello"));
        assert_eq!(db.series.len(), 1);
    }

    #[test]
    fn strips_inline_comments() {
        let db = parse("xychart\n bar [1, 2] %% trailing\n%% full line");
        assert_eq!(db.series[0].values, vec![1.0, 2.0]);
    }

    #[test]
    fn quoted_percent_not_comment() {
        let db = parse("xychart\n title \"100%% done\"\n bar [1]");
        assert_eq!(db.title.as_deref(), Some("100%% done"));
    }
}
