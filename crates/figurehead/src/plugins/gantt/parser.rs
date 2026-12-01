//! Parser for mermaid gantt syntax
//!
//! Statement grammar (mirrors upstream `gantt.jison` + `ganttDb.js`):
//! - header: `gantt`
//! - `dateFormat <fmt>` (dayjs-style tokens, see [`super::date::DateFormat`])
//! - `title <text>`, `section <name>`
//! - `excludes <weekends|weekday|date ...>`, `includes <date ...>`,
//!   `weekend friday|saturday`, `inclusiveEndDates`
//! - tolerated and ignored: `axisFormat`, `tickInterval`, `todayMarker`,
//!   `topAxis`, `weekday <day>`, `click ...`, accessibility statements
//! - task lines: `Name : [tags,] [id,] [start,] <end>` where tags are
//!   `active|done|crit|milestone|vert`, start is a date or `after id [id...]`,
//!   and end is a date, a duration (`30d`, `2w`, `12h`, ...), or `until id`.
//!
//! The driver is line-oriented (statements never span lines upstream either);
//! task metadata pieces are parsed with chumsky combinators.

use super::database::{Excludes, GanttDatabase, Task, TaskTags, WeekendStart};
use super::date::{add_months, DateFormat, MINUTES_PER_DAY};
use chumsky::prelude::*;
use thiserror::Error;
use tracing::{debug, span, trace, warn, Level};

/// Maximum task length when `excludes` is set: 100 years. The schedule loop
/// runs once per day, and real tasks are much shorter.
const MAX_TASK_MINUTES_WITH_EXCLUDES: i64 = 36_525 * MINUTES_PER_DAY;

/// Latest end that a duration can give: 100,000,000 days after 1970, the
/// limit of a JavaScript `Date`. It keeps all later time arithmetic in `i64`.
const MAX_END_MINUTES: i64 = 100_000_000 * MINUTES_PER_DAY;

/// Errors produced while parsing gantt markup
#[derive(Debug, Error)]
pub enum GanttError {
    #[error("gantt parse error at line {line}: {message}")]
    Syntax { line: usize, message: String },
    #[error("missing `gantt` header")]
    MissingHeader,
    #[error("gantt schedule error: {message}")]
    Schedule { message: String },
}

fn syntax_err(line: usize, message: impl Into<String>) -> GanttError {
    GanttError::Syntax {
        line,
        message: message.into(),
    }
}

/// Duration unit shorthand (`5d`, `2w`, `12h`, ...)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DurationUnit {
    Millis,
    Seconds,
    Minutes,
    Hours,
    Days,
    Weeks,
    Months,
    Years,
}

/// Unresolved task start specification
#[derive(Debug, Clone)]
enum StartSpec {
    /// Explicit date in minutes since epoch
    Date(i64),
    /// End of the previous task in document order
    PrevEnd,
    /// Latest end among the referenced task ids
    After(Vec<String>),
}

/// Unresolved task end specification
#[derive(Debug, Clone)]
enum EndSpec {
    /// Explicit date in minutes since epoch
    Date(i64),
    /// Start + duration
    Duration(f64, DurationUnit),
    /// Earliest start among the referenced task ids
    Until(Vec<String>),
}

/// A task before schedule resolution
#[derive(Debug, Clone)]
struct RawTask {
    line: usize,
    name: String,
    id: String,
    section: Option<String>,
    tags: TaskTags,
    start: StartSpec,
    end: EndSpec,
}

/// Gantt syntax parser
#[derive(Debug, Default)]
pub struct GanttParser;

impl GanttParser {
    pub fn new() -> Self {
        Self
    }

