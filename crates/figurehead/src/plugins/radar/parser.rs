//! Radar chart parser
//!
//! Parses the mermaid `radar-beta` grammar (langium: parser/src/language/radar):
//!
//! ```text
//! radar-beta
//!   title Restaurant Comparison
//!   axis food["Food Quality"], service["Service"]
//!   curve a["Restaurant A"]{4, 3}, b["Restaurant B"]{3, 4}
//!   curve c{food: 2, service: 3}
//!   max 5
//!   min 0
//!   graticule polygon
//!   ticks 5
//!   showLegend true
//! ```
//!
//! Comments, blank lines, `\r\n`, indentation, YAML frontmatter, and
//! accessibility statements are tolerated. Curve entry lists may span
//! multiple lines inside the braces.

use super::database::{RadarAxis, RadarChart, RadarCurve};
use crate::core::chumsky_utils::inline_whitespace;
use crate::core::Source;
use crate::plugins::pie::content_lines;
use anyhow::{anyhow, bail, Result};
use chumsky::prelude::*;
use tracing::{debug, span, trace, Level};

const KEYWORDS: &[&str] = &["radar-beta", "radar"];

/// Chumsky-based parser for radar chart markup
pub struct RadarParser;

/// A curve before its entries are resolved against the axis list
struct RawCurve {
    id: String,
    label: Option<String>,
    entries: Vec<(Option<String>, f64)>,
}

/// One `showLegend`/`ticks`/`max`/`min`/`graticule` option
enum OptionStmt {
    ShowLegend(bool),
    Ticks(f64),
    Max(f64),
    Min(f64),
    Graticule(String),
}

impl RadarParser {
    /// Create a new parser
    pub fn new() -> Self {
        Self
    }

