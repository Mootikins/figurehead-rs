//! ASCII/Unicode renderer for gantt diagrams
//!
//! Classic terminal gantt layout: optional title, a date-scale header
//! (granularity auto-picked from the total span), then one row per task
//! with section-grouped names on the left and time-positioned bars on the
//! right. Done/active/future tasks use distinct fills, milestones render
//! as a diamond, `crit` tasks get a `!` marker, `vert` tasks become a
//! full-height vertical line, and excluded days are shaded.

use super::database::{GanttDatabase, Task};
use super::date::{format_iso, format_month_day, iso_weekday, MINUTES_PER_DAY};
use crate::core::{CharacterSet, RenderConfig};
use tracing::{debug, span, Level};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Maximum total output width in columns
const MAX_WIDTH: usize = 120;
/// Maximum width of the task-name column
const MAX_NAME_WIDTH: usize = 34;

/// Drawing characters, selected by [`CharacterSet`]
struct Glyphs {
    done: char,
    active: char,
    future: char,
    milestone: char,
    crit: char,
    vert: char,
    ruler: char,
    tick: char,
    shade: char,
    ellipsis: &'static str,
}

fn glyphs(style: CharacterSet) -> Glyphs {
    if style.is_ascii() {
        Glyphs {
            done: '#',
            active: '=',
            future: '-',
            milestone: '*',
            crit: '!',
            vert: '|',
            ruler: '-',
            tick: '+',
            shade: '.',
            ellipsis: "..",
        }
    } else {
        Glyphs {
            done: '█',
            active: '▓',
            future: '░',
            milestone: '◆',
            crit: '!',
            vert: '│',
            ruler: '─',
            tick: '┬',
            shade: '·',
            ellipsis: "…",
        }
    }
}

/// Gantt renderer
pub struct GanttRenderer {
    config: RenderConfig,
}