    /// Parse full gantt markup into a resolved database
    pub fn parse(&self, input: &str) -> Result<GanttDatabase, GanttError> {
        let parse_span = span!(Level::INFO, "parse_gantt", input_len = input.len());
        let _enter = parse_span.enter();
        trace!("Starting gantt parsing");

        let mut state = ParseState::default();
        let mut seen_header = false;
        let mut in_acc_descr_block = false;
        let mut in_frontmatter = false;
        let mut frontmatter_done = false;

        for (idx, raw_line) in input.lines().enumerate() {
            let line_no = idx + 1;
            let line = raw_line.trim_end_matches('\r');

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

            if !seen_header {
                if trimmed.eq_ignore_ascii_case("gantt") {
                    seen_header = true;
                    continue;
                }
                return Err(syntax_err(
                    line_no,
                    format!("expected `gantt` header, found `{trimmed}`"),
                ));
            }

            if state.parse_statement(trimmed, line_no)? {
                in_acc_descr_block = true;
            }
        }

        if !seen_header {
            return Err(GanttError::MissingHeader);
        }

        let excludes = state.build_excludes();
        let tasks = resolve_schedule(&state.tasks, &excludes)?;
        debug!(
            task_count = tasks.len(),
            has_title = state.title.is_some(),
            "Parsed gantt"
        );
        Ok(GanttDatabase {
            title: state.title,
            tasks,
            excludes,
        })
    }
}

/// Mutable state accumulated while walking statements
struct ParseState {
    title: Option<String>,
    date_format: DateFormat,
    inclusive_end_dates: bool,
    weekend_start: WeekendStart,
    exclude_tokens: Vec<String>,
    include_tokens: Vec<String>,
    current_section: Option<String>,
    tasks: Vec<RawTask>,
    auto_id_counter: usize,
}

impl Default for ParseState {
    fn default() -> Self {
        Self {
            title: None,
            date_format: DateFormat::compile("YYYY-MM-DD"),
            inclusive_end_dates: false,
            weekend_start: WeekendStart::default(),
            exclude_tokens: Vec::new(),
            include_tokens: Vec::new(),
            current_section: None,
            tasks: Vec::new(),
            auto_id_counter: 0,
        }
    }
}

impl ParseState {
    /// Parse one non-empty statement line. Returns `true` when entering
    /// a multi-line `accDescr { ... }` block.
    fn parse_statement(&mut self, stmt: &str, line_no: usize) -> Result<bool, GanttError> {
        // Accessibility statements: parse and ignore
        let lower = stmt.to_ascii_lowercase();
        if lower.starts_with("acctitle") || lower.starts_with("accdescription") {
            return Ok(false);
        }
        if let Some(rest) = lower.strip_prefix("accdescr") {
            let rest = rest.trim_start();
            if rest.starts_with('{') && !rest.contains('}') {
                return Ok(true);
            }
            return Ok(false);
        }

        if let Some(value) = strip_keyword(stmt, "dateFormat") {
            self.date_format = DateFormat::compile(clean_value(value));
            trace!(value = clean_value(value), "Set dateFormat");
            return Ok(false);
        }
        // Terminal-meaningless statements: parse and ignore
        for kw in ["axisFormat", "tickInterval", "todayMarker", "weekday"] {
            if strip_keyword(stmt, kw).is_some() {
                trace!(keyword = kw, "Ignoring statement");
                return Ok(false);
            }
        }
        if let Some(value) = strip_keyword(stmt, "excludes") {
            self.exclude_tokens.extend(split_list(clean_value(value)));
            return Ok(false);
        }
        if let Some(value) = strip_keyword(stmt, "includes") {
            self.include_tokens.extend(split_list(clean_value(value)));
            return Ok(false);
        }
        if let Some(value) = strip_keyword(stmt, "weekend") {
            match clean_value(value).to_ascii_lowercase().as_str() {
                "friday" => self.weekend_start = WeekendStart::Friday,
                "saturday" => self.weekend_start = WeekendStart::Saturday,
                other => {
                    return Err(syntax_err(
                        line_no,
                        format!(
                            "invalid weekend start day `{other}` (expected friday or saturday)"
                        ),
                    ))
                }
            }
            return Ok(false);
        }
        if lower == "inclusiveenddates" {
            self.inclusive_end_dates = true;
            return Ok(false);
        }
        if lower == "topaxis" {
            return Ok(false);
        }
        if strip_keyword(stmt, "click").is_some() {
            return Ok(false);
        }
        if let Some(value) = strip_keyword(stmt, "title") {
            self.title = Some(value.trim().to_string());
            return Ok(false);
        }
        if let Some(value) = strip_keyword(stmt, "section") {
            self.current_section = Some(value.trim().to_string());
            return Ok(false);
        }

        // Task line: `text : metadata`
        if let Some((name, data)) = stmt.split_once(':') {
            let name = name.trim();
            if name.is_empty() {
                return Err(syntax_err(line_no, "task line has an empty name"));
            }
            let task = self.parse_task(name, data, line_no)?;
            self.tasks.push(task);
            return Ok(false);
        }

        Err(syntax_err(
            line_no,
            format!("unknown gantt statement: `{stmt}`"),
        ))
    }

