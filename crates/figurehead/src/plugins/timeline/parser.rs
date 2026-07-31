//! Timeline diagram parser
//!
//! Parses the mermaid `timeline` syntax into a [`TimelineDiagram`].
//!
//! Line forms (mirroring mermaid's timeline.jison grammar):
//! - `timeline` header
//! - `title <text>`
//! - `section <text>`
//! - `<period> : <event> [: <event>]...`
//! - `: <event> [: <event>]...` (continuation: appends events to the
//!   previous period)
//!
//! Accessibility statements (`accTitle:`, `accDescr:`, `accDescr { ... }`),
//! `%%`/`#` comments, blank lines, `\r\n` endings, leading indentation and a
//! YAML frontmatter block are all tolerated.

use anyhow::Result;
use tracing::{debug, span, trace, warn, Level};

/// A parsed timeline diagram
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineDiagram {
    /// Optional diagram title
    pub title: Option<String>,
    /// Sections in declaration order; periods before any `section` line go
    /// into an unnamed default section.
    pub sections: Vec<TimelineSection>,
}

impl TimelineDiagram {
    /// Total number of periods across all sections
    pub fn period_count(&self) -> usize {
        self.sections.iter().map(|s| s.periods.len()).sum()
    }
}

/// A group of time periods under an optional section header
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineSection {
    /// Section name (`None` for the default section)
    pub name: Option<String>,
    /// Periods in chronological (declaration) order
    pub periods: Vec<TimelinePeriod>,
}

/// A single time period with its stacked events
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelinePeriod {
    /// Period label (free text, may contain `<br>`)
    pub label: String,
    /// Events top-to-bottom (free text, may contain `<br>`)
    pub events: Vec<String>,
}

/// Iterate over meaningful diagram lines: strips a leading YAML frontmatter
/// block, `\r` endings, blank lines and `%%`/`#` comment lines.
pub fn meaningful_lines(input: &str) -> impl Iterator<Item = &str> {
    let mut in_frontmatter = false;
    let mut seen_content = false;
    input.lines().filter_map(move |raw| {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        if in_frontmatter {
            if trimmed == "---" || trimmed == "..." {
                in_frontmatter = false;
            }
            return None;
        }
        if !seen_content && trimmed == "---" {
            in_frontmatter = true;
            return None;
        }
        if trimmed.starts_with("%%") || trimmed.starts_with('#') {
            return None;
        }
        seen_content = true;
        Some(line)
    })
}

/// Return the first meaningful line of the input (frontmatter and comments
/// skipped), used for detection.
pub fn first_meaningful_line(input: &str) -> Option<&str> {
    meaningful_lines(input).next()
}

/// Split a line on `:` followed by whitespace (the mermaid event separator).
///
/// A colon *not* followed by whitespace (e.g. in `10:30` or a URL) is kept as
/// literal text. The first element is the period text (possibly empty for
/// continuation lines); the rest are events.
fn split_on_event_colons(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ':' && chars.get(i + 1).is_some_and(|c| c.is_whitespace()) {
            parts.push(current.trim().to_string());
            current = String::new();
        } else {
            current.push(chars[i]);
        }
        i += 1;
    }
    parts.push(current.trim().to_string());
    parts
}

/// Case-insensitive check that `line` starts with `keyword` followed by
/// whitespace; returns the remainder trimmed.
fn keyword_arg<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    if line.len() > keyword.len()
        && line[..keyword.len()].eq_ignore_ascii_case(keyword)
        && line[keyword.len()..].starts_with(|c: char| c.is_whitespace())
    {
        Some(line[keyword.len()..].trim())
    } else {
        None
    }
}

/// Parser for timeline diagrams
#[derive(Debug, Default)]
pub struct TimelineParser;