    /// Parse radar markup into a [`RadarChart`]
    pub fn parse(&self, input: &str) -> Result<RadarChart> {
        let parse_span = span!(Level::INFO, "parse_radar", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting radar parsing");

        let mut lines = logical_lines(input).into_iter();

        let (header_no, header) = lines
            .next()
            .ok_or_else(|| anyhow!("Empty input: expected 'radar-beta' header"))?;
        let word = header.split_whitespace().next().unwrap_or("");
        let keyword = word.trim_end_matches(':');
        if !KEYWORDS.contains(&keyword) {
            bail!(
                "Line {}: expected 'radar-beta' header, found '{}'",
                header_no,
                header
            );
        }
        let rest = header[word.len()..].trim();
        if !rest.is_empty() && rest != ":" {
            bail!(
                "Line {}: unexpected text after '{}' header: '{}'",
                header_no,
                keyword,
                rest
            );
        }

        let mut chart = RadarChart::new();
        let mut raw_curves: Vec<RawCurve> = Vec::new();

        for (line_no, line) in lines {
            let first = line.split_whitespace().next().unwrap_or("");
            match first {
                "title" => {
                    chart.title = Some(line["title".len()..].trim().to_string());
                }
                _ if first.starts_with("accTitle") || first.starts_with("accDescr") => {
                    // Accessibility statements: parse-and-ignore
                }
                "axis" => {
                    let items = axis_list_parser()
                        .parse(line["axis".len()..].trim())
                        .into_result()
                        .map_err(|_| {
                            anyhow!("Line {}: invalid axis statement: '{}'", line_no, line)
                        })?;
                    for (id, label) in items {
                        trace!(axis_id = %id, "Parsed radar axis");
                        chart.axes.push(RadarAxis { id, label });
                    }
                }
                "curve" => {
                    let items = curve_list_parser()
                        .parse(line["curve".len()..].trim())
                        .into_result()
                        .map_err(|_| {
                            anyhow!("Line {}: invalid curve statement: '{}'", line_no, line)
                        })?;
                    for (id, label, entries) in items {
                        trace!(curve_id = %id, entry_count = entries.len(), "Parsed radar curve");
                        raw_curves.push(RawCurve { id, label, entries });
                    }
                }
                "showLegend" | "ticks" | "max" | "min" | "graticule" => {
                    let options = options_parser()
                        .parse(line.as_str())
                        .into_result()
                        .map_err(|_| {
                            anyhow!("Line {}: invalid option statement: '{}'", line_no, line)
                        })?;
                    for option in options {
                        match option {
                            OptionStmt::ShowLegend(v) => chart.show_legend = v,
                            OptionStmt::Ticks(v) => chart.ticks = Some(v),
                            OptionStmt::Max(v) => chart.max = Some(v),
                            OptionStmt::Min(v) => chart.min = Some(v),
                            OptionStmt::Graticule(v) => chart.graticule = Some(v),
                        }
                    }
                }
                _ => bail!("Line {}: invalid radar statement: '{}'", line_no, line),
            }
        }

        // Resolve curve entries against the (now complete) axis list
        for raw in raw_curves {
            let named = raw.entries.iter().any(|(axis, _)| axis.is_some());
            let bare = raw.entries.iter().any(|(axis, _)| axis.is_none());
            if named && bare {
                bail!(
                    "Curve '{}': cannot mix positional and axis-named values",
                    raw.id
                );
            }
            let mut values: Vec<Option<f64>> = vec![None; chart.axes.len()];
            if named {
                for (axis, value) in &raw.entries {
                    let axis_id = axis.as_deref().expect("named entry has axis");
                    let index = chart
                        .axes
                        .iter()
                        .position(|a| a.id == axis_id)
                        .ok_or_else(|| anyhow!("Curve '{}': unknown axis '{}'", raw.id, axis_id))?;
                    values[index] = Some(*value);
                }
            } else {
                for (index, (_, value)) in raw.entries.iter().enumerate() {
                    if index < values.len() {
                        values[index] = Some(*value);
                    }
                    // Extra positional values beyond the axis count are ignored
                }
            }
            chart.curves.push(RadarCurve {
                id: raw.id,
                label: raw.label,
                values,
            });
        }

        debug!(
            axis_count = chart.axes.len(),
            curve_count = chart.curves.len(),
            "Radar parsing completed"
        );
        Ok(chart)
    }
}

impl Default for RadarParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Content lines with brace-continuation: a line whose `{` braces are not yet
/// closed absorbs following lines (curve entries may span newlines).
fn logical_lines(input: &str) -> Vec<(usize, String)> {
    let source = Source::new(input);
    let mut result: Vec<(usize, String)> = Vec::new();
    for line in content_lines(&source) {
        let unbalanced = result
            .last()
            .map(|(_, prev)| brace_depth(prev) > 0)
            .unwrap_or(false);
        if unbalanced {
            let (_, prev) = result.last_mut().expect("checked non-empty");
            prev.push(' ');
            prev.push_str(line.text);
        } else {
            result.push((line.number, line.text.to_string()));
        }
    }
    result
}

/// Net `{`-depth of a line, ignoring braces inside quoted strings
fn brace_depth(line: &str) -> i32 {
    let mut depth = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match quote {
            Some(q) => match ch {
                '\\' => escaped = true,
                c if c == q => quote = None,
                _ => {}
            },
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            },
        }
    }
    depth
}

/// Langium ID: word char, then word chars or interior hyphens
fn ident<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    any()
        .filter(|c: &char| c.is_alphanumeric() || *c == '_')
        .then(
            any()
                .filter(|c: &char| c.is_alphanumeric() || *c == '_' || *c == '-')
                .repeated(),
        )
        .to_slice()
        .map(str::to_string)
}

/// Langium STRING: double- or single-quoted with backslash escapes
fn quoted_string<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    let double = just('"')
        .ignore_then(
            choice((just('\\').ignore_then(any()), none_of("\"\\")))
                .repeated()
                .collect::<String>(),
        )
        .then_ignore(just('"'));
    let single = just('\'')
        .ignore_then(
            choice((just('\\').ignore_then(any()), none_of("'\\")))
                .repeated()
                .collect::<String>(),
        )
        .then_ignore(just('\''));
    double.or(single)
}

/// A number literal (optional sign, optional decimals)
fn number<'src>() -> impl Parser<'src, &'src str, f64> + Clone {
    just('-')
        .or_not()
        .then(text::digits(10))
        .then(just('.').then(text::digits(10)).or_not())
        .to_slice()
        .map(|s: &str| s.parse::<f64>().unwrap_or(f64::NAN))
}

