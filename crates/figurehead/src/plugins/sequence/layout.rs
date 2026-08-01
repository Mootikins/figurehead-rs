//! Sequence diagram layout algorithm
//!
//! Calculates positions for participants, messages, notes, block frames,
//! grouping boxes and activation bars.

use anyhow::Result;
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

use super::database::{
    Message, NotePosition, Participant, ParticipantKind, SequenceDatabase, SequenceItem,
};

/// Positioned participant for rendering
#[derive(Debug, Clone)]
pub struct PositionedParticipant {
    pub id: String,
    pub label: String,
    pub x: usize,     // Center x position
    pub width: usize, // Width of the participant box
    pub kind: ParticipantKind,
}

/// Positioned message for rendering
#[derive(Debug, Clone)]
pub struct PositionedMessage {
    pub from_x: usize,
    pub to_x: usize,
    pub y: usize,
    /// Label split into display lines (numbered prefix already applied)
    pub label_lines: Vec<String>,
    pub arrow: super::database::ArrowType,
}

impl PositionedMessage {
    pub fn is_self_message(&self) -> bool {
        self.from_x == self.to_x
    }
}

/// Positioned note box
#[derive(Debug, Clone)]
pub struct PositionedNote {
    /// Left column of the note box
    pub x: usize,
    /// Top row of the note box
    pub y: usize,
    /// Total box width including borders
    pub width: usize,
    pub lines: Vec<String>,
}

/// Positioned labeled frame (loop/alt/opt/par/critical/break/rect)
#[derive(Debug, Clone)]
pub struct PositionedFrame {
    /// Keyword shown in the frame label ("loop", "alt", ...; empty for rect)
    pub keyword: &'static str,
    pub label: String,
    pub x1: usize,
    pub x2: usize,
    pub y1: usize,
    pub y2: usize,
    /// Section dividers: (row, label) for else/and/option
    pub dividers: Vec<(usize, String)>,
}

/// Positioned participant grouping box
#[derive(Debug, Clone)]
pub struct PositionedGroupBox {
    pub label: String,
    pub x1: usize,
    pub x2: usize,
    pub y1: usize,
    pub y2: usize,
}

/// Activation bar segment on a lifeline
#[derive(Debug, Clone)]
pub struct ActivationBar {
    pub x: usize,
    pub y1: usize,
    pub y2: usize,
}

/// Layout result containing all positioned elements
#[derive(Debug)]
pub struct SequenceLayoutResult {
    pub participants: Vec<PositionedParticipant>,
    pub messages: Vec<PositionedMessage>,
    pub notes: Vec<PositionedNote>,
    pub frames: Vec<PositionedFrame>,
    pub group_boxes: Vec<PositionedGroupBox>,
    pub activations: Vec<ActivationBar>,
    pub title: Option<String>,
    pub width: usize,
    pub height: usize,
    pub lifeline_start_y: usize, // Y where lifelines begin (after headers)
    pub header_y: usize,         // Y of the participant header top row
}

/// Center-distance constraint between two participant indices
struct SpanConstraint {
    left: usize,
    right: usize,
    min_dist: usize,
}

/// Sequence diagram layout algorithm
pub struct SequenceLayoutAlgorithm {
    participant_padding: usize,
    participant_spacing: usize,
    header_height: usize,
}

impl SequenceLayoutAlgorithm {
    pub fn new() -> Self {
        Self {
            participant_padding: 2, // Padding inside participant box
            participant_spacing: 4, // Space between participants
            header_height: 3,       // Space for participant header
        }
    }

    /// Calculate the width needed for a participant
    fn participant_width(&self, participant: &Participant) -> usize {
        let label_width = UnicodeWidthStr::width(participant.label.as_str());
        label_width + self.participant_padding * 2
    }

    /// Split a label into display lines and apply the autonumber prefix
    fn label_lines(msg: &Message) -> Vec<String> {
        let mut lines: Vec<String> = msg
            .label
            .split('\n')
            .map(|l| l.trim().to_string())
            .collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        if let Some(n) = msg.number {
            if lines[0].is_empty() {
                lines[0] = format!("{}.", n);
            } else {
                lines[0] = format!("{}. {}", n, lines[0]);
            }
        }
        lines
    }

    fn max_line_width(lines: &[String]) -> usize {
        lines
            .iter()
            .map(|l| UnicodeWidthStr::width(l.as_str()))
            .max()
            .unwrap_or(0)
    }

