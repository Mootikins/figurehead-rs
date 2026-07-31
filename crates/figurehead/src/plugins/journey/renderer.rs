//! ASCII/Unicode renderer for user-journey diagrams
//!
//! Layout: sections become labeled horizontal lanes placed side by side;
//! each lane holds its tasks as a horizontal sequence of boxes. A task box
//! shows the (wrapped) task name, a `score/5` indicator with an ASCII face
//! (`:-)` / `:-|` / `:-(` following mermaid's score coloring ranges), and
//! the actor names beneath.
//!
//! ```text
//!                       My working day
//!
//! +- Go to work ----------------------------+ +- Go home -------+
//! | +----------+ +-------------+ +--------+ | | +----------+ .. |
//! | | Make tea | | Go upstairs | | Do work| | | | Sit down |    |
//! | | 5/5 :-)  | | 3/5 :-|     | | 1/5 :-(| | | | 5/5 :-)  |    |
//! | | Me       | | Me          | | Me, Cat| | | | Me       |    |
//! | +----------+ +-------------+ +--------+ | | +----------+ .. |
//! +-----------------------------------------+ +-----------------+
//! ```

use super::database::{JourneyDatabase, JourneySection, JourneyTask};
use crate::core::{wrap_label, AsciiCanvas, BoxChars, CharacterSet};
use anyhow::Result;
use tracing::{info, span, trace, Level};
use unicode_width::UnicodeWidthStr;

/// Maximum text width inside a task box before wrapping
const MAX_TEXT_WIDTH: usize = 18;
/// Horizontal gap between task boxes inside a lane
const TASK_GAP: usize = 1;
/// Horizontal gap between section lanes
const LANE_GAP: usize = 1;

/// Renderer for journey diagrams
pub struct JourneyRenderer {
    style: CharacterSet,
}

/// Pre-measured content of one task box
struct TaskContent {
    /// Wrapped task name lines
    name_lines: Vec<String>,
    /// `score/5 face` indicator
    score_line: String,
    /// Wrapped actor list lines (empty when the task has no actors)
    actor_lines: Vec<String>,
    /// Total box width including borders and padding
    box_width: usize,
}

/// Pre-measured section lane
struct LaneLayout {
    label: Option<String>,
    tasks: Vec<TaskContent>,
    /// Total lane width including borders
    width: usize,
}

fn measure_task(task: &JourneyTask) -> TaskContent {
    let name_lines = wrap_label(&task.name, MAX_TEXT_WIDTH);
    let score_line = format!("{}/5 {}", task.score_text(), task.face());
    let actor_lines = if task.actors.is_empty() {
        Vec::new()
    } else {
        wrap_label(&task.actors.join(", "), MAX_TEXT_WIDTH)
    };

    let content_width = name_lines
        .iter()
        .chain(std::iter::once(&score_line))
        .chain(actor_lines.iter())
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(1);

    TaskContent {
        name_lines,
        score_line,
        actor_lines,
        // border + pad + content + pad + border
        box_width: content_width + 4,
    }
}

fn measure_lane(section: &JourneySection) -> LaneLayout {
    let tasks: Vec<TaskContent> = section.tasks.iter().map(measure_task).collect();

    let tasks_width: usize =
        tasks.iter().map(|t| t.box_width).sum::<usize>() + tasks.len().saturating_sub(1) * TASK_GAP;
    // border + pad + tasks + pad + border
    let mut width = tasks_width + 4;

    if let Some(label) = &section.name {
        // top border needs room for `┌─ label ` plus at least one filler char
        let label_min = UnicodeWidthStr::width(label.as_str()) + 6;
        width = width.max(label_min);
    }
    width = width.max(4);

    LaneLayout {
        label: section.name.clone(),
        tasks,
        width,
    }
}

impl JourneyRenderer {
    /// Create a renderer for the given character set
    pub fn new(style: CharacterSet) -> Self {
        Self { style }
    }

    /// Render a parsed journey database to text
    pub fn render(&self, db: &JourneyDatabase) -> Result<String> {
        let render_span = span!(
            Level::INFO,
            "render_journey",
            sections = db.section_count(),
            tasks = db.task_count()
        );
        let _enter = render_span.enter();

        if db.sections.is_empty() {
            // Nothing to draw; show the title if there is one
            return Ok(db.title.clone().unwrap_or_default());
        }

        let lanes: Vec<LaneLayout> = db.sections.iter().map(measure_lane).collect();

        // Uniform row heights across the whole diagram so lanes align
        let name_h = lanes
            .iter()
            .flat_map(|l| l.tasks.iter())
            .map(|t| t.name_lines.len())
            .max()
            .unwrap_or(1);
        let actor_h = lanes
            .iter()
            .flat_map(|l| l.tasks.iter())
            .map(|t| t.actor_lines.len())
            .max()
            .unwrap_or(0);
        let has_tasks = db.task_count() > 0;
        // name rows + score row + actor rows, plus box borders
        let interior_h = if has_tasks {
            name_h + 1 + actor_h + 2
        } else {
            1
        };
        let lane_h = interior_h + 2;

        let total_width: usize =
            lanes.iter().map(|l| l.width).sum::<usize>() + lanes.len().saturating_sub(1) * LANE_GAP;

        let mut canvas = AsciiCanvas::new(total_width, 1);
        let mut y0 = 0;
        if let Some(title) = &db.title {
            canvas.draw_text_centered(total_width / 2, 0, title);
            y0 = 2;
        }

        let mut x = 0;
        for lane in &lanes {
            self.draw_lane(&mut canvas, lane, x, y0, lane_h, name_h);
            x += lane.width + LANE_GAP;
        }

        info!(width = total_width, height = lane_h, "journey rendered");
        Ok(canvas.to_string())
    }