/// `["Label"]` bracket label
fn label<'src>() -> impl Parser<'src, &'src str, String> + Clone {
    just('[')
        .ignore_then(inline_whitespace())
        .ignore_then(quoted_string())
        .then_ignore(inline_whitespace())
        .then_ignore(just(']'))
}

/// `id["Label"], id2, ...`
fn axis_list_parser<'src>() -> impl Parser<'src, &'src str, Vec<(String, Option<String>)>> {
    let item = ident().then(label().or_not());
    item.padded_by(inline_whitespace())
        .separated_by(just(','))
        .at_least(1)
        .collect::<Vec<_>>()
        .then_ignore(end())
}

type CurveItem = (String, Option<String>, Vec<(Option<String>, f64)>);

/// `id["Label"]{1, 2}` or `id{axis1: 1, axis2: 2}`, comma-separated
fn curve_list_parser<'src>() -> impl Parser<'src, &'src str, Vec<CurveItem>> {
    let detailed = ident()
        .then_ignore(inline_whitespace())
        .then_ignore(just(':').then_ignore(inline_whitespace()).or_not())
        .then(number())
        .map(|(axis, value)| (Some(axis), value));
    let entry = detailed.or(number().map(|value| (None, value)));
    let entries = entry
        .padded_by(inline_whitespace())
        .separated_by(just(','))
        .at_least(1)
        .collect::<Vec<_>>();
    let item = ident()
        .then(label().or_not())
        .then_ignore(inline_whitespace())
        .then(entries.delimited_by(just('{'), just('}')))
        .map(|((id, label), entries)| (id, label, entries));
    item.padded_by(inline_whitespace())
        .separated_by(just(','))
        .at_least(1)
        .collect::<Vec<_>>()
        .then_ignore(end())
}

