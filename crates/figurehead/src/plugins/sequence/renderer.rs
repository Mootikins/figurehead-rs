//! Sequence diagram ASCII renderer
//!
//! Renders sequence diagrams as ASCII art: participant headers, lifelines,
//! messages (including self-messages and activation bars), notes, labeled
//! block frames (loop/alt/opt/par/critical/break/rect) and grouping boxes.

use anyhow::Result;
use tracing::{debug, span, Level};

use super::database::{ArrowHead, ArrowType, LineStyle, ParticipantKind, SequenceDatabase};
use super::layout::{
    PositionedFrame, PositionedGroupBox, PositionedNote, PositionedParticipant,
    SequenceLayoutAlgorithm,
};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet, Rect, RenderConfig};

/// Sequence diagram renderer
pub struct SequenceRenderer {
    style: CharacterSet,
    max_width: Option<usize>,
}

impl SequenceRenderer {
    pub fn new() -> Self {
        Self {
            style: CharacterSet::default(),
            max_width: None,
        }
    }

    pub fn with_style(style: CharacterSet) -> Self {
        Self {
            style,
            max_width: None,
        }
    }

    pub fn with_config(config: RenderConfig) -> Self {
        Self {
            style: config.style,
            max_width: config.max_width,
        }
    }

    fn is_unicode(&self) -> bool {
        !self.style.is_ascii()
    }

    fn box_chars(&self) -> BoxChars {
        if self.is_unicode() {
            BoxChars::unicode()
        } else {
            BoxChars::ascii()
        }
    }

    /// Draw a horizontal line with style options
    fn draw_styled_horizontal(
        &self,
        canvas: &mut AsciiCanvas,
        x1: usize,
        x2: usize,
        y: usize,
        solid: bool,
    ) {
        let (start, end) = if x1 < x2 { (x1, x2) } else { (x2, x1) };
        let line_char = if solid {
            if self.is_unicode() {
                '─'
            } else {
                '-'
            }
        } else if self.is_unicode() {
            '╌'
        } else {
            '-'
        };
        for x in start..=end {
            canvas.set_char(x, y, line_char);
        }
    }

    /// Draw a vertical lifeline
    fn draw_lifeline(&self, canvas: &mut AsciiCanvas, x: usize, y1: usize, y2: usize) {
        let (start, end) = if y1 < y2 { (y1, y2) } else { (y2, y1) };
        let line_char = if self.is_unicode() { '│' } else { '|' };
        for y in start..=end {
            // Don't overwrite existing non-space characters (like arrows)
            if canvas.get_char(x, y) == ' ' {
                canvas.set_char(x, y, line_char);
            }
        }
    }

    /// Draw a participant header box (actors get rounded corners and a
    /// "☺" glyph in unicode). `clear` blanks the interior first, for boxes
    /// drawn mid-diagram over existing content.
    fn draw_participant(
        &self,
        canvas: &mut AsciiCanvas,
        participant: &PositionedParticipant,
        y: usize,
        clear: bool,
    ) {
        let unicode = self.is_unicode();
        let (x, width, kind) = (participant.x, participant.width, participant.kind);
        let label = participant.label.as_str();

        // Draw box around label
        let left = x.saturating_sub(width / 2);
        let frame = Rect::new(left, y, width, 3);
        if clear {
            canvas.clear_inside(frame);
        }
        let chars = if unicode && kind == ParticipantKind::Actor {
            BoxChars::rounded(CharacterSet::Unicode)
        } else {
            self.box_chars()
        };
        canvas.draw_frame(frame, &chars);

        // Center the label (actors get a stick-figure glyph in unicode)
        if unicode && kind == ParticipantKind::Actor {
            canvas.draw_text_centered(x, y + 1, &format!("☺ {}", label));
        } else {
            canvas.draw_text_centered(x, y + 1, label);
        }
    }