    /// Parse the metadata after the `:` of a task line
    fn parse_task(
        &mut self,
        name: &str,
        data: &str,
        line_no: usize,
    ) -> Result<RawTask, GanttError> {
        // taskData lexes as `:[^#\n;]+` upstream: cut at `#` or `;`
        let data = data.split(['#', ';']).next().unwrap_or("");
        let mut items: Vec<&str> = data.split(',').map(str::trim).collect();
        if items == [""] {
            items.clear();
        }

        // Leading tags (any order, repeated scan like upstream getTaskTags)
        let mut tags = TaskTags::default();
        while let Some(first) = items.first() {
            let matched = match first.to_ascii_lowercase().as_str() {
                "active" => {
                    tags.active = true;
                    true
                }
                "done" => {
                    tags.done = true;
                    true
                }
                "crit" => {
                    tags.crit = true;
                    true
                }
                "milestone" => {
                    tags.milestone = true;
                    true
                }
                "vert" => {
                    tags.vert = true;
                    true
                }
                _ => false,
            };
            if !matched {
                break;
            }
            items.remove(0);
        }

        let (id, start, end_item) = match items.len() {
            0 => (None, StartSpec::PrevEnd, None),
            1 => (None, StartSpec::PrevEnd, Some(items[0])),
            2 => (None, self.parse_start(items[0], line_no)?, Some(items[1])),
            3 => (
                Some(items[0].to_string()),
                self.parse_start(items[1], line_no)?,
                Some(items[2]),
            ),
            n => {
                return Err(syntax_err(
                    line_no,
                    format!("too many metadata items in task line ({n}, expected at most 3)"),
                ))
            }
        };

        let end = match end_item {
            Some(item) => self.parse_end(item, line_no)?,
            // Tags only (e.g. a bare milestone): default to one day
            None => EndSpec::Duration(1.0, DurationUnit::Days),
        };

        let id = id.unwrap_or_else(|| {
            self.auto_id_counter += 1;
            format!("task{}", self.auto_id_counter)
        });

        Ok(RawTask {
            line: line_no,
            name: name.to_string(),
            id,
            section: self.current_section.clone(),
            tags,
            start,
            end,
        })
    }

    /// Parse a start item: `after id [id...]` or a date
    fn parse_start(&self, item: &str, line_no: usize) -> Result<StartSpec, GanttError> {
        if let Some(ids) = strip_keyword(item, "after") {
            let ids: Vec<String> = ids.split_whitespace().map(str::to_string).collect();
            if ids.is_empty() {
                return Err(syntax_err(line_no, "`after` requires at least one task id"));
            }
            return Ok(StartSpec::After(ids));
        }
        match self.parse_date(item) {
            Some(minutes) => Ok(StartSpec::Date(minutes)),
            None => Err(syntax_err(
                line_no,
                format!("invalid start date `{item}` for the configured dateFormat"),
            )),
        }
    }

    /// Parse an end item: `until id [id...]`, a date, or a duration
    fn parse_end(&self, item: &str, line_no: usize) -> Result<EndSpec, GanttError> {
        if let Some(ids) = strip_keyword(item, "until") {
            let ids: Vec<String> = ids.split_whitespace().map(str::to_string).collect();
            if ids.is_empty() {
                return Err(syntax_err(line_no, "`until` requires at least one task id"));
            }
            return Ok(EndSpec::Until(ids));
        }
        if let Some(minutes) = self.parse_date(item) {
            let minutes = if self.inclusive_end_dates {
                minutes + MINUTES_PER_DAY
            } else {
                minutes
            };
            return Ok(EndSpec::Date(minutes));
        }
        if let Ok((value, unit)) = duration().parse(item).into_result() {
            return Ok(EndSpec::Duration(value, unit));
        }
        Err(syntax_err(
            line_no,
            format!(
                "invalid task end `{item}` (expected a date, duration like `5d`, or `until id`)"
            ),
        ))
    }

