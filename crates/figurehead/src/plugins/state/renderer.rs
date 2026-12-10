//! State diagram renderer on the graph core (plan item B14): it draws
//! the states, the composite frames, the notes, the routes and the labels
//! of `layout::layout`.

use super::database::StateDatabase;
use super::layout::{layout, Line, Shape};
use crate::core::graph::{draw_routes, with_footnotes, EdgeGlyphs, Lines, Mark};
use crate::core::{
    pad_text, text_cells, AsciiCanvas, BoxChars, CharacterSet, Diagnostics, Rect, Renderer,
};
use anyhow::Result;
use tracing::{debug, span, Level};

/// State diagram renderer
pub struct StateRenderer {
    style: CharacterSet,
}

impl StateRenderer {
    pub fn new() -> Self {
        Self {
            style: CharacterSet::default(),
        }
    }

    pub fn with_style(style: CharacterSet) -> Self {
        Self { style }
    }

    fn is_unicode(&self) -> bool {
        !self.style.is_ascii()
    }

    /// The diamond of a choice state
    fn choice_glyph(&self) -> &'static str {
        if self.is_unicode() {
            "◇"
        } else {
            "<>"
        }
    }

    fn box_chars(&self) -> BoxChars {
        if self.is_unicode() {
            BoxChars::unicode()
        } else {
            BoxChars::ascii()
        }
    }

    /// Draw a node of the layout
    fn draw_shape(&self, canvas: &mut AsciiCanvas, r: Rect, shape: &Shape) {
        let mid = r.y + r.h / 2;
        match shape {
            Shape::State(label) => {
                canvas.draw_frame(r, &self.box_chars());
                canvas.draw_text_centered(r.cx(), mid, label);
            }
            Shape::Terminal { start } => {
                let text = match (self.is_unicode(), start) {
                    (true, true) => "(●)",
                    (true, false) => "(○)",
                    (false, true) => "(*)",
                    (false, false) => "(o)",
                };
                canvas.draw_text_centered(r.cx(), mid, text);
            }
            // The choice fills its node, or is a box with more lines on a
            // side than its glyph has cells (see the layout).
            Shape::Choice if r.h > 1 => {
                canvas.draw_frame(r, &self.box_chars());
                canvas.draw_text_centered(r.cx(), mid, self.choice_glyph());
            }
            Shape::Choice => canvas.draw_text(r.x, mid, self.choice_glyph()),
            Shape::Bar => {
                let bar = if self.is_unicode() { '═' } else { '=' };
                for x in r.x..r.right() {
                    canvas.set_char(x, mid, bar);
                }
            }
            Shape::Note(lines) => {
                let (horizontal, vertical) = if self.is_unicode() {
                    ('┄', '┆')
                } else {
                    ('.', ':')
                };
                let chars = BoxChars {
                    horizontal,
                    vertical,
                    ..self.box_chars()
                };
                canvas.draw_frame(r, &chars);
                for (i, line) in lines.iter().enumerate() {
                    canvas.draw_text(r.x + 2, r.y + 1 + i, line);
                }
            }
        }
    }

    /// Draw the floating notes from row `y` down
    fn draw_floating(&self, canvas: &mut AsciiCanvas, notes: &[Vec<String>], mut y: usize) {
        for lines in notes {
            y += 1;
            let width = lines.iter().map(|l| text_cells(l)).max().unwrap_or(0) + 4;
            let r = Rect::new(0, y, width, lines.len() + 2);
            self.draw_shape(canvas, r, &Shape::Note(lines.clone()));
            y = r.bottom();
        }
    }

    /// The glyphs of a line
    fn glyphs(&self, line: Line) -> EdgeGlyphs {
        match line {
            Line::Transition => EdgeGlyphs {
                lines: Lines::solid(self.style),
                start: None,
                end: Some(Mark::arrow(self.style)),
            },
            Line::Note => EdgeGlyphs {
                lines: Lines::dotted(self.style),
                start: None,
                end: None,
            },
        }
    }

    /// Render the database to ASCII
    pub fn render(&self, database: &StateDatabase) -> Result<String> {
        self.render_with(database, &mut Diagnostics::default())
    }

    /// Render the database, and record each layout failure in
    /// `diagnostics`
    pub fn render_with(
        &self,
        database: &StateDatabase,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let placed = layout(database, text_cells(self.choice_glyph()));
        self.render_placed(placed, database, diagnostics)
    }

    /// Render a precomputed state layout, recording layout failures in
    /// `diagnostics`.
    pub(crate) fn render_placed(
        &self,
        placed: super::layout::StateLayout,
        database: &StateDatabase,
        diagnostics: &mut Diagnostics,
    ) -> Result<String> {
        let _span = span!(
            Level::INFO,
            "render_state_diagram",
            state_count = database.state_count()
        )
        .entered();
        diagnostics.layout(placed.problems.iter().cloned());
        // The floating notes stand below the diagram, one below the other,
        // with an empty row before each.
        let notes_height: usize = placed.floating.iter().map(|n| n.len() + 3).sum();
        let body = match &placed.layout {
            None if placed.floating.is_empty() => String::new(),
            None => {
                let mut canvas = AsciiCanvas::new(1, notes_height);
                self.draw_floating(&mut canvas, &placed.floating, 0);
                canvas.to_string()
            }
            Some(out) => {
                let mut canvas =
                    AsciiCanvas::new(out.size.w.max(1), out.size.h.max(1) + notes_height);
                self.draw_floating(&mut canvas, &placed.floating, out.size.h);
                let chars = self.box_chars();
                // Outer frames first, so that nested frames draw on top
                let mut order: Vec<usize> = (0..out.groups.len()).collect();
                order.sort_by_key(|&g| placed.groups[g].1);
                for g in order {
                    let (title, _) = &placed.groups[g];
                    let b = &out.groups[g];
                    if title.is_empty() {
                        continue;
                    }
                    canvas.draw_frame(b.rect, &chars);
                    canvas.draw_text(b.title.x + 1, b.rect.y + 1, title);
                    canvas.draw_divider(b.rect, b.rect.y + 2, &chars);
                    // The dashed dividers between concurrent regions
                    let dash = if self.is_unicode() { '┆' } else { ':' };
                    for &x in &b.dividers {
                        for y in b.rect.y + 3..b.rect.bottom() - 1 {
                            canvas.set_char(x, y, dash);
                        }
                    }
                }
                for (r, shape) in out.nodes.iter().zip(&placed.shapes) {
                    self.draw_shape(&mut canvas, *r, shape);
                }
                draw_routes(&mut canvas, &out.edges, |e| self.glyphs(placed.lines[e]));
                // A note frame again: its connector touches the dotted
                // border and does not change it.
                for (r, shape) in out.nodes.iter().zip(&placed.shapes) {
                    if let Shape::Note(_) = shape {
                        self.draw_shape(&mut canvas, *r, shape);
                    }
                }
                for (text, x, y) in &placed.texts {
                    canvas.draw_text(*x, *y, text);
                }
                with_footnotes(canvas.to_string(), &placed.footnotes)
            }
        };
        debug!(output_len = body.len(), "State diagram rendered");

        // Render frontmatter title (if any) as a centered heading
        match database.title() {
            Some(title) if !body.is_empty() => {
                let body_width = body.lines().map(text_cells).max().unwrap_or(0);
                let pad = body_width.saturating_sub(text_cells(title)) / 2;
                Ok(format!(
                    "{}{}\n\n{}",
                    " ".repeat(pad),
                    pad_text(title, 0),
                    body
                ))
            }
            Some(title) => Ok(pad_text(title, 0)),
            None => Ok(body),
        }
    }
}