    /// Draw a message arrow with label(s)
    fn draw_message(
        &self,
        canvas: &mut AsciiCanvas,
        from_x: usize,
        to_x: usize,
        y: usize,
        label_lines: &[String],
        arrow: &ArrowType,
    ) {
        let unicode = self.is_unicode();
        let going_right = to_x > from_x;
        let solid = arrow.line == LineStyle::Solid;

        // Determine arrow head characters
        let (arrow_char, arrow_offset) = match arrow.head {
            ArrowHead::Arrow | ArrowHead::Bidirectional => {
                if unicode {
                    if going_right {
                        ('▶', 0)
                    } else {
                        ('◀', 0)
                    }
                } else if going_right {
                    ('>', 0)
                } else {
                    ('<', 0)
                }
            }
            ArrowHead::Open => {
                if going_right {
                    (')', 0)
                } else {
                    ('(', 0)
                }
            }
            ArrowHead::Cross => {
                if unicode {
                    ('✗', 0)
                } else {
                    ('x', 0)
                }
            }
            ArrowHead::None => {
                (' ', 1) // No arrow, just line
            }
        };

        // Draw the line (leaving space for arrow)
        let (line_start, line_end) = if going_right {
            (from_x + 1, to_x.saturating_sub(1 - arrow_offset))
        } else {
            (to_x + 1 + arrow_offset, from_x.saturating_sub(1))
        };

        if line_start < line_end {
            self.draw_styled_horizontal(canvas, line_start, line_end, y, solid);
        }

        // Draw arrow head(s)
        if arrow.head != ArrowHead::None {
            canvas.set_char(to_x, y, arrow_char);
        }
        if arrow.head == ArrowHead::Bidirectional {
            let back_char = if unicode {
                if going_right {
                    '◀'
                } else {
                    '▶'
                }
            } else if going_right {
                '<'
            } else {
                '>'
            };
            canvas.set_char(from_x, y, back_char);
        }

        // Draw label lines: first on the arrow row, extras below
        let center_x = (from_x + to_x) / 2;
        for (row, line) in (y..).zip(label_lines.iter()) {
            if !line.is_empty() {
                canvas.draw_text_centered(center_x, row, line);
            }
        }
    }

    /// Draw a self-message loop:
    /// ```text
    /// │─╮
    /// │ │ label
    /// ◀─╯
    /// ```
    fn draw_self_message(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        label_lines: &[String],
        arrow: &ArrowType,
    ) {
        let unicode = self.is_unicode();
        let solid = arrow.line == LineStyle::Solid;
        let h = if solid {
            if unicode {
                '─'
            } else {
                '-'
            }
        } else if unicode {
            '╌'
        } else {
            '-'
        };
        let (top_corner, bottom_corner, v) = if unicode {
            ('╮', '╯', '│')
        } else {
            ('+', '+', '|')
        };

        let lines: Vec<&String> = label_lines.iter().filter(|l| !l.is_empty()).collect();
        let body_rows = lines.len().max(1);
        let bottom = y + body_rows + 1;

        // Outgoing stub
        canvas.set_char(x + 1, y, h);
        canvas.set_char(x + 2, y, top_corner);
        // Vertical connector
        for row in (y + 1)..bottom {
            canvas.set_char(x + 2, row, v);
        }
        // Return stub with head pointing back at the lifeline
        let head = match arrow.head {
            ArrowHead::Open => Some('('),
            ArrowHead::Cross => Some(if unicode { '✗' } else { 'x' }),
            // No head: leave the lifeline character untouched
            ArrowHead::None => None,
            _ => Some(if unicode { '◀' } else { '<' }),
        };
        if let Some(head) = head {
            canvas.set_char(x, bottom, head);
        }
        canvas.set_char(x + 1, bottom, h);
        canvas.set_char(x + 2, bottom, bottom_corner);

        // Label lines beside the connector
        for (i, line) in lines.iter().enumerate() {
            canvas.draw_text(x + 4, y + 1 + i, line);
        }
    }

    /// Draw a labeled block frame (loop/alt/opt/...)
    fn draw_frame(&self, canvas: &mut AsciiCanvas, frame: &PositionedFrame) {
        let chars = self.box_chars();
        // `x2` and `y2` are inside the frame
        let (w, h) = (frame.x2 + 1 - frame.x1, frame.y2 + 1 - frame.y1);
        let rect = Rect::new(frame.x1, frame.y1, w, h);
        canvas.draw_frame(rect, &chars);
        let mut header = String::new();
        if !frame.keyword.is_empty() {
            header.push_str(frame.keyword);
        }
        if !frame.label.is_empty() {
            if !header.is_empty() {
                header.push(' ');
            }
            header.push_str(&frame.label);
        }
        if !header.is_empty() {
            canvas.draw_text(frame.x1 + 2, frame.y1, &format!(" {} ", header));
        }

        let divider_chars = BoxChars {
            horizontal: if self.is_unicode() { '╌' } else { '-' },
            ..chars
        };
        // The divider of an empty last section is on the bottom border: skip it
        for (y, label) in frame.dividers.iter().filter(|(y, _)| *y < frame.y2) {
            canvas.draw_divider(rect, *y, &divider_chars);
            if !label.is_empty() {
                canvas.draw_text(frame.x1 + 2, *y, &format!(" {} ", label));
            }
        }
    }