    /// Parse a date per the configured format, falling back to ISO
    fn parse_date(&self, item: &str) -> Option<i64> {
        self.date_format
            .parse(item)
            .or_else(|| DateFormat::compile("YYYY-MM-DD").parse(item))
    }

    /// Resolve raw exclude/include tokens into an [`Excludes`] rule set
    fn build_excludes(&self) -> Excludes {
        let mut excludes = Excludes {
            weekend_start: self.weekend_start,
            ..Default::default()
        };
        for token in &self.exclude_tokens {
            let lower = token.to_ascii_lowercase();
            if lower == "weekends" {
                excludes.weekends = true;
            } else if let Some(weekday) = weekday_number(&lower) {
                excludes.weekdays.insert(weekday);
            } else if let Some(minutes) = self.parse_date(token) {
                excludes.dates.insert(minutes.div_euclid(MINUTES_PER_DAY));
            }
            // Unrecognized tokens are silently inert, like upstream
        }
        for token in &self.include_tokens {
            if let Some(minutes) = self.parse_date(token) {
                excludes
                    .includes
                    .insert(minutes.div_euclid(MINUTES_PER_DAY));
            }
        }
        excludes
    }
}

/// Resolve `after`/`until`/previous-task references into concrete times.
///
/// Uses a fixpoint loop so forward references (e.g. `until` a task defined
/// later) resolve in document order like upstream's second compile pass.
fn resolve_schedule(raw: &[RawTask], excludes: &Excludes) -> Result<Vec<Task>, GanttError> {
    let n = raw.len();
    let mut times: Vec<Option<(i64, i64)>> = vec![None; n];

    // Mermaid ignores `after`/`until` ids that don't match any task (with a
    // console warning) rather than erroring. Drop unknown ids up front so the
    // fixpoint loop only ever sees resolvable references; an emptied id list
    // is the marker for "no known reference, use the fallback anchor".
    let known = |id: &str| raw.iter().any(|t| t.id == id);
    let filter_ids = |ids: &[String], line: usize| -> Vec<String> {
        ids.iter()
            .filter(|id| {
                let is_known = known(id);
                if !is_known {
                    warn!(
                        line,
                        task_id = %id,
                        "unknown task id in `after`/`until`; ignoring reference like mermaid"
                    );
                }
                is_known
            })
            .cloned()
            .collect()
    };
    let starts: Vec<StartSpec> = raw
        .iter()
        .map(|t| match &t.start {
            StartSpec::After(ids) => StartSpec::After(filter_ids(ids, t.line)),
            other => other.clone(),
        })
        .collect();
    let ends: Vec<EndSpec> = raw
        .iter()
        .map(|t| match &t.end {
            EndSpec::Until(ids) => EndSpec::Until(filter_ids(ids, t.line)),
            other => other.clone(),
        })
        .collect();

    // Latest end among referenced ids; None = not yet resolvable
    let lookup = |ids: &[String], times: &[Option<(i64, i64)>]| -> Option<Vec<(i64, i64)>> {
        ids.iter()
            .map(|id| {
                let pos = raw.iter().position(|t| &t.id == id)?;
                times[pos]
            })
            .collect()
    };

    // Deviation from mermaid: upstream anchors an `after`/`until` with no
    // known ids at "today" (Date.now truncated to midnight), which would make
    // output depend on the wall clock. For deterministic output we anchor at
    // the latest end among already-resolved tasks instead (epoch 0 when no
    // task has resolved yet).
    let fallback_anchor = |times: &[Option<(i64, i64)>]| {
        times
            .iter()
            .flatten()
            .map(|&(_, end)| end)
            .max()
            .unwrap_or(0)
    };
    // Fallback resolution is deferred until nothing else can progress, so the
    // anchor reflects every task end that is independently resolvable.
    let mut allow_fallback = false;

    loop {
        let mut progress = false;
        for i in 0..n {
            if times[i].is_some() {
                continue;
            }
            let task = &raw[i];

            let start = match &starts[i] {
                StartSpec::Date(minutes) => Some(*minutes),
                StartSpec::PrevEnd => {
                    if i == 0 {
                        return Err(GanttError::Schedule {
                            message: format!(
                                "line {}: first task `{}` needs an explicit start date",
                                task.line, task.name
                            ),
                        });
                    }
                    times[i - 1].map(|(_, end)| end)
                }
                StartSpec::After(ids) if ids.is_empty() => {
                    allow_fallback.then(|| fallback_anchor(&times))
                }
                StartSpec::After(ids) => lookup(ids, &times)
                    .map(|deps| deps.iter().map(|&(_, end)| end).max().unwrap_or(0)),
            };
            let Some(start) = start else { continue };

            let end = match &ends[i] {
                EndSpec::Date(minutes) => Some(*minutes),
                EndSpec::Duration(value, unit) => Some(add_duration(start, *value, *unit)),
                EndSpec::Until(ids) if ids.is_empty() => {
                    allow_fallback.then(|| fallback_anchor(&times))
                }
                EndSpec::Until(ids) => lookup(ids, &times)
                    .map(|deps| deps.iter().map(|&(s, _)| s).min().unwrap_or(start)),
            };
            let Some(mut end) = end else { continue };

            if matches!(ends[i], EndSpec::Duration(..)) && end > MAX_END_MINUTES {
                return Err(GanttError::Schedule {
                    message: format!("line {}: task `{}` ends too late", task.line, task.name),
                });
            }
            if end < start {
                end = start;
            }
            // Excluded days push duration-derived ends to the right
            // (upstream checkTaskDates/fixTaskDates, day granularity)
            if !excludes.is_empty() && matches!(ends[i], EndSpec::Duration(..)) {
                let mut cursor = start + MINUTES_PER_DAY;
                while cursor <= end {
                    if end - start > MAX_TASK_MINUTES_WITH_EXCLUDES {
                        return Err(GanttError::Schedule {
                            message: format!(
                                "line {}: task `{}` is longer than 100 years with `excludes` applied",
                                task.line, task.name
                            ),
                        });
                    }
                    if excludes.is_minute_excluded(cursor) {
                        end += MINUTES_PER_DAY;
                    }
                    cursor += MINUTES_PER_DAY;
                }
            }

            times[i] = Some((start, end));
            progress = true;
        }
        if times.iter().all(Option::is_some) {
            break;
        }
        if !progress {
            // Nothing resolved this pass. If an unresolved task is blocked
            // only on a fallback anchor, allow fallback resolution and retry
            // once; otherwise (or if fallback already failed) it's circular.
            let fallback_possible = (0..n).any(|i| {
                times[i].is_none()
                    && (matches!(&starts[i], StartSpec::After(ids) if ids.is_empty())
                        || matches!(&ends[i], EndSpec::Until(ids) if ids.is_empty()))
            });
            if allow_fallback || !fallback_possible {
                let stuck: Vec<&str> = raw
                    .iter()
                    .zip(&times)
                    .filter(|(_, t)| t.is_none())
                    .map(|(t, _)| t.name.as_str())
                    .collect();
                return Err(GanttError::Schedule {
                    message: format!(
                        "circular or unresolvable task dependencies involving: {}",
                        stuck.join(", ")
                    ),
                });
            }
            allow_fallback = true;
        } else {
            allow_fallback = false;
        }
    }

    Ok(raw
        .iter()
        .zip(times)
        .map(|(task, time)| {
            let (start_minutes, end_minutes) = time.expect("all tasks resolved");
            Task {
                name: task.name.clone(),
                id: task.id.clone(),
                section: task.section.clone(),
                tags: task.tags,
                start_minutes,
                end_minutes,
            }
        })
        .collect())
}