impl TimelineParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse timeline markup into a [`TimelineDiagram`]
    pub fn parse(&self, input: &str) -> Result<TimelineDiagram> {
        let parse_span = span!(Level::INFO, "parse_timeline", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting timeline parsing");

        let mut diagram = TimelineDiagram::default();
        let mut seen_header = false;
        let mut in_acc_descr_block = false;

        for line in meaningful_lines(input) {
            let trimmed = line.trim();

            if in_acc_descr_block {
                if trimmed.contains('}') {
                    in_acc_descr_block = false;
                }
                continue;
            }

            if !seen_header {
                let header = trimmed.split_whitespace().next().unwrap_or("");
                if header.eq_ignore_ascii_case("timeline") {
                    seen_header = true;
                    // Anything after the keyword on the same line is ignored
                    // (mermaid treats the header as a bare keyword).
                    continue;
                }
                anyhow::bail!(
                    "timeline diagrams must start with the 'timeline' keyword, found: {trimmed}"
                );
            }

            if let Some(title) = keyword_arg(trimmed, "title") {
                diagram.title = Some(title.to_string());
                debug!(title, "Parsed timeline title");
                continue;
            }
            if let Some(name) = keyword_arg(trimmed, "section") {
                diagram.sections.push(TimelineSection {
                    name: Some(name.to_string()),
                    periods: Vec::new(),
                });
                debug!(section = name, "Parsed timeline section");
                continue;
            }
            // Accessibility statements: parse and ignore
            if trimmed.to_ascii_lowercase().starts_with("acctitle") {
                trace!("Ignoring accTitle");
                continue;
            }
            if trimmed.to_ascii_lowercase().starts_with("accdescr") {
                let rest = trimmed["accdescr".len()..].trim_start();
                if rest.starts_with('{') && !rest.contains('}') {
                    in_acc_descr_block = true;
                }
                trace!("Ignoring accDescr");
                continue;
            }

            let parts = split_on_event_colons(trimmed);
            let (period_text, events) = parts.split_first().expect("split always non-empty");
            let events: Vec<String> = events.iter().filter(|e| !e.is_empty()).cloned().collect();

            if period_text.is_empty() {
                // Continuation line: append events to the previous period
                match diagram
                    .sections
                    .iter_mut()
                    .rev()
                    .find_map(|s| s.periods.last_mut())
                {
                    Some(period) => {
                        trace!(count = events.len(), "Appending continuation events");
                        period.events.extend(events);
                    }
                    None => {
                        warn!("Continuation line with no preceding period; ignoring");
                    }
                }
                continue;
            }

            if diagram.sections.is_empty() {
                diagram.sections.push(TimelineSection::default());
            }
            let section = diagram
                .sections
                .last_mut()
                .expect("section pushed above if empty");
            trace!(
                period = %period_text,
                events = events.len(),
                "Parsed timeline period"
            );
            section.periods.push(TimelinePeriod {
                label: period_text.to_string(),
                events,
            });
        }

        if !seen_header {
            anyhow::bail!("timeline diagrams must start with the 'timeline' keyword");
        }

        debug!(
            sections = diagram.sections.len(),
            periods = diagram.period_count(),
            "Timeline parsing completed"
        );
        Ok(diagram)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> TimelineDiagram {
        TimelineParser::new().parse(input).unwrap()
    }

    #[test]
    fn test_parse_basic() {
        let d = parse("timeline\n    2002 : LinkedIn\n    2004 : Facebook : Google\n");
        assert_eq!(d.sections.len(), 1);
        assert_eq!(d.sections[0].name, None);
        let periods = &d.sections[0].periods;
        assert_eq!(periods.len(), 2);
        assert_eq!(periods[0].label, "2002");
        assert_eq!(periods[0].events, vec!["LinkedIn"]);
        assert_eq!(periods[1].events, vec!["Facebook", "Google"]);
    }

    #[test]
    fn test_parse_title() {
        let d = parse("timeline\n    title My Title\n    2002 : A\n");
        assert_eq!(d.title.as_deref(), Some("My Title"));
    }

    #[test]
    fn test_parse_continuation() {
        let d = parse("timeline\n    2004 : Facebook\n         : Google\n");
        assert_eq!(d.sections[0].periods[0].events, vec!["Facebook", "Google"]);
    }

    #[test]
    fn test_parse_sections() {
        let d = parse("timeline\n    section One\n    a : e1\n    section Two\n    b : e2\n");
        assert_eq!(d.sections.len(), 2);
        assert_eq!(d.sections[0].name.as_deref(), Some("One"));
        assert_eq!(d.sections[1].name.as_deref(), Some("Two"));
        assert_eq!(d.sections[0].periods[0].label, "a");
        assert_eq!(d.sections[1].periods[0].label, "b");
    }

    #[test]
    fn test_literal_colon_kept() {
        let d = parse("timeline\n    10:30 : coffee\n");
        assert_eq!(d.sections[0].periods[0].label, "10:30");
        assert_eq!(d.sections[0].periods[0].events, vec!["coffee"]);
    }

    #[test]
    fn test_period_without_events() {
        let d = parse("timeline\n    2002\n");
        assert_eq!(d.sections[0].periods[0].label, "2002");
        assert!(d.sections[0].periods[0].events.is_empty());
    }

    #[test]
    fn test_missing_header_is_error() {
        assert!(TimelineParser::new().parse("pie\n a: 1\n").is_err());
        assert!(TimelineParser::new().parse("").is_err());
    }

    #[test]
    fn test_frontmatter_and_comments_skipped() {
        let d = parse("---\nconfig: x\n---\ntimeline\n%% comment\n# hash comment\n2002 : A\n");
        assert_eq!(d.sections[0].periods[0].label, "2002");
    }

    #[test]
    fn test_acc_statements_ignored() {
        let d = parse("timeline\naccTitle: t\naccDescr: d\naccDescr {\n  multi\n}\n2002 : A\n");
        assert_eq!(d.period_count(), 1);
    }

    #[test]
    fn test_continuation_without_period_ignored() {
        let d = parse("timeline\n: orphan event\n2002 : A\n");
        assert_eq!(d.period_count(), 1);
        assert_eq!(d.sections[0].periods[0].events, vec!["A"]);
    }

    #[test]
    fn test_crlf_and_indentation() {
        let d = parse("timeline\r\n\t2002 : A\r\n");
        assert_eq!(d.sections[0].periods[0].label, "2002");
    }
}