    /// Draw a note box
    fn draw_note(&self, canvas: &mut AsciiCanvas, note: &PositionedNote) {
        let frame = Rect::new(note.x, note.y, note.width, note.lines.len() + 2);
        // Clear the interior so lifelines don't show through
        canvas.clear_inside(frame);
        canvas.draw_frame(frame, &self.box_chars());
        for (i, line) in note.lines.iter().enumerate() {
            canvas.draw_text_centered(frame.cx(), note.y + 1 + i, line);
        }
    }

    /// Draw a participant grouping box
    fn draw_group_box(&self, canvas: &mut AsciiCanvas, gbox: &PositionedGroupBox) {
        let (w, h) = (gbox.x2 + 1 - gbox.x1, gbox.y2 + 1 - gbox.y1);
        canvas.draw_frame(Rect::new(gbox.x1, gbox.y1, w, h), &self.box_chars());
        if !gbox.label.is_empty() {
            let center = (gbox.x1 + gbox.x2) / 2;
            canvas.draw_text_centered(center, gbox.y1, &format!(" {} ", gbox.label));
        }
    }

    /// Render the database to ASCII
    pub fn render(&self, database: &SequenceDatabase) -> Result<String> {
        let render_span = span!(Level::INFO, "render_sequence");
        let _enter = render_span.enter();

        let layout_algo = SequenceLayoutAlgorithm::new().with_max_width(self.max_width);
        let layout = layout_algo.layout(database)?;

        if layout.participants.is_empty() {
            return Ok(String::new());
        }

        let mut canvas = AsciiCanvas::new(layout.width, layout.height);

        // Title (centered above everything)
        if let Some(title) = &layout.title {
            canvas.draw_text_centered(layout.width / 2, 0, title);
        }

        // Participant grouping boxes (behind headers)
        for gbox in &layout.group_boxes {
            self.draw_group_box(&mut canvas, gbox);
        }

        // Draw participant headers (created participants get their box
        // mid-diagram instead, drawn after messages)
        for participant in &layout.participants {
            if participant.created_y.is_some() {
                continue;
            }
            self.draw_participant(&mut canvas, participant, layout.header_y, false);
        }

        // Draw lifelines (respecting create/destroy lifecycle)
        for participant in &layout.participants {
            let start = participant
                .created_y
                .map(|cy| cy + 3)
                .unwrap_or(layout.lifeline_start_y);
            let end = participant
                .destroyed_y
                .unwrap_or(layout.height - 1)
                .min(layout.height - 1);
            if start <= end {
                self.draw_lifeline(&mut canvas, participant.x, start, end);
            }
        }

        // Activation bars (thicken the lifeline)
        let bar_char = if self.is_unicode() { '║' } else { '#' };
        let lifeline_char = if self.is_unicode() { '│' } else { '|' };
        for bar in &layout.activations {
            for y in bar.y1..=bar.y2.min(layout.height.saturating_sub(1)) {
                let current = canvas.get_char(bar.x, y);
                if current == ' ' || current == lifeline_char {
                    canvas.set_char(bar.x, y, bar_char);
                }
            }
        }

        // Block frames (drawn over lifelines so border rows and labels stay intact)
        for frame in &layout.frames {
            self.draw_frame(&mut canvas, frame);
        }

        // Draw messages
        for msg in &layout.messages {
            if msg.is_self_message() {
                self.draw_self_message(
                    &mut canvas,
                    msg.from_x,
                    msg.y,
                    &msg.label_lines,
                    &msg.arrow,
                );
            } else {
                self.draw_message(
                    &mut canvas,
                    msg.from_x,
                    msg.to_x,
                    msg.y,
                    &msg.label_lines,
                    &msg.arrow,
                );
            }
        }

        // Mid-diagram header boxes for created participants (over the
        // creating message's arrow line)
        for participant in &layout.participants {
            if let Some(created_y) = participant.created_y {
                self.draw_participant(&mut canvas, participant, created_y, true);
            }
        }

        // Destroy markers: ✕ terminates the lifeline
        let cross = if self.is_unicode() { '✕' } else { 'X' };
        for participant in &layout.participants {
            if let Some(destroyed_y) = participant.destroyed_y {
                canvas.set_char(participant.x, destroyed_y, cross);
            }
        }

        // Notes on top
        for note in &layout.notes {
            self.draw_note(&mut canvas, note);
        }

        debug!(
            width = layout.width,
            height = layout.height,
            "Sequence rendering completed"
        );

        Ok(canvas.to_string())
    }
}