/// Add a duration to a start time (minutes since epoch)
fn add_duration(start: i64, value: f64, unit: DurationUnit) -> i64 {
    let minutes = |scale: f64| start.saturating_add((value * scale).round() as i64);
    match unit {
        DurationUnit::Millis => minutes(1.0 / 60_000.0),
        DurationUnit::Seconds => minutes(1.0 / 60.0),
        DurationUnit::Minutes => minutes(1.0),
        DurationUnit::Hours => minutes(60.0),
        DurationUnit::Days => minutes(MINUTES_PER_DAY as f64),
        DurationUnit::Weeks => minutes(7.0 * MINUTES_PER_DAY as f64),
        DurationUnit::Months | DurationUnit::Years => {
            let months = if unit == DurationUnit::Years {
                value * 12.0
            } else {
                value
            };
            if months.fract() == 0.0 {
                // Calendar-aware month addition, preserving time of day
                let days = start.div_euclid(MINUTES_PER_DAY);
                let rem = start.rem_euclid(MINUTES_PER_DAY);
                // The caller rejects the capped value.
                let months = months.min(MAX_END_MINUTES as f64) as i64;
                add_months(days, months) * MINUTES_PER_DAY + rem
            } else {
                minutes(
                    30.0 * MINUTES_PER_DAY as f64
                        * if unit == DurationUnit::Years {
                            12.0
                        } else {
                            1.0
                        },
                )
            }
        }
    }
}

