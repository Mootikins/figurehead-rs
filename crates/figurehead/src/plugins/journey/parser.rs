//! Parser for user-journey diagram markup
//!
//! The journey grammar (mermaid `journey.jison`) is a purely line-oriented
//! lexer grammar: every statement is a single line, keywords are matched
//! case-insensitively, `#` starts a comment, and task data is the raw text
//! after the first `:` split again on `:` (see `journeyDb.addTask`). A
//! hand-rolled line scanner mirrors that lexer exactly and is used here
//! instead of a chumsky combinator tree, which would add no structure to a
//! grammar with no nesting or recursion.
//!
//! Tolerated beyond the jison grammar (never a parse error):
//! - YAML frontmatter block delimited by `---` lines at the top
//! - `\r\n` line endings, blank lines, leading indentation
//! - `%%` comment lines
//! - task lines with no `: score: actors` tail
//! - `accTitle` / `accDescr` (single-line and `{ ... }` block): parse-and-ignore

use super::database::{JourneyDatabase, JourneyTask};
use crate::core::{
    invalid_statement, skip, skip_accessibility, strip_prefix_ignore_case, Diagnostics, Source,
};
use thiserror::Error;
use tracing::{info, span, trace, Level};

/// Errors produced while parsing journey markup
#[derive(Debug, Error)]
pub enum JourneyParseError {
    /// The input did not start with the `journey` keyword
    #[error("expected 'journey' header, found '{found}' at line {line}")]
    MissingHeader {
        /// 1-based line number of the offending line
        line: usize,
        /// The line content that was found instead
        found: String,
    },
}

/// Case-insensitive keyword prefix match. Returns the rest of the line
/// (everything after the keyword) when `line` starts with `keyword`
/// followed by end-of-line or a non-alphanumeric character.
fn strip_keyword<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = strip_prefix_ignore_case(line, keyword)?;
    match rest.chars().next() {
        None => Some(rest),
        Some(c) if !c.is_alphanumeric() => Some(rest),
        Some(_) => None,
    }
}

/// Parse a task line into a [`JourneyTask`].
///
/// Grammar: `taskName : taskData` where `taskData` is split on `:` into
/// `score` and a comma-separated actor list; extra pieces are ignored,
/// exactly like `journeyDb.addTask`.
fn parse_task(line: &str) -> Option<JourneyTask> {
    let (name, data) = match line.split_once(':') {
        Some((name, data)) => (name.trim(), Some(data)),
        // mermaid rejects a bare task name; we render it with no score
        None => (line.trim(), None),
    };
    if name.is_empty() {
        return None;
    }

    let mut score = None;
    let mut actors = Vec::new();
    if let Some(data) = data {
        let mut pieces = data.split(':');
        score = pieces.next().and_then(|s| s.trim().parse::<f64>().ok());
        if let Some(people) = pieces.next() {
            actors = people
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
        }
        // Any further pieces are ignored, matching journeyDb.addTask
    }

    Some(JourneyTask {
        name: name.to_string(),
        score,
        actors,
    })
}