    /// Note display lines (may be multi-line via <br/>)
    fn note_lines(text: &str) -> Vec<String> {
        let lines: Vec<String> = text.split('\n').map(|l| l.trim().to_string()).collect();
        if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        }
    }

    /// Compute maximum block nesting depth
    fn max_block_depth(database: &SequenceDatabase) -> usize {
        let mut depth = 0usize;
        let mut max_depth = 0usize;
        for item in database.items() {
            match item {
                SequenceItem::BlockStart { .. } => {
                    depth += 1;
                    max_depth = max_depth.max(depth);
                }
                SequenceItem::BlockEnd => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        max_depth
    }

    /// Layout the diagram
    pub fn layout(&self, database: &SequenceDatabase) -> Result<SequenceLayoutResult> {
        let layout_span = span!(
            Level::INFO,
            "layout_sequence",
            participants = database.participant_count(),
            messages = database.message_count()
        );
        let _enter = layout_span.enter();

        let participants = database.participants();

        if participants.is_empty() {
            return Ok(SequenceLayoutResult {
                participants: Vec::new(),
                messages: Vec::new(),
                notes: Vec::new(),
                frames: Vec::new(),
                group_boxes: Vec::new(),
                activations: Vec::new(),
                title: database.title().map(String::from),
                width: 0,
                height: 0,
                lifeline_start_y: 0,
                header_y: 0,
            });
        }

        let max_depth = Self::max_block_depth(database);
        let frame_inset = |d: usize| 2 * d;
        // Room reserved left of the first participant for frame borders
        let base_left = 2 + 2 * max_depth.saturating_sub(1);

        // Calculate participant widths
        let widths: Vec<usize> = participants
            .iter()
            .map(|p| self.participant_width(p))
            .collect();
        let last = participants.len() - 1;

        // --- Build spacing constraints (center-to-center distances) -------
        let mut constraints: Vec<SpanConstraint> = Vec::new();
        // Extra space needed left of the first lifeline / right of the last
        let mut left_reach = widths[0] / 2; // distance content extends left of x0
        let mut right_reach = widths[last] - widths[last] / 2; // right of x_last

        for item in database.items() {
            match item {
                SequenceItem::Message(msg) => {
                    let (Some(from_idx), Some(to_idx)) = (
                        database.participant_index(&msg.from),
                        database.participant_index(&msg.to),
                    ) else {
                        continue;
                    };
                    let lines = Self::label_lines(msg);
                    let label_width = Self::max_line_width(&lines);
                    if from_idx == to_idx {
                        // Self message: loop shape + label to the right
                        let reach = 4 + label_width + 1;
                        if from_idx == last {
                            right_reach = right_reach.max(reach);
                        } else {
                            constraints.push(SpanConstraint {
                                left: from_idx,
                                right: from_idx + 1,
                                min_dist: reach + 1,
                            });
                        }
                    } else {
                        let (l, r) = if from_idx < to_idx {
                            (from_idx, to_idx)
                        } else {
                            (to_idx, from_idx)
                        };
                        constraints.push(SpanConstraint {
                            left: l,
                            right: r,
                            min_dist: label_width + 4,
                        });
                    }
                }
                SequenceItem::Note(note) => {
                    let lines = Self::note_lines(&note.text);
                    let text_width = Self::max_line_width(&lines);
                    let box_width = text_width + 4;
                    let indices: Vec<usize> = note
                        .participants
                        .iter()
                        .filter_map(|p| database.participant_index(p))
                        .collect();
                    if indices.is_empty() {
                        continue;
                    }
                    match note.position {
                        NotePosition::Over => {
                            if indices.len() >= 2 && indices[0] != indices[1] {
                                let (l, r) = if indices[0] < indices[1] {
                                    (indices[0], indices[1])
                                } else {
                                    (indices[1], indices[0])
                                };
                                constraints.push(SpanConstraint {
                                    left: l,
                                    right: r,
                                    min_dist: text_width,
                                });
                                if l == 0 {
                                    left_reach = left_reach.max(2);
                                }
                                if r == last {
                                    right_reach = right_reach.max(3);
                                }
                            } else {
                                let i = indices[0];
                                let half = box_width / 2;
                                if i == 0 {
                                    left_reach = left_reach.max(half);
                                } else {
                                    constraints.push(SpanConstraint {
                                        left: i - 1,
                                        right: i,
                                        min_dist: half + 1,
                                    });
                                }
                                if i == last {
                                    right_reach = right_reach.max(box_width - half);
                                } else {
                                    constraints.push(SpanConstraint {
                                        left: i,
                                        right: i + 1,
                                        min_dist: box_width - half + 1,
                                    });
                                }
                            }
                        }
                        NotePosition::LeftOf => {
                            let i = indices[0];
                            if i == 0 {
                                left_reach = left_reach.max(box_width + 1);
                            } else {
                                constraints.push(SpanConstraint {
                                    left: i - 1,
                                    right: i,
                                    min_dist: box_width + 2,
                                });
                            }
                        }
                        NotePosition::RightOf => {
                            let i = indices[0];
                            if i == last {
                                right_reach = right_reach.max(box_width + 2);
                            } else {
                                constraints.push(SpanConstraint {
                                    left: i,
                                    right: i + 1,
                                    min_dist: box_width + 2,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // --- Solve spacing (greedy, in document order) --------------------
        let mut adjusted_spacing = vec![self.participant_spacing; participants.len()];
        for c in &constraints {
            if c.left >= c.right || c.right >= participants.len() {
                continue;
            }
            let mut current_span = widths[c.left] / 2 + widths[c.right] / 2;
            current_span += adjusted_spacing[c.left..c.right].iter().sum::<usize>();
            current_span += widths[(c.left + 1)..c.right].iter().sum::<usize>();

            if c.min_dist > current_span {
                let extra = c.min_dist - current_span;
                let slots = c.right - c.left;
                let per_slot = extra.div_ceil(slots);
                for spacing in &mut adjusted_spacing[c.left..c.right] {
                    *spacing = (*spacing).max(self.participant_spacing + per_slot);
                }
            }
        }

        // --- Position participants ----------------------------------------
        let left_margin = base_left.max(left_reach.saturating_sub(widths[0] / 2) + base_left);
        let mut positioned_participants = Vec::new();
        let mut x = left_margin;

        for (i, participant) in participants.iter().enumerate() {
            let width = widths[i];
            let center_x = x + width / 2;

            positioned_participants.push(PositionedParticipant {
                id: participant.id.clone(),
                label: participant.label.clone(),
                x: center_x,
                width,
                kind: participant.kind,
            });

            x += width + if i < last { adjusted_spacing[i] } else { 0 };
        }

        // Content extends at least to the right edge of the last box
        let last_center = positioned_participants[last].x;
        let content_max_x = (x - 1).max(last_center + right_reach);

        // --- Vertical walk over items --------------------------------------
        let title = database.title().map(String::from);
        let title_h = if title.is_some() { 2 } else { 0 };
        let has_boxes = !database.boxes().is_empty();
        let header_y = title_h + if has_boxes { 1 } else { 0 };
        let lifeline_start_y = if has_boxes {
            header_y + self.header_height
        } else {
            header_y + self.header_height - 1
        };

        let mut y = lifeline_start_y + 1;
        let mut positioned_messages = Vec::new();
        let mut positioned_notes = Vec::new();
        let mut finished_frames: Vec<PositionedFrame> = Vec::new();
        let mut frame_depths: Vec<usize> = Vec::new(); // parallel to finished_frames
        let mut frame_stack: Vec<(PositionedFrame, usize)> = Vec::new(); // (frame, depth)
        let mut activation_stacks: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        let mut activations: Vec<ActivationBar> = Vec::new();
        let mut last_message_y: Option<usize> = None;
        // Minimum total width required by frame labels
        let mut frame_width_req = 0usize;

        for item in database.items() {
            match item {
                SequenceItem::Message(msg) => {
                    let (Some(from_idx), Some(to_idx)) = (
                        database.participant_index(&msg.from),
                        database.participant_index(&msg.to),
                    ) else {
                        continue;
                    };
                    let from_x = positioned_participants[from_idx].x;
                    let to_x = positioned_participants[to_idx].x;
                    let lines = Self::label_lines(msg);
                    let line_count = lines.iter().filter(|l| !l.is_empty()).count().max(1);

                    if msg.activate_target {
                        activation_stacks.entry(msg.to.clone()).or_default().push(y);
                    }

                    positioned_messages.push(PositionedMessage {
                        from_x,
                        to_x,
                        y,
                        label_lines: lines,
                        arrow: msg.arrow,
                    });
                    last_message_y = Some(y);

                    let rows = if from_idx == to_idx {
                        // Self-loop occupies 3 rows minimum
                        (line_count + 2).max(3)
                    } else {
                        line_count
                    };

                    if msg.deactivate_source {
                        if let Some(start) =
                            activation_stacks.entry(msg.from.clone()).or_default().pop()
                        {
                            activations.push(ActivationBar {
                                x: from_x,
                                y1: start,
                                y2: y + rows - 1,
                            });
                        }
                    }

                    y += rows + 1;
                }
                SequenceItem::Note(note) => {
                    let indices: Vec<usize> = note
                        .participants
                        .iter()
                        .filter_map(|p| database.participant_index(p))
                        .collect();
                    if indices.is_empty() {
                        continue;
                    }
                    let lines = Self::note_lines(&note.text);
                    let text_width = Self::max_line_width(&lines);
                    let min_box_width = text_width + 4;

                    let (bx, bw) = match note.position {
                        NotePosition::Over => {
                            if indices.len() >= 2 && indices[0] != indices[1] {
                                let (l, r) = if indices[0] < indices[1] {
                                    (indices[0], indices[1])
                                } else {
                                    (indices[1], indices[0])
                                };
                                let xl = positioned_participants[l].x;
                                let xr = positioned_participants[r].x;
                                let bx = xl.saturating_sub(2);
                                let bw = (xr + 2 - bx + 1).max(min_box_width);
                                (bx, bw)
                            } else {
                                let cx = positioned_participants[indices[0]].x;
                                (cx.saturating_sub(min_box_width / 2), min_box_width)
                            }
                        }
                        NotePosition::LeftOf => {
                            let cx = positioned_participants[indices[0]].x;
                            (cx.saturating_sub(min_box_width + 1), min_box_width)
                        }
                        NotePosition::RightOf => {
                            let cx = positioned_participants[indices[0]].x;
                            (cx + 2, min_box_width)
                        }
                    };

                    positioned_notes.push(PositionedNote {
                        x: bx,
                        y,
                        width: bw,
                        lines: lines.clone(),
                    });
                    y += lines.len() + 3;
                }
                SequenceItem::BlockStart { kind, label } => {
                    let depth = frame_stack.len();
                    let keyword = kind.keyword();
                    let label_len = UnicodeWidthStr::width(keyword)
                        + if label.is_empty() {
                            0
                        } else {
                            UnicodeWidthStr::width(label.as_str()) + 1
                        };
                    frame_width_req = frame_width_req.max(2 * frame_inset(depth) + label_len + 8);
                    frame_stack.push((
                        PositionedFrame {
                            keyword,
                            label: label.clone(),
                            x1: 0,
                            x2: 0,
                            y1: y,
                            y2: 0,
                            dividers: Vec::new(),
                        },
                        depth,
                    ));
                    y += 1;
                }
                SequenceItem::BlockDivider { label } => {
                    if let Some((frame, depth)) = frame_stack.last_mut() {
                        frame.dividers.push((y, label.clone()));
                        let label_len = UnicodeWidthStr::width(label.as_str());
                        frame_width_req =
                            frame_width_req.max(2 * frame_inset(*depth) + label_len + 8);
                        y += 1;
                    }
                }
                SequenceItem::BlockEnd => {
                    if let Some((mut frame, depth)) = frame_stack.pop() {
                        frame.y2 = (y.saturating_sub(1)).max(frame.y1 + 1);
                        y = frame.y2 + 2;
                        finished_frames.push(frame);
                        frame_depths.push(depth);
                    }
                }
                SequenceItem::Activate(id) => {
                    let start = last_message_y.unwrap_or(y);
                    activation_stacks.entry(id.clone()).or_default().push(start);
                }
                SequenceItem::Deactivate(id) => {
                    if let Some(start) = activation_stacks.entry(id.clone()).or_default().pop() {
                        if let Some(idx) = database.participant_index(id) {
                            let end = last_message_y.unwrap_or(y);
                            activations.push(ActivationBar {
                                x: positioned_participants[idx].x,
                                y1: start,
                                y2: end,
                            });
                        }
                    }
                }
            }
        }

        // Close any unterminated frames
        while let Some((mut frame, depth)) = frame_stack.pop() {
            frame.y2 = (y.saturating_sub(1)).max(frame.y1 + 1);
            y = frame.y2 + 2;
            finished_frames.push(frame);
            frame_depths.push(depth);
        }

        let total_height = y + 1;

        // Close unterminated activations at the bottom
        for (id, stack) in activation_stacks {
            if let Some(idx) = database.participant_index(&id) {
                for start in stack {
                    activations.push(ActivationBar {
                        x: positioned_participants[idx].x,
                        y1: start,
                        y2: total_height.saturating_sub(2),
                    });
                }
            }
        }

        // --- Final width -----------------------------------------------------
        let extra_right = 2 * max_depth.saturating_sub(1);
        let mut total_width = content_max_x + 3 + extra_right;
        total_width = total_width.max(frame_width_req);
        if let Some(t) = &title {
            total_width = total_width.max(UnicodeWidthStr::width(t.as_str()) + 2);
        }

        // Assign frame x extents now that the width is known
        let mut frames = finished_frames;
        for (frame, depth) in frames.iter_mut().zip(frame_depths.iter()) {
            frame.x1 = frame_inset(*depth);
            frame.x2 = total_width - 1 - frame_inset(*depth);
        }

        // --- Group boxes -----------------------------------------------------
        let mut group_boxes = Vec::new();
        for b in database.boxes() {
            let members: Vec<&PositionedParticipant> = positioned_participants
                .iter()
                .filter(|p| b.participants.contains(&p.id))
                .collect();
            if members.is_empty() {
                continue;
            }
            let x1 = members
                .iter()
                .map(|p| p.x.saturating_sub(p.width / 2))
                .min()
                .unwrap()
                .saturating_sub(2);
            let x2 = members
                .iter()
                .map(|p| p.x.saturating_sub(p.width / 2) + p.width - 1)
                .max()
                .unwrap()
                + 2;
            group_boxes.push(PositionedGroupBox {
                label: b.label.clone(),
                x1,
                x2,
                y1: title_h,
                y2: header_y + self.header_height,
            });
            total_width = total_width.max(x2 + 2);
        }

        debug!(
            width = total_width,
            height = total_height,
            frames = frames.len(),
            notes = positioned_notes.len(),
            "Sequence layout completed"
        );

        Ok(SequenceLayoutResult {
            participants: positioned_participants,
            messages: positioned_messages,
            notes: positioned_notes,
            frames,
            group_boxes,
            activations,
            title,
            width: total_width,
            height: total_height,
            lifeline_start_y,
            header_y,
        })
    }
}

impl Default for SequenceLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::Message;
    use super::*;

    #[test]
    fn test_empty_layout() {
        let db = SequenceDatabase::new();
        let layout = SequenceLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.participants.len(), 0);
        assert_eq!(result.messages.len(), 0);
    }

    #[test]
    fn test_two_participants() {
        let mut db = SequenceDatabase::new();
        db.add_participant(Participant::new("Alice")).unwrap();
        db.add_participant(Participant::new("Bob")).unwrap();

        let layout = SequenceLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.participants.len(), 2);
        assert!(result.participants[0].x < result.participants[1].x);
    }

    #[test]
    fn test_message_positioning() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("Alice", "Bob", "Hello"))
            .unwrap();
        db.add_message(Message::new("Bob", "Alice", "Hi")).unwrap();

        let layout = SequenceLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.messages.len(), 2);
        // Second message should be below first
        assert!(result.messages[1].y > result.messages[0].y);
    }

    #[test]
    fn test_message_direction() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("Alice", "Bob", "Right"))
            .unwrap();
        db.add_message(Message::new("Bob", "Alice", "Left"))
            .unwrap();

        let layout = SequenceLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        // First message goes right (from_x < to_x)
        assert!(result.messages[0].from_x < result.messages[0].to_x);
        // Second message goes left (from_x > to_x)
        assert!(result.messages[1].from_x > result.messages[1].to_x);
    }

    #[test]
    fn test_self_message_gets_extra_rows() {
        let mut db = SequenceDatabase::new();
        db.add_message(Message::new("A", "A", "think")).unwrap();
        db.add_message(Message::new("A", "B", "done")).unwrap();

        let layout = SequenceLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert!(result.messages[0].is_self_message());
        // Self message takes 3 rows + blank before the next message
        assert!(result.messages[1].y >= result.messages[0].y + 4);
    }

    #[test]
    fn test_frame_positions() {
        let mut db = SequenceDatabase::new();
        db.add_item(SequenceItem::BlockStart {
            kind: super::super::database::BlockKind::Loop,
            label: "every minute".into(),
        });
        db.add_message(Message::new("A", "B", "ping")).unwrap();
        db.add_item(SequenceItem::BlockEnd);

        let layout = SequenceLayoutAlgorithm::new();
        let result = layout.layout(&db).unwrap();

        assert_eq!(result.frames.len(), 1);
        let frame = &result.frames[0];
        assert!(frame.y1 < result.messages[0].y);
        assert!(frame.y2 > result.messages[0].y);
        assert_eq!(frame.x1, 0);
        assert!(frame.x2 > frame.x1);
    }
}