    /// Draw a section lane (border + label + task boxes) at (x, y)
    fn draw_lane(
        &self,
        canvas: &mut AsciiCanvas,
        lane: &LaneLayout,
        x: usize,
        y: usize,
        lane_h: usize,
        name_h: usize,
    ) {
        let chars = BoxChars::rectangle(self.style);
        trace!(label = ?lane.label, x, y, "drawing lane");

        // Borders
        canvas.draw_horizontal_line(x + 1, y, lane.width - 2, chars.horizontal);
        canvas.draw_horizontal_line(x + 1, y + lane_h - 1, lane.width - 2, chars.horizontal);
        canvas.draw_vertical_line(x, y + 1, lane_h - 2, chars.vertical);
        canvas.draw_vertical_line(x + lane.width - 1, y + 1, lane_h - 2, chars.vertical);
        canvas.set_char(x, y, chars.top_left);
        canvas.set_char(x + lane.width - 1, y, chars.top_right);
        canvas.set_char(x, y + lane_h - 1, chars.bottom_left);
        canvas.set_char(x + lane.width - 1, y + lane_h - 1, chars.bottom_right);

        // Label embedded in the top border: `┌─ Label ─────┐`
        if let Some(label) = &lane.label {
            if !label.is_empty() {
                canvas.draw_text(x + 2, y, &format!(" {label} "));
            }
        }

        // Task boxes
        let mut bx = x + 2;
        for task in &lane.tasks {
            self.draw_task(canvas, task, bx, y + 1, name_h);
            bx += task.box_width + TASK_GAP;
        }
    }

    /// Draw one task box at (x, y)
    fn draw_task(
        &self,
        canvas: &mut AsciiCanvas,
        task: &TaskContent,
        x: usize,
        y: usize,
        name_h: usize,
    ) {
        let chars = BoxChars::rectangle(self.style);
        let w = task.box_width;
        // name rows (padded to the diagram-wide max) + score + actors
        let content_h = name_h + 1 + task.actor_lines.len();
        let h = content_h + 2;

        canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
        canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
        canvas.draw_vertical_line(x, y + 1, h - 2, chars.vertical);
        canvas.draw_vertical_line(x + w - 1, y + 1, h - 2, chars.vertical);
        canvas.set_char(x, y, chars.top_left);
        canvas.set_char(x + w - 1, y, chars.top_right);
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);

        let mut row = y + 1;
        for line in task
            .name_lines
            .iter()
            .map(String::as_str)
            .chain(std::iter::repeat(""))
            .take(name_h)
        {
            canvas.draw_text(x + 2, row, line);
            row += 1;
        }
        canvas.draw_text(x + 2, row, &task.score_line);
        row += 1;
        for line in &task.actor_lines {
            canvas.draw_text(x + 2, row, line);
            row += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::journey::parser::parse_journey;

    fn render(input: &str, style: CharacterSet) -> String {
        let db = parse_journey(input).unwrap();
        JourneyRenderer::new(style).render(&db).unwrap()
    }

    #[test]
    fn renders_task_box_with_score_and_actors() {
        let out = render("journey\nsection S\nMake tea: 5: Me\n", CharacterSet::Ascii);
        assert!(out.contains("Make tea"), "{out}");
        assert!(out.contains("5/5 :-)"), "{out}");
        assert!(out.contains("Me"), "{out}");
        assert!(out.contains('+'), "{out}");
    }

    #[test]
    fn empty_database_renders_title_only() {
        let out = render("journey\ntitle Only title\n", CharacterSet::Unicode);
        assert_eq!(out, "Only title");
    }

    #[test]
    fn empty_database_without_title_renders_empty() {
        let out = render("journey\n", CharacterSet::Unicode);
        assert!(out.is_empty());
    }

    #[test]
    fn lanes_have_uniform_height() {
        let out = render(
            "journey\nsection A\nShort: 3: Me\nsection B\nA much longer task name that wraps around: 4: Someone Else, Another Person\n",
            CharacterSet::Ascii,
        );
        let lines: Vec<&str> = out.lines().collect();
        // First and last lines both contain the lane borders of both lanes
        let corner_count = |s: &str| s.matches('+').count();
        assert_eq!(corner_count(lines[0]), 4, "{out}");
        assert_eq!(corner_count(lines[lines.len() - 1]), 4, "{out}");
    }

    #[test]
    fn long_names_wrap() {
        let out = render(
            "journey\nsection S\nThis is a very long task name indeed: 3: Me\n",
            CharacterSet::Ascii,
        );
        assert!(out.lines().count() > 5, "{out}");
    }
}
