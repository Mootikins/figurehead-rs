//! Data model for user-journey diagrams
//!
//! Mirrors mermaid's `journeyDb.js`: a diagram title plus an ordered list of
//! sections, each holding an ordered list of tasks with a score and actors.

/// A single task inside a journey section
#[derive(Debug, Clone, PartialEq)]
pub struct JourneyTask {
    /// Task description text
    pub name: String,
    /// Score, canonically 1-5. `None` when the score piece was missing or
    /// unparsable (mermaid produces `NaN` there and falls back to the
    /// ambivalent face).
    pub score: Option<f64>,
    /// Actors participating in this task
    pub actors: Vec<String>,
}

impl JourneyTask {
    /// ASCII face for this task's score, following mermaid's `svgDraw.js`:
    /// score > 3 smiles, score < 3 frowns, anything else (including NaN /
    /// missing) is ambivalent.
    pub fn face(&self) -> &'static str {
        match self.score {
            Some(s) if s > 3.0 => ":-)",
            Some(s) if s < 3.0 => ":-(",
            _ => ":-|",
        }
    }

    /// Display text for the score, e.g. `5` or `2.5`; `?` when missing.
    pub fn score_text(&self) -> String {
        match self.score {
            Some(s) if s.fract() == 0.0 => format!("{}", s as i64),
            Some(s) => format!("{s}"),
            None => "?".to_string(),
        }
    }
}

/// A named group of tasks
#[derive(Debug, Clone, PartialEq)]
pub struct JourneySection {
    /// Section name; `None` for the implicit section that collects tasks
    /// appearing before any `section` statement.
    pub name: Option<String>,
    /// Tasks in declaration order
    pub tasks: Vec<JourneyTask>,
}

/// Parsed journey diagram
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JourneyDatabase {
    /// Diagram title from the `title` statement
    pub title: Option<String>,
    /// Sections in declaration order
    pub sections: Vec<JourneySection>,
}

impl JourneyDatabase {
    /// Create an empty database
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a new named section
    pub fn add_section(&mut self, name: impl Into<String>) {
        self.sections.push(JourneySection {
            name: Some(name.into()),
            tasks: Vec::new(),
        });
    }

    /// Add a task to the current section, creating an implicit unnamed
    /// section when no `section` statement has been seen yet (mermaid uses
    /// an empty-string section for the same case).
    pub fn add_task(&mut self, task: JourneyTask) {
        if self.sections.is_empty() {
            self.sections.push(JourneySection {
                name: None,
                tasks: Vec::new(),
            });
        }
        self.sections
            .last_mut()
            .expect("section exists after push")
            .tasks
            .push(task);
    }

    /// Total number of tasks across all sections
    pub fn task_count(&self) -> usize {
        self.sections.iter().map(|s| s.tasks.len()).sum()
    }

    /// Number of sections (including the implicit one, if present)
    pub fn section_count(&self) -> usize {
        self.sections.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(score: Option<f64>) -> JourneyTask {
        JourneyTask {
            name: "t".into(),
            score,
            actors: vec![],
        }
    }

    #[test]
    fn face_ranges_match_mermaid() {
        assert_eq!(task(Some(5.0)).face(), ":-)");
        assert_eq!(task(Some(4.0)).face(), ":-)");
        assert_eq!(task(Some(3.0)).face(), ":-|");
        assert_eq!(task(Some(2.0)).face(), ":-(");
        assert_eq!(task(Some(1.0)).face(), ":-(");
        assert_eq!(task(None).face(), ":-|");
    }

    #[test]
    fn score_text_formats() {
        assert_eq!(task(Some(5.0)).score_text(), "5");
        assert_eq!(task(Some(2.5)).score_text(), "2.5");
        assert_eq!(task(None).score_text(), "?");
    }

    #[test]
    fn implicit_section_is_created_for_early_tasks() {
        let mut db = JourneyDatabase::new();
        db.add_task(task(Some(3.0)));
        assert_eq!(db.section_count(), 1);
        assert_eq!(db.sections[0].name, None);
        assert_eq!(db.task_count(), 1);
    }

    #[test]
    fn tasks_go_to_latest_section() {
        let mut db = JourneyDatabase::new();
        db.add_section("A");
        db.add_task(task(Some(1.0)));
        db.add_section("B");
        db.add_task(task(Some(2.0)));
        db.add_task(task(Some(3.0)));
        assert_eq!(db.sections[0].tasks.len(), 1);
        assert_eq!(db.sections[1].tasks.len(), 2);
    }
}
