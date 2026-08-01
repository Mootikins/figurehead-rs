//! Data model for gantt diagrams
//!
//! Stores fully resolved tasks: after parsing, every task has concrete
//! start/end times in minutes since the Unix epoch (see [`super::date`]).

use super::date::{iso_weekday, MINUTES_PER_DAY};
use std::collections::BTreeSet;

/// Style/behavior tags on a task (`crit`, `active`, `done`, `milestone`, `vert`)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskTags {
    pub active: bool,
    pub done: bool,
    pub crit: bool,
    pub milestone: bool,
    pub vert: bool,
}

/// A fully resolved gantt task
#[derive(Debug, Clone)]
pub struct Task {
    /// Display name (text before the `:`)
    pub name: String,
    /// Explicit or auto-generated id (`task1`, `task2`, ...)
    pub id: String,
    /// Section this task belongs to, if any
    pub section: Option<String>,
    /// Style tags
    pub tags: TaskTags,
    /// Start time in minutes since epoch
    pub start_minutes: i64,
    /// End time in minutes since epoch (>= start)
    pub end_minutes: i64,
}

/// Which two days count as the weekend for `excludes weekends`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WeekendStart {
    Friday,
    #[default]
    Saturday,
}

/// Days excluded from task durations
#[derive(Debug, Clone, Default)]
pub struct Excludes {
    /// `excludes weekends`
    pub weekends: bool,
    /// Excluded ISO weekdays (Monday = 1 ... Sunday = 7)
    pub weekdays: BTreeSet<u32>,
    /// Excluded specific days (days since epoch)
    pub dates: BTreeSet<i64>,
    /// Included specific days that override exclusion (days since epoch)
    pub includes: BTreeSet<i64>,
    /// Weekend start day (default Saturday)
    pub weekend_start: WeekendStart,
}

impl Excludes {
    /// Whether any exclusion rule is configured
    pub fn is_empty(&self) -> bool {
        !self.weekends && self.weekdays.is_empty() && self.dates.is_empty()
    }

    /// Whether the given day (days since epoch) is excluded
    pub fn is_excluded(&self, day: i64) -> bool {
        if self.includes.contains(&day) {
            return false;
        }
        let weekday = iso_weekday(day);
        if self.weekends {
            let start = match self.weekend_start {
                WeekendStart::Friday => 5,
                WeekendStart::Saturday => 6,
            };
            if weekday == start || weekday == start + 1 {
                return true;
            }
        }
        if self.weekdays.contains(&weekday) {
            return true;
        }
        self.dates.contains(&day)
    }

    /// Whether the day containing the given minute is excluded
    pub fn is_minute_excluded(&self, minutes: i64) -> bool {
        self.is_excluded(minutes.div_euclid(MINUTES_PER_DAY))
    }
}

/// Parsed and resolved gantt diagram
#[derive(Debug, Clone, Default)]
pub struct GanttDatabase {
    /// Optional chart title
    pub title: Option<String>,
    /// Resolved tasks in document order
    pub tasks: Vec<Task>,
    /// Exclusion rules (used by the renderer for shading)
    pub excludes: Excludes,
}

impl GanttDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Earliest task start in minutes, if any tasks exist
    pub fn min_start(&self) -> Option<i64> {
        self.tasks.iter().map(|t| t.start_minutes).min()
    }

    /// Latest task end in minutes, if any tasks exist
    pub fn max_end(&self) -> Option<i64> {
        self.tasks.iter().map(|t| t.end_minutes).max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::gantt::date::days_from_civil;

    #[test]
    fn weekend_exclusion_default_saturday() {
        let ex = Excludes {
            weekends: true,
            ..Default::default()
        };
        // 2014-01-11 is a Saturday, 2014-01-12 a Sunday, 2014-01-10 a Friday
        assert!(ex.is_excluded(days_from_civil(2014, 1, 11)));
        assert!(ex.is_excluded(days_from_civil(2014, 1, 12)));
        assert!(!ex.is_excluded(days_from_civil(2014, 1, 10)));
    }

    #[test]
    fn weekend_exclusion_friday_start() {
        let ex = Excludes {
            weekends: true,
            weekend_start: WeekendStart::Friday,
            ..Default::default()
        };
        assert!(ex.is_excluded(days_from_civil(2014, 1, 10))); // Friday
        assert!(ex.is_excluded(days_from_civil(2014, 1, 11))); // Saturday
        assert!(!ex.is_excluded(days_from_civil(2014, 1, 12))); // Sunday
    }

    #[test]
    fn includes_override_excludes() {
        let saturday = days_from_civil(2014, 1, 11);
        let mut ex = Excludes {
            weekends: true,
            ..Default::default()
        };
        ex.includes.insert(saturday);
        assert!(!ex.is_excluded(saturday));
    }

    #[test]
    fn specific_date_and_weekday_exclusion() {
        let mut ex = Excludes::default();
        ex.dates.insert(days_from_civil(2014, 1, 6));
        ex.weekdays.insert(5); // Friday
        assert!(ex.is_excluded(days_from_civil(2014, 1, 6)));
        assert!(ex.is_excluded(days_from_civil(2014, 1, 10)));
        assert!(!ex.is_excluded(days_from_civil(2014, 1, 7)));
        assert!(!ex.is_empty());
    }
}