impl Default for SequenceRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::core::Renderer<SequenceDatabase> for SequenceRenderer {
    type Output = String;

    fn render(&self, database: &SequenceDatabase) -> Result<Self::Output> {
        self.render(database)
    }

    fn name(&self) -> &'static str {
        "ascii"
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{ArrowType, Message, Participant};
    use super::*;

    #[test]
    fn test_render_single_message() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("Alice", "Bob", "Hello"))
            .unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(!output.is_empty());
        assert!(output.contains("Alice"));
        assert!(output.contains("Bob"));
        assert!(output.contains("Hello"));
    }

    #[test]
    fn test_render_multiple_messages() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("Alice", "Bob", "Hello"))
            .unwrap();
        db.add_message(Message::new("Bob", "Alice", "Hi")).unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.contains("Hello"));
        assert!(output.contains("Hi"));
    }

    #[test]
    fn test_render_with_alias() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::with_label("A", "Alice"))
            .unwrap();
        db.add_participant(Participant::with_label("B", "Bob"))
            .unwrap();
        db.add_message(Message::new("A", "B", "Hi")).unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Should show labels, not ids
        assert!(output.contains("Alice"));
        assert!(output.contains("Bob"));
    }

    #[test]
    fn test_render_empty_database() {
        let db = SequenceDatabase::new();
        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.is_empty());
    }

    #[test]
    fn test_render_dotted_arrow() {
        let mut db = SequenceDatabase::new();
        let msg = Message::new("Alice", "Bob", "Response").with_arrow(ArrowType::dotted_arrow());
        db.add_message(msg).unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        // Should contain dotted line character
        assert!(output.contains('╌') || output.contains('-'));
    }

    #[test]
    fn test_render_self_message() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("John", "John", "Fight against hypochondria"))
            .unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(output.contains("Fight against hypochondria"));
        // Loop-back corners present
        assert!(output.contains('╮'));
        assert!(output.contains('╯'));
    }

    #[test]
    fn test_render_cross_arrow() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("A", "B", "lost").with_arrow(ArrowType::solid_cross()))
            .unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains('✗'));
    }

    #[test]
    fn test_render_create_destroy_lifecycle() {
        use super::super::database::SequenceItem;
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("A", "B", "hi")).unwrap();
        db.add_participant(Participant::new("C")).unwrap();
        db.add_item(SequenceItem::Create("C".into()));
        db.add_message(Message::new("A", "C", "welcome")).unwrap();
        db.add_item(SequenceItem::Destroy("C".into()));
        db.add_message(Message::new("A", "C", "bye")).unwrap();

        let renderer = SequenceRenderer::new();
        let output = renderer.render(&db).unwrap();

        // C's header is mid-diagram, not in the top band
        let lines: Vec<&str> = output.lines().collect();
        assert!(!lines[..3].join("\n").contains('C'), "output:\n{}", output);
        assert!(output.contains('C'));
        // Lifeline terminated with a cross
        assert!(output.contains('✕'), "output:\n{}", output);
    }

    #[test]
    fn test_render_destroy_ascii_cross() {
        use super::super::database::SequenceItem;
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("A", "B", "hi")).unwrap();
        db.add_item(SequenceItem::Destroy("B".into()));
        db.add_message(Message::new("A", "B", "bye")).unwrap();

        let renderer = SequenceRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();
        assert!(output.is_ascii(), "output:\n{}", output);
        assert!(output.contains('X'), "output:\n{}", output);
    }

    #[test]
    fn test_render_actor_glyph_unicode_only() {
        use super::super::database::ParticipantKind;
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::new("Ann").with_kind(ParticipantKind::Actor))
            .unwrap();
        db.add_message(Message::new("Ann", "Sys", "go")).unwrap();

        let unicode_out = SequenceRenderer::new().render(&db).unwrap();
        assert!(unicode_out.contains("☺ Ann"));
        assert!(!unicode_out.contains("☺ Sys"));

        let ascii_out = SequenceRenderer::with_style(CharacterSet::Ascii)
            .render(&db)
            .unwrap();
        assert!(ascii_out.is_ascii(), "output:\n{}", ascii_out);
    }

    #[test]
    fn test_render_ascii_style() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("A", "B", "hi")).unwrap();

        let renderer = SequenceRenderer::with_style(CharacterSet::Ascii);
        let output = renderer.render(&db).unwrap();
        assert!(output.contains('+'));
        assert!(!output.contains('┌'));
    }
}