impl Default for StateRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer<StateDatabase> for StateRenderer {
    type Output = String;

    fn render(&self, database: &StateDatabase) -> Result<Self::Output> {
        StateRenderer::render(self, database)
    }

    fn name(&self) -> &'static str {
        "ascii"
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::StateKind;
    use super::*;
    use crate::core::{EdgeData, EdgeType, NodeData};

    #[test]
    fn test_render_empty() {
        let db = StateDatabase::new();
        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.is_empty());
    }

    #[test]
    fn test_render_single_state() {
        let mut db = StateDatabase::new();
        db.add_state(NodeData::new("Idle", "Idle")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.contains("Idle"));
        assert!(output.contains('┌') || output.contains('+'));
    }

    #[test]
    fn test_render_with_terminal() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Idle")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Should have terminal marker and state
        assert!(output.contains("●") || output.contains("*"));
        assert!(output.contains("Idle"));
    }

    #[test]
    fn test_render_ascii_mode() {
        let mut db = StateDatabase::new();
        db.add_state(NodeData::new("Test", "Test")).unwrap();

        let renderer = StateRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();

        // Should use ASCII characters
        assert!(output.contains('+'));
        assert!(output.contains('-'));
    }

    #[test]
    fn test_render_branching() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Idle")).unwrap();
        db.add_transition(EdgeData::new("Idle", "Processing"))
            .unwrap();
        db.add_transition(EdgeData::new("Processing", "Success"))
            .unwrap();
        db.add_transition(EdgeData::new("Processing", "Failed"))
            .unwrap();
        db.add_transition(EdgeData::new("Success", "[*]")).unwrap();
        db.add_transition(EdgeData::new("Failed", "[*]")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Check that the start terminal has leading spaces (is centered)
        let first_line = output.lines().next().unwrap();
        assert!(
            first_line.starts_with("  ") || first_line.trim().is_empty(),
            "First line should have leading spaces or be empty, got: '{}'",
            first_line
        );
    }

    #[test]
    fn test_render_back_edge_drawn() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("Still", "Moving")).unwrap();
        db.add_transition(EdgeData::new("Moving", "Still")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        // The upward Moving --> Still edge must be visible: an arrow
        // pointing up into Still
        assert!(
            output.contains('▲'),
            "Back edge arrow missing from output:\n{}",
            output
        );
    }

    #[test]
    fn test_render_self_loop_drawn() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::with_label("A", "A", EdgeType::Arrow, "retry"))
            .unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(
            output.contains(['▶', '◀']),
            "Self loop missing:\n{}",
            output
        );
        assert!(output.contains("retry"), "Self loop label missing");
    }

    #[test]
    fn test_render_choice_as_diamond_glyph() {
        let mut db = StateDatabase::new();
        db.set_kind("if_state", StateKind::Choice).unwrap();
        db.add_transition(EdgeData::new("IsPositive", "if_state"))
            .unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains('◇'), "Choice diamond missing:\n{}", output);
        // The pseudo-state must not render its id as a label
        assert!(!output.contains("if_state"));
    }

    #[test]
    fn test_render_fork_as_bar() {
        let mut db = StateDatabase::new();
        db.set_kind("fork_state", StateKind::Fork).unwrap();
        db.add_transition(EdgeData::new("[*]", "fork_state"))
            .unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains("═══"), "Fork bar missing:\n{}", output);
        assert!(!output.contains("fork_state"));
    }

    #[test]
    fn test_render_composite_contains_children() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "First")).unwrap();
        {
            let mut child = db.composite_mut("First").unwrap();
            child
                .add_transition(EdgeData::new("[*]", "second"))
                .unwrap();
            child
                .add_transition(EdgeData::new("second", "[*]"))
                .unwrap();
        }

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.contains("First"), "Composite title missing");
        assert!(output.contains("second"), "Nested state missing");
        // Composite must contain a nested start terminal AND the parent one
        assert!(
            output.matches('●').count() >= 2,
            "Scoped terminals:\n{}",
            output
        );
    }

    #[test]
    fn test_render_lr_direction_side_by_side() {
        let mut db = StateDatabase::new();
        db.set_direction("LR");
        db.add_transition(EdgeData::new("[*]", "Still")).unwrap();
        db.add_transition(EdgeData::with_label(
            "Still",
            "Moving",
            EdgeType::Arrow,
            "go",
        ))
        .unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Both states share a row and a right-pointing arrow connects them
        let row = output
            .lines()
            .find(|l| l.contains("Still") && l.contains("Moving"))
            .unwrap_or_else(|| panic!("states not side by side:\n{output}"));
        assert!(row.contains('▶'), "row: {row}");
        assert!(output.contains("go"));
    }

    #[test]
    fn test_render_rl_direction_reversed() {
        let mut db = StateDatabase::new();
        db.set_direction("RL");
        db.add_transition(EdgeData::new("[*]", "A")).unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        let row = output
            .lines()
            .find(|l| l.contains('A') && l.contains('B'))
            .unwrap();
        // Flow right-to-left: B appears left of A, arrows point left
        assert!(row.find('B').unwrap() < row.find('A').unwrap());
        assert!(output.contains('◀'), "output:\n{output}");
    }

    #[test]
    fn test_render_bt_direction_upward_arrows() {
        let mut db = StateDatabase::new();
        db.set_direction("BT");
        db.add_transition(EdgeData::new("[*]", "A")).unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains('▲'), "output:\n{output}");
        // Start terminal is below A, A below B
        let lines: Vec<&str> = output.lines().collect();
        let row_of = |needle: &str| lines.iter().position(|l| l.contains(needle)).unwrap();
        assert!(row_of("●") > row_of("A"));
        assert!(row_of("A") > row_of("B"));
    }

    #[test]
    fn test_render_lr_ascii_mode() {
        let mut db = StateDatabase::new();
        db.set_direction("LR");
        db.add_transition(EdgeData::new("A", "B")).unwrap();
        db.add_transition(EdgeData::new("B", "A")).unwrap();
        db.add_transition(EdgeData::new("A", "A")).unwrap();

        let renderer = StateRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();
        assert!(output.contains('>'), "output:\n{output}");
        assert!(
            output.chars().all(|c| c.is_ascii() || c == '\n'),
            "non-ascii char in:\n{output}"
        );
    }

    #[test]
    fn test_render_lr_self_loop() {
        let mut db = StateDatabase::new();
        db.set_direction("LR");
        db.add_transition(EdgeData::with_label("A", "A", EdgeType::Arrow, "retry"))
            .unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains("retry"), "output:\n{output}");
        // The arrow to B, and the arrow of the loop back into A
        assert_eq!(
            output.matches(['▶', '◀', '▲', '▼']).count(),
            2,
            "output:\n{output}"
        );
    }

    #[test]
    fn test_render_concurrent_regions_side_by_side() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Active")).unwrap();
        {
            let mut child = db.composite_mut("Active").unwrap();
            {
                let mut r1 = child.add_region();
                r1.add_transition(EdgeData::new("[*]", "NumLockOff"))
                    .unwrap();
            }
            let mut r2 = child.add_region();
            r2.add_transition(EdgeData::new("[*]", "CapsLockOff"))
                .unwrap();
        }

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains("NumLockOff"));
        assert!(output.contains("CapsLockOff"));
        // Dashed divider between regions
        assert!(output.contains('┆'), "divider missing:\n{output}");
        // Regions are side by side: both states share a row
        assert!(
            output
                .lines()
                .any(|l| l.contains("NumLockOff") && l.contains("CapsLockOff")),
            "regions not side by side:\n{output}"
        );
    }

    #[test]
    fn test_render_concurrent_regions_ascii() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Active")).unwrap();
        {
            let mut child = db.composite_mut("Active").unwrap();
            child
                .add_region()
                .add_transition(EdgeData::new("[*]", "A1"))
                .unwrap();
            child
                .add_region()
                .add_transition(EdgeData::new("[*]", "B1"))
                .unwrap();
        }

        let renderer = StateRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();
        assert!(output.contains(':'), "ascii divider missing:\n{output}");
        assert!(
            output.chars().all(|c| c.is_ascii() || c == '\n'),
            "non-ascii char in:\n{output}"
        );
    }

    #[test]
    fn test_render_note_right_of_state() {
        use crate::plugins::state::{NotePosition, StateNote};
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "State1")).unwrap();
        db.add_note(StateNote {
            target: Some("State1".to_string()),
            position: NotePosition::RightOf,
            text: "Important information".to_string(),
        });

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(
            output.contains("Important information"),
            "output:\n{output}"
        );
        // Dashed connector and dashed note border present
        assert!(output.contains('┄'), "output:\n{output}");
        // Note is to the right of the state box
        let note_line = output
            .lines()
            .find(|l| l.contains("Important information"))
            .unwrap();
        let state_line = output.lines().find(|l| l.contains("State1")).unwrap();
        assert!(
            note_line.find("Important").unwrap() > state_line.find("State1").unwrap(),
            "output:\n{output}"
        );
    }

    #[test]
    fn test_render_note_left_of_state() {
        use crate::plugins::state::{NotePosition, StateNote};
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("A", "B")).unwrap();
        db.add_note(StateNote {
            target: Some("B".to_string()),
            position: NotePosition::LeftOf,
            text: "to the left".to_string(),
        });

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains("to the left"), "output:\n{output}");
        // The note text starts left of the target box
        let note_line = output.lines().find(|l| l.contains("to the left")).unwrap();
        let target_col = output
            .lines()
            .find(|l| l.contains('B'))
            .and_then(|l| l.find('B'))
            .unwrap();
        assert!(note_line.find("to the left").unwrap() < target_col);
    }

    #[test]
    fn test_render_floating_note_at_bottom() {
        use crate::plugins::state::{NotePosition, StateNote};
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("A", "B")).unwrap();
        db.add_note(StateNote {
            target: None,
            position: NotePosition::Floating,
            text: "floating note".to_string(),
        });

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        let note_row = lines
            .iter()
            .position(|l| l.contains("floating note"))
            .unwrap();
        let b_row = lines.iter().position(|l| l.contains('B')).unwrap();
        assert!(note_row > b_row, "floating note not at bottom:\n{output}");
    }

    #[test]
    fn test_render_note_ascii_mode() {
        use crate::plugins::state::{NotePosition, StateNote};
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("A", "B")).unwrap();
        db.add_note(StateNote {
            target: Some("A".to_string()),
            position: NotePosition::RightOf,
            text: "ascii note".to_string(),
        });

        let renderer = StateRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();
        assert!(output.contains("ascii note"));
        assert!(
            output.chars().all(|c| c.is_ascii() || c == '\n'),
            "non-ascii char in:\n{output}"
        );
    }

    #[test]
    fn test_render_title_heading() {
        let mut db = StateDatabase::new();
        db.set_title("Simple sample");
        db.add_transition(EdgeData::new("[*]", "Still")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.lines().next().unwrap().contains("Simple sample"));
    }

    /// Review b4 of B14, item I2 (b14-choice.mmd): the lines of a choice
    /// meet a cell of its node, so the glyph row fills the node.
    #[test]
    fn the_choice_row_fills_its_node() {
        let mut db = StateDatabase::new();
        crate::core::Parser::parse(
            &crate::plugins::state::StateParser::new(),
            "stateDiagram-v2\n  state c <<choice>>\n  A --> c\n  c --> B\n  c --> C\n  B --> c\n",
            &mut db,
        )
        .unwrap();
        for style in [CharacterSet::Unicode, CharacterSet::Ascii] {
            let renderer = StateRenderer::with_style(style);
            let placed = layout(&db, text_cells(renderer.choice_glyph()));
            let v = placed
                .shapes
                .iter()
                .position(|s| *s == Shape::Choice)
                .unwrap();
            let r = placed.layout.as_ref().unwrap().nodes[v];
            let output = renderer.render(&db).unwrap();
            let row = output.lines().nth(r.y).unwrap().chars();
            let cells: String = row
                .chain(std::iter::repeat(' '))
                .skip(r.x)
                .take(r.w)
                .collect();
            assert!(!cells.contains(' '), "{style:?} {r:?} {cells:?}\n{output}");
        }
    }
}