/// Strip an inline `%% ...` comment
fn strip_inline_comment(line: &str) -> &str {
    match line.find("%%") {
        Some(idx) => &line[..idx],
        None => line,
    }
}

/// Case-insensitively strip a statement keyword, requiring a whitespace
/// boundary (upstream keyword tokens are `keyword\s...`)
fn strip_keyword<'a>(stmt: &'a str, kw: &str) -> Option<&'a str> {
    if stmt.len() > kw.len() && stmt[..kw.len()].eq_ignore_ascii_case(kw) {
        let rest = &stmt[kw.len()..];
        if rest.starts_with([' ', '\t']) {
            return Some(rest.trim_start());
        }
    }
    None
}

/// Cut a keyword value at `#`/`;` (upstream token exclusions) and trim
fn clean_value(value: &str) -> &str {
    value.split(['#', ';']).next().unwrap_or("").trim()
}

/// ISO weekday number (Monday = 1 ... Sunday = 7) for a lowercase day name
fn weekday_number(name: &str) -> Option<u32> {
    match name {
        "monday" => Some(1),
        "tuesday" => Some(2),
        "wednesday" => Some(3),
        "thursday" => Some(4),
        "friday" => Some(5),
        "saturday" => Some(6),
        "sunday" => Some(7),
        _ => None,
    }
}