/// `showLegend true`, `ticks 5`, `max 100`, `min 0`, `graticule polygon`,
/// comma-separated
fn options_parser<'src>() -> impl Parser<'src, &'src str, Vec<OptionStmt>> {
    let boolean = just("true").to(true).or(just("false").to(false));
    let option = choice((
        just("showLegend")
            .ignore_then(inline_whitespace())
            .ignore_then(boolean)
            .map(OptionStmt::ShowLegend),
        just("ticks")
            .ignore_then(inline_whitespace())
            .ignore_then(number())
            .map(OptionStmt::Ticks),
        just("max")
            .ignore_then(inline_whitespace())
            .ignore_then(number())
            .map(OptionStmt::Max),
        just("min")
            .ignore_then(inline_whitespace())
            .ignore_then(number())
            .map(OptionStmt::Min),
        just("graticule")
            .ignore_then(inline_whitespace())
            .ignore_then(just("circle").or(just("polygon")))
            .map(|g: &str| OptionStmt::Graticule(g.to_string())),
    ));
    option
        .padded_by(inline_whitespace())
        .separated_by(just(','))
        .at_least(1)
        .collect::<Vec<_>>()
        .then_ignore(end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_doc_grades_example() {
        let chart = RadarParser::new()
            .parse(
                "radar-beta\n  axis m[\"Math\"], s[\"Science\"], e[\"English\"]\n  axis h[\"History\"], g[\"Geography\"], a[\"Art\"]\n  curve a[\"Alice\"]{85, 90, 80, 70, 75, 90}\n  curve b[\"Bob\"]{70, 75, 85, 80, 90, 85}\n\n  max 100\n  min 0\n",
            )
            .unwrap();
        assert_eq!(chart.axes.len(), 6);
        assert_eq!(chart.axes[0].display(), "Math");
        assert_eq!(chart.curves.len(), 2);
        assert_eq!(chart.curves[0].display(), "Alice");
        assert_eq!(chart.curves[0].values[0], Some(85.0));
        assert_eq!(chart.max, Some(100.0));
        assert_eq!(chart.min, Some(0.0));
    }

    #[test]
    fn accepts_bare_radar_and_colon_headers() {
        assert!(RadarParser::new()
            .parse("radar\naxis a\ncurve c{1}\n")
            .is_ok());
        assert!(RadarParser::new()
            .parse("radar-beta:\naxis a\ncurve c{1}\n")
            .is_ok());
        assert!(RadarParser::new()
            .parse("radar-beta :\naxis a\ncurve c{1}\n")
            .is_ok());
    }

    #[test]
    fn title_statement() {
        let chart = RadarParser::new()
            .parse("radar-beta\ntitle Restaurant Comparison\naxis a\ncurve c{1}\n")
            .unwrap();
        assert_eq!(chart.title.as_deref(), Some("Restaurant Comparison"));
    }

    #[test]
    fn detailed_entries_map_by_axis_in_any_order() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a1, a2, a3\ncurve c{ a3: 30, a1: 10, a2: 20 }\n")
            .unwrap();
        assert_eq!(
            chart.curves[0].values,
            vec![Some(10.0), Some(20.0), Some(30.0)]
        );
    }

    #[test]
    fn detailed_entry_colon_is_optional() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a1, a2\ncurve c{ a2 5, a1 3 }\n")
            .unwrap();
        assert_eq!(chart.curves[0].values, vec![Some(3.0), Some(5.0)]);
    }

    #[test]
    fn multiple_curves_per_line() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a, b\ncurve x{1, 2}, y[\"Y\"]{3, 4}\n")
            .unwrap();
        assert_eq!(chart.curves.len(), 2);
        assert_eq!(chart.curves[1].display(), "Y");
    }

    #[test]
    fn multiline_curve_entries() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a, b, c\ncurve x{1,\n  2,\n  3}\n")
            .unwrap();
        assert_eq!(
            chart.curves[0].values,
            vec![Some(1.0), Some(2.0), Some(3.0)]
        );
    }

    #[test]
    fn unknown_axis_is_error() {
        assert!(RadarParser::new()
            .parse("radar-beta\naxis a\ncurve c{ nope: 1 }\n")
            .is_err());
    }

    #[test]
    fn mixed_entries_are_error() {
        assert!(RadarParser::new()
            .parse("radar-beta\naxis a, b\ncurve c{ 1, b: 2 }\n")
            .is_err());
    }

    #[test]
    fn options_comma_separated_and_graticule() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a\ncurve c{1}\nmax 5, min 1\ngraticule polygon\nticks 4\nshowLegend false\n")
            .unwrap();
        assert_eq!(chart.max, Some(5.0));
        assert_eq!(chart.min, Some(1.0));
        assert_eq!(chart.graticule.as_deref(), Some("polygon"));
        assert_eq!(chart.ticks, Some(4.0));
        assert!(!chart.show_legend);
    }

    #[test]
    fn missing_positional_values_are_none() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a, b, c\ncurve x{1, 2}\n")
            .unwrap();
        assert_eq!(chart.curves[0].values, vec![Some(1.0), Some(2.0), None]);
    }

    #[test]
    fn extra_positional_values_are_ignored() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a\ncurve x{1, 2, 3}\n")
            .unwrap();
        assert_eq!(chart.curves[0].values, vec![Some(1.0)]);
    }

    #[test]
    fn acc_statements_ignored() {
        assert!(RadarParser::new()
            .parse("radar-beta\naccTitle: hi\naxis a\ncurve c{1}\n")
            .is_ok());
    }

    #[test]
    fn invalid_statement_is_error() {
        assert!(RadarParser::new()
            .parse("radar-beta\nbogus stuff\n")
            .is_err());
    }

    #[test]
    fn missing_header_is_error() {
        assert!(RadarParser::new().parse("axis a\n").is_err());
        assert!(RadarParser::new().parse("").is_err());
    }

    #[test]
    fn frontmatter_and_comments_tolerated() {
        let chart = RadarParser::new()
            .parse("---\ntitle: G\n---\nradar-beta\n%% note\naxis a\ncurve c{1}\n")
            .unwrap();
        assert_eq!(chart.axes.len(), 1);
    }

    #[test]
    fn single_quoted_labels() {
        let chart = RadarParser::new()
            .parse("radar-beta\naxis a['Label A']\ncurve c{1}\n")
            .unwrap();
        assert_eq!(chart.axes[0].display(), "Label A");
    }
}