/// Parse journey markup into a [`JourneyDatabase`].
///
/// Each line that the parser drops goes to `diagnostics`.
pub fn parse_journey(
    input: &str,
    diagnostics: &mut Diagnostics,
) -> Result<JourneyDatabase, JourneyParseError> {
    let parse_span = span!(Level::INFO, "parse_journey", input_len = input.len());
    let _enter = parse_span.enter();
    trace!("starting journey parse");

    let mut db = JourneyDatabase::new();
    let mut seen_header = false;
    let source = Source::new(input);

    for line in skip_accessibility(source.lines()) {
        let number = line.number;
        let line_no = Some(number);
        // `#` starts a comment anywhere in a line (jison: `\#[^\n]*`)
        let mut line = line.text.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }

        if !seen_header {
            match strip_keyword(line, "journey") {
                Some(rest) => {
                    seen_header = true;
                    trace!(line = line_no, "found journey header");
                    // Mermaid reads text after the keyword as a statement.
                    line = rest.trim();
                    if line.is_empty() {
                        continue;
                    }
                }
                None => {
                    return Err(JourneyParseError::MissingHeader {
                        line: number,
                        found: line.to_string(),
                    })
                }
            }
        }

        // A statement ends at `;`. Mermaid rejects text after it.
        let (statement, after) = line.split_once(';').unwrap_or((line, ""));
        if !after.trim().is_empty() {
            skip!(diagnostics, line_no, line, "text after ';' is not valid");
        }
        if let Some(rest) = strip_keyword(statement, "title") {
            db.title = Some(rest.trim().to_string());
            trace!(title = ?db.title, "parsed title");
        } else if strip_keyword(statement, "accTitle").is_some()
            || strip_keyword(statement, "accDescr").is_some()
        {
            // `skip_accessibility` takes the valid forms, with `:` or `{`.
            skip!(diagnostics, line_no, line, invalid_statement("journey"));
        } else if let Some(rest) = strip_keyword(statement, "section") {
            // section name stops at `:` per the jison lexer
            let (name, after) = rest.split_once(':').unwrap_or((rest, ""));
            if !after.trim().is_empty() {
                skip!(
                    diagnostics,
                    line_no,
                    line,
                    "text after the section name is not valid"
                );
            }
            let name = name.trim().to_string();
            trace!(section = %name, "parsed section");
            db.add_section(name);
        } else {
            match parse_task(statement.trim_end()) {
                Some(task) => {
                    trace!(task = %task.name, score = ?task.score, "parsed task");
                    db.add_task(task);
                }
                None => skip!(diagnostics, line_no, line, "a task needs a name"),
            }
        }
    }

    info!(
        sections = db.section_count(),
        tasks = db.task_count(),
        "journey parsing completed"
    );
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_doc_example() {
        let db = parse_journey(
            "journey\ntitle My working day\nsection Go to work\nMake tea: 5: Me\nGo upstairs: 3: Me\nDo work: 1: Me, Cat\nsection Go home\nGo downstairs: 5: Me\nSit down: 5: Me\n", &mut Diagnostics::default())
        .unwrap();
        assert_eq!(db.title.as_deref(), Some("My working day"));
        assert_eq!(db.section_count(), 2);
        assert_eq!(db.task_count(), 5);
        let do_work = &db.sections[0].tasks[2];
        assert_eq!(do_work.name, "Do work");
        assert_eq!(do_work.score, Some(1.0));
        assert_eq!(do_work.actors, vec!["Me", "Cat"]);
    }

    #[test]
    fn missing_header_is_an_error() {
        assert!(parse_journey("pie\n\"a\": 1\n", &mut Diagnostics::default()).is_err());
    }

    #[test]
    fn keyword_prefix_does_not_match_longer_words() {
        // "sectional" is a task, not a section
        let db = parse_journey(
            "journey\nsectional sofa: 3: Me\n",
            &mut Diagnostics::default(),
        )
        .unwrap();
        assert_eq!(db.sections.len(), 1);
        assert_eq!(db.sections[0].name, None);
        assert_eq!(db.sections[0].tasks[0].name, "sectional sofa");
    }

    #[test]
    fn hash_comments_are_stripped() {
        let db = parse_journey(
            "journey\nsection S # trailing\nTask: 3: Me # note\n",
            &mut Diagnostics::default(),
        )
        .unwrap();
        assert_eq!(db.sections[0].name.as_deref(), Some("S"));
        assert_eq!(db.sections[0].tasks[0].actors, vec!["Me"]);
    }

    #[test]
    fn score_only_task_data() {
        let db = parse_journey("journey\nTask: 4\n", &mut Diagnostics::default()).unwrap();
        let task = &db.sections[0].tasks[0];
        assert_eq!(task.score, Some(4.0));
        assert!(task.actors.is_empty());
    }

    #[test]
    fn unparsable_score_is_none() {
        let db = parse_journey("journey\nTask: high: Me\n", &mut Diagnostics::default()).unwrap();
        assert_eq!(db.sections[0].tasks[0].score, None);
    }

    #[test]
    fn frontmatter_is_skipped() {
        let db = parse_journey(
            "\n---\ntitle: nope\n---\njourney\ntitle Real\nTask: 3: Me\n",
            &mut Diagnostics::default(),
        )
        .unwrap();
        assert_eq!(db.title.as_deref(), Some("Real"));
        assert_eq!(db.task_count(), 1);
    }

    #[test]
    fn acc_descr_block_is_skipped() {
        let db = parse_journey(
            "journey\naccDescr {\n multi\n line\n}\nTask: 3: Me\n",
            &mut Diagnostics::default(),
        )
        .unwrap();
        assert_eq!(db.task_count(), 1);
    }

    #[test]
    fn empty_input_after_header_is_ok() {
        let db = parse_journey("journey\n", &mut Diagnostics::default()).unwrap();
        assert_eq!(db.task_count(), 0);
        assert_eq!(db.section_count(), 0);
    }
}