/// One output row: a section header or a task bar
enum Row<'a> {
    Section(&'a str),
    Task(&'a Task),
}

impl GanttRenderer {
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the gantt chart to a string
    pub fn render(&self, db: &GanttDatabase) -> String {
        let render_span = span!(Level::INFO, "render_gantt", task_count = db.tasks.len());
        let _enter = render_span.enter();

        // Config-only input (no tasks): mermaid renders an empty chart
        if db.tasks.is_empty() {
            return db.title.clone().unwrap_or_default();
        }

        let g = glyphs(self.config.style);

        // --- Row model: section headers interleaved with tasks ---
        let mut rows: Vec<Row> = Vec::new();
        let mut current_section: Option<&str> = None;
        for task in &db.tasks {
            let section = task.section.as_deref();
            if section != current_section {
                if let Some(name) = section {
                    rows.push(Row::Section(name));
                }
                current_section = section;
            }
            rows.push(Row::Task(task));
        }
        let has_sections = db.tasks.iter().any(|t| t.section.is_some());
        let indent = if has_sections { 2 } else { 0 };

        // --- Name column width ---
        let mut name_w = 0usize;
        for row in &rows {
            let w = match row {
                Row::Section(name) => name.width(),
                Row::Task(task) => task.name.width() + indent,
            };
            name_w = name_w.max(w);
        }
        let name_w = name_w.clamp(4, MAX_NAME_WIDTH);
        let left_w = name_w + 2;

        // --- Time scale ---
        let min_start = db.min_start().unwrap_or(0);
        let max_end = db.max_end().unwrap_or(min_start);
        // Align chart bounds to days, or to hours for sub-day schedules
        let align = if max_end - min_start < MINUTES_PER_DAY {
            60
        } else {
            MINUTES_PER_DAY
        };
        let origin = min_start.div_euclid(align) * align;
        let mut end_aligned = -(-max_end).div_euclid(align) * align; // ceil
        if end_aligned <= origin {
            end_aligned = origin + align;
        }
        let span_minutes = end_aligned - origin;

        let chart_max = MAX_WIDTH.saturating_sub(left_w).max(20) as i64;
        let mpc = minutes_per_char(span_minutes, chart_max);
        let width = (span_minutes as f64 / mpc as f64).ceil().max(1.0) as usize;
        let col = |minutes: i64| -> usize {
            let c = ((minutes - origin) as f64 / mpc as f64).round();
            (c.max(0.0) as usize).min(width)
        };

        // --- Header: tick labels + ruler ---
        let step = tick_step(mpc);
        let ticks = tick_positions(origin, span_minutes, step);
        let mut label_row = vec![' '; width];
        let mut ruler_row = vec![g.ruler; width];
        let mut next_free = 0usize;
        let mut first_label = true;
        for &tick in &ticks {
            let c = col(tick);
            if c >= width {
                continue;
            }
            ruler_row[c] = g.tick;
            let label = tick_label(tick, step, first_label);
            if c >= next_free && c + label.len() <= width {
                for (i, ch) in label.chars().enumerate() {
                    label_row[c + i] = ch;
                }
                next_free = c + label.len() + 1;
                first_label = false;
            }
        }

        // --- Body rows ---
        let mut chart_rows: Vec<Vec<char>> = Vec::with_capacity(rows.len());
        for row in &rows {
            let mut cells: Vec<char> = (0..width)
                .map(|c| {
                    let day = (origin + c as i64 * mpc + mpc / 2).div_euclid(MINUTES_PER_DAY);
                    if matches!(row, Row::Task(_))
                        && !db.excludes.is_empty()
                        && db.excludes.is_excluded(day)
                    {
                        g.shade
                    } else {
                        ' '
                    }
                })
                .collect();
            if let Row::Task(task) = row {
                draw_task(&mut cells, task, &g, width, &col);
            }
            chart_rows.push(cells);
        }

        // --- Vertical marker overlay ---
        for task in db.tasks.iter().filter(|t| t.tags.vert) {
            let c = col(task.start_minutes).min(width.saturating_sub(1));
            for cells in &mut chart_rows {
                cells[c] = g.vert;
            }
        }

        // --- Assemble output ---
        let total_width = left_w + width;
        let mut lines: Vec<String> = Vec::new();
        if let Some(title) = &db.title {
            let tw = title.width();
            let pad = total_width.saturating_sub(tw) / 2;
            lines.push(format!("{}{}", " ".repeat(pad), title));
            lines.push(String::new());
        }
        let gutter = " ".repeat(left_w);
        lines.push(format!("{gutter}{}", label_row.iter().collect::<String>()));
        lines.push(format!("{gutter}{}", ruler_row.iter().collect::<String>()));
        for (row, cells) in rows.iter().zip(&chart_rows) {
            let name = match row {
                Row::Section(name) => truncate_to_width(name, name_w, g.ellipsis),
                Row::Task(task) => {
                    let text =
                        truncate_to_width(&task.name, name_w.saturating_sub(indent), g.ellipsis);
                    format!("{}{}", " ".repeat(indent), text)
                }
            };
            let pad = " ".repeat(left_w.saturating_sub(name.width()));
            lines.push(format!("{name}{pad}{}", cells.iter().collect::<String>()));
        }

        // --- Legend ---
        let legend = build_legend(db, &g);
        if !legend.is_empty() {
            lines.push(String::new());
            lines.push(legend);
        }

        let mut output = lines
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        output.push('\n');
        debug!(
            lines = lines.len(),
            width = total_width,
            minutes_per_char = mpc,
            "Rendered gantt"
        );
        output
    }
}

/// Draw a task's bar/milestone into a row of cells
fn draw_task(
    cells: &mut [char],
    task: &Task,
    g: &Glyphs,
    width: usize,
    col: &dyn Fn(i64) -> usize,
) {
    if width == 0 {
        return;
    }
    let marker_after = if task.tags.milestone {
        let mid = (task.start_minutes + task.end_minutes) / 2;
        let c = col(mid).min(width - 1);
        cells[c] = g.milestone;
        c + 1
    } else if task.tags.vert {
        // Rendered by the overlay pass; keep the row for the name
        return;
    } else {
        let start = col(task.start_minutes);
        let end = col(task.end_minutes).max(start + 1);
        let fill = if task.tags.done {
            g.done
        } else if task.tags.active {
            g.active
        } else {
            g.future
        };
        for cell in cells
            .iter_mut()
            .take(end.min(width))
            .skip(start.min(width - 1))
        {
            *cell = fill;
        }
        end
    };
    if task.tags.crit && marker_after < width {
        cells[marker_after] = g.crit;
    }
}

/// Pick the time scale: minutes represented by one character
fn minutes_per_char(span_minutes: i64, chart_max: i64) -> i64 {
    const CANDIDATES: [i64; 16] = [
        1,      // 1min
        2,      // 2min
        5,      // 5min
        10,     // 10min
        30,     // 30min
        60,     // 1h
        120,    // 2h
        180,    // 3h
        360,    // 6h
        720,    // 12h
        1_440,  // 1d
        2_880,  // 2d
        4_320,  // 3d
        10_080, // 1w
        20_160, // 2w
        40_320, // 4w
    ];
    for candidate in CANDIDATES {
        if span_minutes <= candidate * chart_max {
            return candidate;
        }
    }
    // Very long span: scale in whole days per character
    let days = span_minutes.div_euclid(MINUTES_PER_DAY);
    let per_char_days = (days + chart_max - 1) / chart_max;
    per_char_days * MINUTES_PER_DAY
}

/// Pick the tick interval (in minutes) for the axis ruler
fn tick_step(mpc: i64) -> i64 {
    const CANDIDATES: [i64; 15] = [
        10, 15, 30, 60, 120, 180, 360, 720, 1_440,   // 1d
        2_880,   // 2d
        10_080,  // 1w
        20_160,  // 2w
        40_320,  // 4w
        120_960, // 12w
        524_160, // 52w
    ];
    for candidate in CANDIDATES {
        if candidate >= 7 * mpc {
            return candidate;
        }
    }
    // One tick roughly every 7 chars
    let days = (7 * mpc).div_euclid(MINUTES_PER_DAY).max(1);
    days * MINUTES_PER_DAY
}

/// Tick times across the chart, aligned to natural boundaries
fn tick_positions(origin: i64, span_minutes: i64, step: i64) -> Vec<i64> {
    let mut first = origin;
    if step >= 7 * MINUTES_PER_DAY {
        // Align weekly-or-coarser ticks to a Monday
        let mut day = origin.div_euclid(MINUTES_PER_DAY);
        while iso_weekday(day) != 1 {
            day += 1;
        }
        first = day * MINUTES_PER_DAY;
    }
    // Always mark the chart origin so the start date is visible
    let mut ticks = vec![origin];
    let mut t = first;
    while t < origin + span_minutes {
        if t > origin {
            ticks.push(t);
        }
        t += step;
    }
    ticks
}

/// Label for a tick: first tick carries the year, sub-day ticks show times
fn tick_label(tick: i64, step: i64, first: bool) -> String {
    let day = tick.div_euclid(MINUTES_PER_DAY);
    let rem = tick.rem_euclid(MINUTES_PER_DAY);
    if first {
        if rem == 0 {
            return format_iso(day);
        }
        return format!("{} {:02}:{:02}", format_iso(day), rem / 60, rem % 60);
    }
    if step < MINUTES_PER_DAY && rem != 0 {
        return format!("{:02}:{:02}", rem / 60, rem % 60);
    }
    format_month_day(day)
}

/// Legend line listing only the glyphs actually used
fn build_legend(db: &GanttDatabase, g: &Glyphs) -> String {
    let mut items: Vec<String> = Vec::new();
    let plain = |t: &Task| !t.tags.done && !t.tags.active && !t.tags.milestone && !t.tags.vert;
    if db.tasks.iter().any(plain) {
        items.push(format!("{} task", g.future));
    }
    if db.tasks.iter().any(|t| t.tags.active && !t.tags.milestone) {
        items.push(format!("{} active", g.active));
    }
    if db.tasks.iter().any(|t| t.tags.done && !t.tags.milestone) {
        items.push(format!("{} done", g.done));
    }
    if db.tasks.iter().any(|t| t.tags.milestone) {
        items.push(format!("{} milestone", g.milestone));
    }
    if db.tasks.iter().any(|t| t.tags.crit) {
        items.push(format!("{} crit", g.crit));
    }
    if db.tasks.iter().any(|t| t.tags.vert) {
        items.push(format!("{} marker", g.vert));
    }
    if !db.excludes.is_empty() {
        items.push(format!("{} excluded", g.shade));
    }
    items.join("  ")
}

/// Truncate a string to a display width, appending an ellipsis when cut
fn truncate_to_width(s: &str, max: usize, ellipsis: &str) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    let keep = max.saturating_sub(ellipsis.width());
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw > keep {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push_str(ellipsis);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::gantt::parser::GanttParser;

    fn render(input: &str) -> String {
        let db = GanttParser::new().parse(input).expect("should parse");
        GanttRenderer::new(RenderConfig::default()).render(&db)
    }

    fn render_ascii(input: &str) -> String {
        let db = GanttParser::new().parse(input).expect("should parse");
        let config = RenderConfig {
            style: CharacterSet::Ascii,
            ..Default::default()
        };
        GanttRenderer::new(config).render(&db)
    }

    #[test]
    fn renders_title_sections_and_bars() {
        let out = render(
            "gantt\n title My Plan\n dateFormat YYYY-MM-DD\n section Build\n a :done, 2014-01-01, 3d\n b :active, 3d\n c :3d\n",
        );
        assert!(out.contains("My Plan"));
        assert!(out.contains("Build"));
        assert!(out.contains('█'));
        assert!(out.contains('▓'));
        assert!(out.contains('░'));
        assert!(out.contains("2014-01-01"));
    }

    #[test]
    fn renders_milestone_and_crit() {
        let out = render(
            "gantt\n dateFormat YYYY-MM-DD\n a :crit, 2014-01-01, 3d\n m :milestone, 2014-01-03, 0d\n",
        );
        assert!(out.contains('◆'), "missing milestone:\n{out}");
        assert!(out.contains('!'), "missing crit marker:\n{out}");
    }

    #[test]
    fn ascii_mode_has_no_unicode() {
        let out = render_ascii(
            "gantt\n title T\n dateFormat YYYY-MM-DD\n excludes weekends\n section S\n a :done, 2014-01-01, 5d\n b :active, 3d\n m :milestone, crit, 2014-01-10, 0d\n",
        );
        assert!(out.is_ascii(), "ascii output contains unicode:\n{out}");
        assert!(out.contains('#'));
        assert!(out.contains('*'));
    }

    #[test]
    fn output_stays_within_max_width() {
        let out = render(
            "gantt\n dateFormat YYYY-MM-DD\n section A very long section name that keeps going on\n first :2014-01-01, 300d\n second task with an extremely long descriptive name :100d\n",
        );
        for line in out.lines() {
            assert!(
                line.width() <= MAX_WIDTH,
                "line too wide ({}): {line}",
                line.width()
            );
        }
    }

    #[test]
    fn hour_scale_for_short_spans() {
        let out = render("gantt\n dateFormat YYYY-MM-DD\n a :2014-01-01, 12h\n b :12h\n");
        // Sub-day ticks appear as times
        assert!(out.contains("12:00"), "expected hour ticks:\n{out}");
    }

    #[test]
    fn weekend_shading_appears() {
        let out = render(
            "gantt\n dateFormat YYYY-MM-DD\n excludes weekends\n a :2014-01-06, 4d\n b :4d\n",
        );
        assert!(out.contains('·'), "expected weekend shading:\n{out}");
    }

    #[test]
    fn vert_marker_spans_rows() {
        let out = render(
            "gantt\n dateFormat YYYY-MM-DD\n a :2014-01-01, 10d\n launch :vert, 2014-01-05, 0d\n b :2014-01-01, 10d\n",
        );
        let vert_lines = out.lines().filter(|l| l.contains('│')).count();
        assert!(vert_lines >= 3, "vert marker should span rows:\n{out}");
    }

    #[test]
    fn legend_lists_used_glyphs() {
        let out =
            render("gantt\n dateFormat YYYY-MM-DD\n a :done, 2014-01-01, 3d\n b :active, 3d\n");
        assert!(out.contains("█ done"));
        assert!(out.contains("▓ active"));
        assert!(!out.contains("◆ milestone"));
    }
}