/// Split an excludes/includes list on whitespace and commas
fn split_list(value: &str) -> Vec<String> {
    value
        .split([' ', '\t', ','])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Chumsky parser for a duration like `30d`, `2w`, `12h`, `1.5d`, `500ms`
fn duration<'src>() -> impl Parser<'src, &'src str, (f64, DurationUnit)> {
    let digits = one_of("0123456789").repeated().at_least(1);
    let number = digits
        .then(just('.').then(digits).or_not())
        .to_slice()
        .map(|s: &str| s.parse().unwrap_or(0.0));
    let unit = choice((
        just("ms").to(DurationUnit::Millis),
        just('y').to(DurationUnit::Years),
        just('M').to(DurationUnit::Months),
        just('w').to(DurationUnit::Weeks),
        just('d').to(DurationUnit::Days),
        just('h').to(DurationUnit::Hours),
        just('m').to(DurationUnit::Minutes),
        just('s').to(DurationUnit::Seconds),
    ));
    number.then(unit).then_ignore(end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::gantt::date::days_from_civil;

    fn parse(input: &str) -> GanttDatabase {
        GanttParser::new().parse(input).expect("should parse")
    }

    fn day_min(y: i64, m: u32, d: u32) -> i64 {
        days_from_civil(y, m, d) * MINUTES_PER_DAY
    }

    #[test]
    fn parses_doc_intro_example() {
        let db = parse(
            "gantt\n    title A Gantt Diagram\n    dateFormat YYYY-MM-DD\n    section Section\n        A task          :a1, 2014-01-01, 30d\n        Another task    :after a1, 20d\n    section Another\n        Task in Another :2014-01-12, 12d\n        another task    :24d\n",
        );
        assert_eq!(db.title.as_deref(), Some("A Gantt Diagram"));
        assert_eq!(db.tasks.len(), 4);
        assert_eq!(db.tasks[0].id, "a1");
        assert_eq!(db.tasks[0].start_minutes, day_min(2014, 1, 1));
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 31));
        // after a1 -> starts at a1's end
        assert_eq!(db.tasks[1].start_minutes, day_min(2014, 1, 31));
        assert_eq!(db.tasks[1].end_minutes, day_min(2014, 2, 20));
        // bare duration -> starts at previous task's end
        assert_eq!(db.tasks[3].start_minutes, db.tasks[2].end_minutes);
        assert_eq!(db.tasks[0].section.as_deref(), Some("Section"));
        assert_eq!(db.tasks[2].section.as_deref(), Some("Another"));
    }

    #[test]
    fn parses_tags_in_any_order() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n a :crit, done, 2014-01-06, 24h\n b :active, crit, 3d\n m :milestone, 2014-01-10, 0d\n",
        );
        assert!(db.tasks[0].tags.crit && db.tasks[0].tags.done);
        assert!(db.tasks[1].tags.active && db.tasks[1].tags.crit);
        assert!(db.tasks[2].tags.milestone);
        // 24h duration
        assert_eq!(
            db.tasks[0].end_minutes - db.tasks[0].start_minutes,
            MINUTES_PER_DAY
        );
        // milestone zero length
        assert_eq!(db.tasks[2].end_minutes, db.tasks[2].start_minutes);
    }

    #[test]
    fn parses_explicit_date_range() {
        let db = parse("gantt\n dateFormat YYYY-MM-DD\n a :done, des1, 2014-01-06, 2014-01-08\n");
        assert_eq!(db.tasks[0].id, "des1");
        assert_eq!(db.tasks[0].start_minutes, day_min(2014, 1, 6));
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 8));
    }

    #[test]
    fn resolves_after_with_multiple_ids() {
        // From the docs: cherry starts after the later of b and a
        let db = parse(
            "gantt\n apple :a, 2017-07-20, 1w\n banana :crit, b, 2017-07-23, 1d\n cherry :active, c, after b a, 1d\n",
        );
        let apple_end = day_min(2017, 7, 27);
        assert_eq!(db.tasks[2].start_minutes, apple_end);
    }

    #[test]
    fn resolves_until_forward_reference() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n a :2014-01-01, until ms1\n m :milestone, ms1, 2014-01-10, 0d\n",
        );
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 10));
    }

    #[test]
    fn kiwi_until_multiple_ids() {
        let db = parse(
            "gantt\n apple :a, 2017-07-20, 1w\n banana :crit, b, 2017-07-23, 1d\n cherry :active, c, after b a, 1d\n kiwi   :d, 2017-07-20, until b c\n",
        );
        // earliest start among b and c: banana starts 07-23
        assert_eq!(db.tasks[3].end_minutes, day_min(2017, 7, 23));
    }

    #[test]
    fn weekend_excludes_extend_durations() {
        // 2014-01-09 (Thu) + 3d crosses Sat+Sun -> ends Tue 01-14
        let db = parse("gantt\n dateFormat YYYY-MM-DD\n excludes weekends\n a :2014-01-09, 3d\n");
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 14));
    }

    #[test]
    fn explicit_end_dates_are_not_extended() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n excludes weekends\n a :2014-01-09, 2014-01-11\n",
        );
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 11));
    }

    #[test]
    fn excludes_specific_dates_and_weekdays() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n excludes 2014-01-07 friday\n a :2014-01-06, 2d\n",
        );
        // 01-07 excluded -> 2d from 01-06 ends 01-09 instead of 01-08
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 9));
        assert!(db.excludes.weekdays.contains(&5));
    }

    #[test]
    fn dd_mm_yyyy_dateformat() {
        let db = parse("gantt\n dateFormat DD-MM-YYYY\n a :06-01-2014, 2d\n");
        assert_eq!(db.tasks[0].start_minutes, day_min(2014, 1, 6));
    }

    #[test]
    fn inclusive_end_dates() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n inclusiveEndDates\n a :2014-01-06, 2014-01-08\n",
        );
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 9));
    }

    #[test]
    fn tolerated_statements_do_not_error() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n axisFormat %m/%d\n tickInterval 1week\n todayMarker off\n weekday monday\n topAxis\n accTitle: hi\n accDescr: there\n accDescr {\n multi\n }\n click a1 href \"http://x\"\n %% comment\n a :a1, 2014-01-01, 1d\n",
        );
        assert_eq!(db.tasks.len(), 1);
    }

    #[test]
    fn auto_ids_are_generated() {
        let db = parse("gantt\n a :2014-01-01, 1d\n b :1d\n c :x, 2014-01-05, 1d\n");
        assert_eq!(db.tasks[0].id, "task1");
        assert_eq!(db.tasks[1].id, "task2");
        assert_eq!(db.tasks[2].id, "x");
    }

    #[test]
    fn hash_comment_in_task_data() {
        let db = parse("gantt\n a :2014-01-01, 1d # trailing note\n");
        assert_eq!(db.tasks.len(), 1);
        assert_eq!(
            db.tasks[0].end_minutes - db.tasks[0].start_minutes,
            MINUTES_PER_DAY
        );
    }

    #[test]
    fn unknown_after_id_warns_and_falls_back() {
        // mermaid ignores unknown ids and falls back instead of erroring;
        // we anchor the fallback at the latest known task end for determinism
        let db =
            parse("gantt\n dateFormat YYYY-MM-DD\n a :a1, 2014-01-01, 2d\n b :after nope, 1d\n");
        assert_eq!(db.tasks.len(), 2);
        assert_eq!(db.tasks[1].start_minutes, db.tasks[0].end_minutes);
        assert_eq!(
            db.tasks[1].end_minutes - db.tasks[1].start_minutes,
            MINUTES_PER_DAY
        );
    }

    #[test]
    fn unknown_after_id_with_no_known_tasks_anchors_at_epoch() {
        // no known task ends exist, so the deterministic fallback anchor is 0
        let db = parse("gantt\n a :after nope, 1d\n");
        assert_eq!(db.tasks.len(), 1);
        assert_eq!(db.tasks[0].start_minutes, 0);
        assert_eq!(db.tasks[0].end_minutes, MINUTES_PER_DAY);
    }

    #[test]
    fn after_mixes_known_and_unknown_ids() {
        // mermaid skips unknown ids and uses the latest end among known ones
        let db =
            parse("gantt\n dateFormat YYYY-MM-DD\n a :a1, 2014-01-01, 2d\n b :after a1 nope, 1d\n");
        assert_eq!(db.tasks[1].start_minutes, db.tasks[0].end_minutes);
    }

    #[test]
    fn unknown_until_id_warns_and_falls_back() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n a :a1, 2014-01-01, 2d\n b :2014-01-01, until nope\n",
        );
        // fallback anchor = latest known end (a's end)
        assert_eq!(db.tasks[1].end_minutes, db.tasks[0].end_minutes);
    }

    #[test]
    fn first_task_without_start_errors() {
        let err = GanttParser::new().parse("gantt\n a :3d\n").unwrap_err();
        assert!(matches!(err, GanttError::Schedule { .. }));
    }

    #[test]
    fn invalid_date_errors_with_line() {
        let err = GanttParser::new()
            .parse("gantt\n a :not-a-date, 1d\n")
            .unwrap_err();
        match err {
            GanttError::Syntax { line, .. } => assert_eq!(line, 2),
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn no_tasks_is_empty_chart() {
        // mermaid renders an empty chart for config-only gantt input
        let db = GanttParser::new().parse("gantt\n title Empty\n").unwrap();
        assert!(db.tasks.is_empty());
        assert_eq!(db.title.as_deref(), Some("Empty"));
    }

    #[test]
    fn missing_header_errors() {
        let err = GanttParser::new().parse("pie\n \"a\": 1\n").unwrap_err();
        assert!(matches!(err, GanttError::Syntax { .. }));
    }

    #[test]
    fn weekend_friday_start() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n excludes weekends\n weekend friday\n a :2014-01-09, 2d\n",
        );
        // Thu 01-09 + 2d crosses Fri+Sat -> ends Mon 01-13
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 13));
    }

    #[test]
    fn durations_in_various_units() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n a :2014-01-01, 2w\n b :2014-01-01, 1M\n c :2014-01-01, 90m\n",
        );
        assert_eq!(db.tasks[0].end_minutes, day_min(2014, 1, 15));
        assert_eq!(db.tasks[1].end_minutes, day_min(2014, 2, 1));
        assert_eq!(db.tasks[2].end_minutes, day_min(2014, 1, 1) + 90);
    }

    #[test]
    fn vert_tag_parses() {
        let db = parse(
            "gantt\n dateFormat YYYY-MM-DD\n a :2014-01-01, 5d\n launch :vert, 2014-01-03, 0d\n",
        );
        assert!(db.tasks[1].tags.vert);
    }
}
