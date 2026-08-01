//! State diagram ASCII renderer
//!
//! Renders state diagrams as ASCII art, including composite (nested) state
//! boxes, choice diamonds, fork/join bars, self-loops, and back-edges
//! (cycles).

use super::database::{NotePosition, StateDatabase, StateKind, START_TERMINAL};
use super::layout::{Orientation, PositionedTransition, StateLayoutAlgorithm, StateLayoutResult};
use crate::core::{AsciiCanvas, CharacterSet, Database, NodeShape, Renderer};
use anyhow::Result;
use std::collections::HashMap;
use tracing::{debug, span, trace, warn, Level};

/// Maximum text width inside a note box before wrapping
const NOTE_WRAP_WIDTH: usize = 28;

/// A note box planned for drawing beside a state
struct NotePlan {
    lines: Vec<String>,
    width: usize,
    height: usize,
    /// Target state id (None for floating notes)
    target: Option<String>,
    position: NotePosition,
}

/// Wrap text at word boundaries to at most `max` characters per line
fn wrap_text(text: &str, max: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current = word.to_string();
        } else if current.chars().count() + 1 + word.chars().count() <= max {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Box drawing characters
struct BoxChars {
    top_left: char,
    top_right: char,
    bottom_left: char,
    bottom_right: char,
    horizontal: char,
    vertical: char,
    tee_left: char,
    tee_right: char,
}

impl BoxChars {
    fn unicode() -> Self {
        Self {
            top_left: '┌',
            top_right: '┐',
            bottom_left: '└',
            bottom_right: '┘',
            horizontal: '─',
            vertical: '│',
            tee_left: '├',
            tee_right: '┤',
        }
    }

    fn ascii() -> Self {
        Self {
            top_left: '+',
            top_right: '+',
            bottom_left: '+',
            bottom_right: '+',
            horizontal: '-',
            vertical: '|',
            tee_left: '+',
            tee_right: '+',
        }
    }
}

/// State rectangle: (x, y, width, height)
type Rect = (usize, usize, usize, usize);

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

    fn box_chars(&self) -> BoxChars {
        if self.is_unicode() {
            BoxChars::unicode()
        } else {
            BoxChars::ascii()
        }
    }

    /// Draw a terminal state (start/end circle)
    fn draw_terminal(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        width: usize,
        is_start: bool,
    ) {
        let center_x = x + width / 2;

        if self.is_unicode() {
            if is_start {
                canvas.draw_text_centered(center_x, y + 1, "(●)");
            } else {
                canvas.draw_text_centered(center_x, y + 1, "(○)");
            }
        } else if is_start {
            canvas.draw_text_centered(center_x, y + 1, "(*)");
        } else {
            canvas.draw_text_centered(center_x, y + 1, "(o)");
        }
    }

    /// Draw a choice pseudo-state (diamond glyph)
    fn draw_choice(&self, canvas: &mut AsciiCanvas, x: usize, y: usize, width: usize) {
        let center_x = x + width / 2;
        if self.is_unicode() {
            canvas.draw_text_centered(center_x, y + 1, "◇");
        } else {
            canvas.draw_text_centered(center_x, y + 1, "<>");
        }
    }

    /// Draw a fork/join pseudo-state (thick horizontal bar)
    fn draw_bar(&self, canvas: &mut AsciiCanvas, x: usize, y: usize, width: usize) {
        let bar_char = if self.is_unicode() { '═' } else { '=' };
        for i in 0..width {
            canvas.set_char(x + i, y + 1, bar_char);
        }
    }

    /// Draw the border of a box
    fn draw_box_border(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) {
        let chars = self.box_chars();

        // Top border
        canvas.set_char(x, y, chars.top_left);
        for i in 1..width - 1 {
            canvas.set_char(x + i, y, chars.horizontal);
        }
        canvas.set_char(x + width - 1, y, chars.top_right);

        // Sides
        for row in 1..height - 1 {
            canvas.set_char(x, y + row, chars.vertical);
            canvas.set_char(x + width - 1, y + row, chars.vertical);
        }

        // Bottom border
        canvas.set_char(x, y + height - 1, chars.bottom_left);
        for i in 1..width - 1 {
            canvas.set_char(x + i, y + height - 1, chars.horizontal);
        }
        canvas.set_char(x + width - 1, y + height - 1, chars.bottom_right);
    }

    /// Draw a state box
    fn draw_state_box(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        label: &str,
    ) {
        self.draw_box_border(canvas, x, y, width, height);

        // Center label
        let center_x = x + width / 2;
        let center_y = y + height / 2;
        canvas.draw_text_centered(center_x, center_y, label);
    }

    /// Draw a composite state: enclosing box with a title bar and the
    /// pre-rendered child sub-diagram inside
    fn draw_composite(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        title: &str,
        body: &[String],
    ) {
        let chars = self.box_chars();
        self.draw_box_border(canvas, x, y, width, height);

        // Title row
        canvas.draw_text_centered(x + width / 2, y + 1, title);

        if body.is_empty() {
            return;
        }

        // Separator row below the title
        canvas.set_char(x, y + 2, chars.tee_left);
        for i in 1..width - 1 {
            canvas.set_char(x + i, y + 2, chars.horizontal);
        }
        canvas.set_char(x + width - 1, y + 2, chars.tee_right);

        // Blit the child sub-diagram centered inside the box
        let body_width = body.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let inner_width = width.saturating_sub(2);
        let x_offset = x + 1 + inner_width.saturating_sub(body_width) / 2;
        for (row, line) in body.iter().enumerate() {
            for (col, c) in line.chars().enumerate() {
                if c != ' ' {
                    canvas.set_char(x_offset + col, y + 3 + row, c);
                }
            }
        }
    }

    /// Draw a single downward edge between two points with optional label
    fn draw_single_edge(
        &self,
        canvas: &mut AsciiCanvas,
        from_x: usize,
        from_y: usize,
        to_x: usize,
        to_y: usize,
        label: Option<&str>,
    ) {
        if from_y >= to_y {
            return;
        }

        let arrow_down = if self.is_unicode() { '▼' } else { 'v' };
        let v_line = if self.is_unicode() { '│' } else { '|' };
        let h_line = if self.is_unicode() { '─' } else { '-' };

        if from_x == to_x {
            // Straight vertical line
            for y in from_y..to_y {
                canvas.set_char(from_x, y, v_line);
            }
            canvas.set_char(from_x, to_y, arrow_down);

            // Draw label to the right of the line
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let label_y = from_y + (to_y - from_y) / 2;
                    canvas.draw_text(from_x + 2, label_y, lbl);
                }
            }
        } else {
            // Orthogonal routing: vertical down, then horizontal, then vertical to target
            let mid_y = from_y + (to_y - from_y) / 2;

            // First vertical segment
            for y in from_y..mid_y {
                canvas.set_char(from_x, y, v_line);
            }

            // Corner at source x
            let corner1 = if self.is_unicode() {
                if to_x > from_x {
                    '└'
                } else {
                    '┘'
                }
            } else {
                '+'
            };
            canvas.set_char(from_x, mid_y, corner1);

            // Horizontal segment
            let (h_start, h_end) = if to_x > from_x {
                (from_x + 1, to_x)
            } else {
                (to_x + 1, from_x)
            };
            for x in h_start..h_end {
                canvas.set_char(x, mid_y, h_line);
            }

            // Corner at target x
            let corner2 = if self.is_unicode() {
                if to_x > from_x {
                    '┐'
                } else {
                    '┌'
                }
            } else {
                '+'
            };
            canvas.set_char(to_x, mid_y, corner2);

            // Second vertical segment
            for y in (mid_y + 1)..to_y {
                canvas.set_char(to_x, y, v_line);
            }
            canvas.set_char(to_x, to_y, arrow_down);

            // Draw label on horizontal segment
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let label_x = (from_x + to_x) / 2;
                    let label_start = label_x.saturating_sub(lbl.chars().count() / 2);
                    canvas.draw_text(label_start, mid_y.saturating_sub(1), lbl);
                }
            }
        }
    }

    /// Draw a single upward edge (BT layouts): from just above the source box
    /// up to `to_y` where the arrow head sits, pointing at the target bottom
    fn draw_single_edge_up(
        &self,
        canvas: &mut AsciiCanvas,
        from_x: usize,
        from_y: usize,
        to_x: usize,
        to_y: usize,
        label: Option<&str>,
    ) {
        if to_y >= from_y {
            return;
        }
        let arrow_up = if self.is_unicode() { '▲' } else { '^' };
        let v_line = if self.is_unicode() { '│' } else { '|' };
        let h_line = if self.is_unicode() { '─' } else { '-' };

        if from_x == to_x {
            for y in (to_y + 1)..=from_y {
                canvas.set_char(from_x, y, v_line);
            }
            canvas.set_char(from_x, to_y, arrow_up);
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    canvas.draw_text(from_x + 2, to_y + (from_y - to_y) / 2, lbl);
                }
            }
        } else {
            let mid_y = to_y + (from_y - to_y) / 2;
            for y in (mid_y + 1)..=from_y {
                canvas.set_char(from_x, y, v_line);
            }
            // Corner where the line leaves the source column (from below,
            // turning toward the target column)
            let corner1 = if self.is_unicode() {
                if to_x > from_x {
                    '┌'
                } else {
                    '┐'
                }
            } else {
                '+'
            };
            canvas.set_char(from_x, mid_y, corner1);
            let (h_start, h_end) = if to_x > from_x {
                (from_x + 1, to_x)
            } else {
                (to_x + 1, from_x)
            };
            for x in h_start..h_end {
                canvas.set_char(x, mid_y, h_line);
            }
            // Corner where the line turns up into the target column
            let corner2 = if self.is_unicode() {
                if to_x > from_x {
                    '┘'
                } else {
                    '└'
                }
            } else {
                '+'
            };
            canvas.set_char(to_x, mid_y, corner2);
            for y in (to_y + 1)..mid_y {
                canvas.set_char(to_x, y, v_line);
            }
            canvas.set_char(to_x, to_y, arrow_up);
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let label_x = (from_x + to_x) / 2;
                    canvas.draw_text(
                        label_x.saturating_sub(lbl.chars().count() / 2),
                        mid_y.saturating_sub(1),
                        lbl,
                    );
                }
            }
        }
    }

    /// Draw a single horizontal edge (LR/RL layouts). `arrow_x` is the cell
    /// where the arrow head is drawn, adjacent to the target border.
    fn draw_single_edge_h(
        &self,
        canvas: &mut AsciiCanvas,
        from_x: usize,
        from_y: usize,
        arrow_x: usize,
        to_y: usize,
        label: Option<&str>,
    ) {
        if from_x == arrow_x {
            return;
        }
        let rightward = arrow_x > from_x;
        let arrow = if self.is_unicode() {
            if rightward {
                '►'
            } else {
                '◄'
            }
        } else if rightward {
            '>'
        } else {
            '<'
        };
        let v_line = if self.is_unicode() { '│' } else { '|' };
        let h_line = if self.is_unicode() { '─' } else { '-' };

        if from_y == to_y {
            let (h_start, h_end) = if rightward {
                (from_x, arrow_x)
            } else {
                (arrow_x + 1, from_x + 1)
            };
            for x in h_start..h_end {
                canvas.set_char(x, from_y, h_line);
            }
            canvas.set_char(arrow_x, to_y, arrow);
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let len = lbl.chars().count();
                    let mid = (from_x + arrow_x) / 2;
                    if len + 2 < h_end.saturating_sub(h_start) {
                        // Label fits inline on the line itself
                        canvas.draw_text(mid.saturating_sub(len / 2), from_y, lbl);
                    } else {
                        // Fall back to the free row above the box band
                        canvas.draw_text(
                            mid.saturating_sub(len / 2),
                            from_y.saturating_sub(2),
                            lbl,
                        );
                    }
                }
            }
        } else {
            let mid_x = (from_x + arrow_x) / 2;
            let (h1_start, h1_end) = if rightward {
                (from_x, mid_x)
            } else {
                (mid_x + 1, from_x + 1)
            };
            for x in h1_start..h1_end {
                canvas.set_char(x, from_y, h_line);
            }
            let downward = to_y > from_y;
            // Corner leaving the source row toward the target row
            let corner1 = if self.is_unicode() {
                match (rightward, downward) {
                    (true, true) => '┐',
                    (true, false) => '┘',
                    (false, true) => '┌',
                    (false, false) => '└',
                }
            } else {
                '+'
            };
            self.set_corner(canvas, mid_x, from_y, corner1);
            let (v_start, v_end) = if downward {
                (from_y + 1, to_y)
            } else {
                (to_y + 1, from_y)
            };
            for y in v_start..v_end {
                canvas.set_char(mid_x, y, v_line);
            }
            // Corner turning back onto the target row
            let corner2 = if self.is_unicode() {
                match (rightward, downward) {
                    (true, true) => '└',
                    (true, false) => '┌',
                    (false, true) => '┘',
                    (false, false) => '┐',
                }
            } else {
                '+'
            };
            self.set_corner(canvas, mid_x, to_y, corner2);
            let (h2_start, h2_end) = if rightward {
                (mid_x + 1, arrow_x)
            } else {
                (arrow_x + 1, mid_x)
            };
            for x in h2_start..h2_end {
                canvas.set_char(x, to_y, h_line);
            }
            canvas.set_char(arrow_x, to_y, arrow);
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let mid = (from_x + mid_x) / 2;
                    canvas.draw_text(
                        mid.saturating_sub(lbl.chars().count() / 2),
                        from_y.saturating_sub(1),
                        lbl,
                    );
                }
            }
        }
    }

    /// Draw a self-loop above the box (used in horizontal layouts where the
    /// right side is occupied by outgoing edges)
    fn draw_self_loop_top(&self, canvas: &mut AsciiCanvas, rect: Rect, label: Option<&str>) {
        let (x, y, w, _h) = rect;
        if y < 2 {
            return;
        }
        let cx = x + w / 2;
        let x1 = cx.saturating_sub(2).max(x + 1);
        let x2 = (cx + 1).min(x + w.saturating_sub(2));
        let h_line = if self.is_unicode() { '─' } else { '-' };
        let arrow_down = if self.is_unicode() { '▼' } else { 'v' };
        let (left_corner, right_corner) = if self.is_unicode() {
            ('┌', '┐')
        } else {
            ('+', '+')
        };

        canvas.set_char(x1, y - 1, if self.is_unicode() { '│' } else { '|' });
        canvas.set_char(x1, y - 2, left_corner);
        for col in (x1 + 1)..x2 {
            canvas.set_char(col, y - 2, h_line);
        }
        canvas.set_char(x2, y - 2, right_corner);
        canvas.set_char(x2, y - 1, arrow_down);

        if let Some(lbl) = label {
            if !lbl.is_empty() {
                canvas.draw_text(x2 + 2, y - 2, lbl);
            }
        }
    }

    /// True when the direct upward route (BT) would cut through a state box
    fn up_route_blocked(trans: &PositionedTransition, obstacles: &[Rect]) -> bool {
        let from_x = trans.from_x;
        let from_y = trans.from_y;
        let to_x = trans.to_x;
        let to_y = trans.to_y;
        if to_y >= from_y {
            return false;
        }
        if from_x == to_x {
            return Self::col_blocked(obstacles, from_x, to_y + 1, from_y + 1);
        }
        let mid_y = to_y + (from_y - to_y) / 2;
        let (x_min, x_max) = if to_x > from_x {
            (from_x, to_x)
        } else {
            (to_x, from_x)
        };
        Self::col_blocked(obstacles, from_x, mid_y + 1, from_y + 1)
            || Self::span_blocked(obstacles, mid_y, x_min, x_max + 1, &[])
            || Self::col_blocked(obstacles, to_x, to_y + 1, mid_y)
    }

    /// True when the direct horizontal route (LR/RL) would cut through a
    /// state box. `arrow_x` is the arrow cell adjacent to the target border.
    fn h_route_blocked(arrow_x: usize, trans: &PositionedTransition, obstacles: &[Rect]) -> bool {
        let from_x = trans.from_x;
        let from_y = trans.from_y;
        let to_y = trans.to_y;
        let (x_min, x_max) = if arrow_x > from_x {
            (from_x, arrow_x)
        } else {
            (arrow_x + 1, from_x + 1)
        };
        if from_y == to_y {
            return Self::span_blocked(obstacles, from_y, x_min, x_max, &[]);
        }
        let mid_x = (from_x + arrow_x) / 2;
        let (y_min, y_max) = if to_y > from_y {
            (from_y + 1, to_y)
        } else {
            (to_y + 1, from_y)
        };
        let (h1_min, h1_max, h2_min, h2_max) = if arrow_x > from_x {
            (from_x, mid_x + 1, mid_x, arrow_x)
        } else {
            (mid_x, from_x + 1, arrow_x + 1, mid_x + 1)
        };
        Self::span_blocked(obstacles, from_y, h1_min, h1_max, &[])
            || Self::col_blocked(obstacles, mid_x, y_min, y_max)
            || Self::span_blocked(obstacles, to_y, h2_min, h2_max, &[])
    }

    /// Set a corner character, merging with an existing sibling corner into
    /// a tee junction where two edges share the cell
    fn set_corner(&self, canvas: &mut AsciiCanvas, x: usize, y: usize, c: char) {
        if !self.is_unicode() {
            canvas.set_char(x, y, '+');
            return;
        }
        let existing = canvas.get_char(x, y);
        let merged = match (existing, c) {
            ('┘', '┐') | ('┐', '┘') | ('┤', '┘') | ('┤', '┐') => '┤',
            ('└', '┌') | ('┌', '└') | ('├', '└') | ('├', '┌') => '├',
            ('┘', '└') | ('└', '┘') | ('┴', '└') | ('┴', '┘') => '┴',
            ('┐', '┌') | ('┌', '┐') | ('┬', '┌') | ('┬', '┐') => '┬',
            _ => c,
        };
        canvas.set_char(x, y, merged);
    }

    /// Plot a line character, drawing a crossing glyph where perpendicular
    /// line segments intersect and never erasing arrow heads
    fn plot_line(&self, canvas: &mut AsciiCanvas, x: usize, y: usize, c: char) {
        let existing = canvas.get_char(x, y);
        if matches!(existing, '▲' | '▼' | '◄' | '►' | '^' | 'v' | '<' | '>') {
            return;
        }
        let crossing = if self.is_unicode() { '┼' } else { '+' };
        let perpendicular = matches!(
            (c, existing),
            ('│', '─') | ('─', '│') | ('|', '-') | ('-', '|')
        );
        if perpendicular || existing == crossing {
            canvas.set_char(x, y, crossing);
        } else {
            canvas.set_char(x, y, c);
        }
    }

    /// Draw a back-edge for horizontal layouts through a channel row below
    /// the diagram
    fn draw_back_edge_h(
        &self,
        canvas: &mut AsciiCanvas,
        from_rect: Rect,
        to_rect: Rect,
        channel_y: usize,
        label: Option<&str>,
        obstacles: &[Rect],
    ) {
        let (fx, fy, fw, fh) = from_rect;
        let (tx, ty, tw, th) = to_rect;
        // Bias exits right-of-center and entries left-of-center so an exit
        // and an entry on the same state never share a column
        let fcx = (fx + fw / 2 + 1).min(fx + fw.saturating_sub(1));
        let fcy = fy + fh / 2;
        let tcx = (tx + tw / 2).saturating_sub(1).max(tx);
        let tcy = ty + th / 2;

        // Same column (stacked states): draw a direct vertical edge
        if tx < fx + fw && fx < tx + tw {
            if ty >= fy + fh {
                self.draw_single_edge(canvas, fcx, fy + fh, tcx, ty.saturating_sub(1), label);
            } else if fy >= ty + th {
                self.draw_single_edge_up(canvas, fcx, fy.saturating_sub(1), tcx, ty + th, label);
            }
            return;
        }

        let v_line = if self.is_unicode() { '│' } else { '|' };
        let h_line = if self.is_unicode() { '─' } else { '-' };
        let arrow_up = if self.is_unicode() { '▲' } else { '^' };

        let target_is_east = tcx > fcx;

        // Exit the source through the bottom if free, otherwise through the
        // side facing the target
        let exit_x = if !Self::col_blocked(obstacles, fcx, fy + fh, channel_y) {
            for y in (fy + fh)..channel_y {
                self.plot_line(canvas, fcx, y, v_line);
            }
            fcx
        } else if target_is_east {
            let ex = fx + fw + 1;
            canvas.set_char(fx + fw, fcy, h_line);
            canvas.set_char(ex, fcy, if self.is_unicode() { '┐' } else { '+' });
            for y in (fcy + 1)..channel_y {
                self.plot_line(canvas, ex, y, v_line);
            }
            ex
        } else {
            let ex = fx.saturating_sub(2);
            canvas.set_char(fx.saturating_sub(1), fcy, h_line);
            canvas.set_char(ex, fcy, if self.is_unicode() { '┌' } else { '+' });
            for y in (fcy + 1)..channel_y {
                self.plot_line(canvas, ex, y, v_line);
            }
            ex
        };

        // Enter the target through the bottom if free, otherwise through the
        // side facing the source
        let entry_x = if !Self::col_blocked(obstacles, tcx, ty + th, channel_y) {
            canvas.set_char(tcx, ty + th, arrow_up);
            for y in (ty + th + 1)..channel_y {
                self.plot_line(canvas, tcx, y, v_line);
            }
            tcx
        } else if target_is_east {
            // Approach from the west
            let ex = tx.saturating_sub(2);
            canvas.set_char(
                tx.saturating_sub(1),
                tcy,
                if self.is_unicode() { '►' } else { '>' },
            );
            canvas.set_char(ex, tcy, if self.is_unicode() { '┌' } else { '+' });
            for y in (tcy + 1)..channel_y {
                self.plot_line(canvas, ex, y, v_line);
            }
            ex
        } else {
            // Approach from the east
            let ex = tx + tw + 1;
            canvas.set_char(tx + tw, tcy, if self.is_unicode() { '◄' } else { '<' });
            canvas.set_char(ex, tcy, if self.is_unicode() { '┐' } else { '+' });
            for y in (tcy + 1)..channel_y {
                self.plot_line(canvas, ex, y, v_line);
            }
            ex
        };

        // Horizontal run along the channel row
        let (x_min, x_max) = if exit_x < entry_x {
            (exit_x, entry_x)
        } else {
            (entry_x, exit_x)
        };
        let (left_corner, right_corner) = if self.is_unicode() {
            ('└', '┘')
        } else {
            ('+', '+')
        };
        canvas.set_char(x_min, channel_y, left_corner);
        for x in (x_min + 1)..x_max {
            self.plot_line(canvas, x, channel_y, h_line);
        }
        canvas.set_char(x_max, channel_y, right_corner);

        if let Some(lbl) = label {
            if !lbl.is_empty() {
                let mid = (x_min + x_max) / 2;
                canvas.draw_text(
                    mid.saturating_sub(lbl.chars().count() / 2),
                    channel_y + 1,
                    lbl,
                );
            }
        }
    }

    /// Draw a self-loop (A --> A) as a small loop on the right side of the box
    fn draw_self_loop(&self, canvas: &mut AsciiCanvas, rect: Rect, label: Option<&str>) {
        let (x, y, w, h) = rect;
        let cy = y + h / 2;
        let top = cy.saturating_sub(1);
        let right = x + w;

        let h_line = if self.is_unicode() { '─' } else { '-' };
        let arrow_left = if self.is_unicode() { '◄' } else { '<' };
        let (top_corner, bottom_corner) = if self.is_unicode() {
            ('┐', '┘')
        } else {
            ('+', '+')
        };

        // Out of the box on the upper row, back into it on the center row
        canvas.set_char(right, top, h_line);
        canvas.set_char(right + 1, top, h_line);
        canvas.set_char(right + 2, top, top_corner);
        canvas.set_char(right, cy, arrow_left);
        canvas.set_char(right + 1, cy, h_line);
        canvas.set_char(right + 2, cy, bottom_corner);

        if let Some(lbl) = label {
            if !lbl.is_empty() {
                canvas.draw_text(right + 4, cy, lbl);
            }
        }
    }

    /// Draw a back-edge (upward or same-rank transition) routed through a
    /// vertical channel on the right side of the diagram
    fn draw_back_edge(
        &self,
        canvas: &mut AsciiCanvas,
        from_rect: Rect,
        to_rect: Rect,
        channel_x: usize,
        label: Option<&str>,
        obstacles: &[Rect],
    ) {
        let (fx, fy, fw, fh) = from_rect;
        let (tx, ty, tw, th) = to_rect;
        let sy = fy + fh / 2;
        let ty_c = ty + th / 2;

        let h_line = if self.is_unicode() { '─' } else { '-' };
        let v_line = if self.is_unicode() { '│' } else { '|' };
        let arrow_left = if self.is_unicode() { '◄' } else { '<' };
        let arrow_right = if self.is_unicode() { '►' } else { '>' };

        if sy == ty_c {
            // Same row: draw a direct horizontal arrow between the boxes
            if tx > fx + fw {
                // Target to the right of source
                for x in (fx + fw)..tx.saturating_sub(1) {
                    canvas.set_char(x, sy, h_line);
                }
                canvas.set_char(tx.saturating_sub(1), sy, arrow_right);
            } else if fx > tx + tw {
                // Target to the left of source
                canvas.set_char(tx + tw, sy, arrow_left);
                for x in (tx + tw + 1)..fx {
                    canvas.set_char(x, sy, h_line);
                }
            }
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let mid = (fx + fw + tx) / 2;
                    canvas.draw_text(
                        mid.saturating_sub(lbl.chars().count() / 2),
                        sy.saturating_sub(1),
                        lbl,
                    );
                }
            }
            return;
        }

        // Exit the source on the right and run through the channel column.
        // If another state box blocks the horizontal run, detour through the
        // spacing row below the source instead.
        let arrow_down = if self.is_unicode() { '▼' } else { 'v' };
        let (up_corner, down_corner, up_left_corner, down_left_corner) = if self.is_unicode() {
            ('┘', '┐', '└', '┌')
        } else {
            ('+', '+', '+', '+')
        };

        let src_row = if Self::span_blocked(obstacles, sy, fx + fw, channel_x, &[from_rect])
            || canvas.get_char(fx + fw, sy) != ' '
        {
            fy + fh
        } else {
            sy
        };
        if src_row == sy {
            for x in (fx + fw)..channel_x {
                canvas.set_char(x, sy, h_line);
            }
        } else {
            // Exit from just below the bottom-right of the source box
            let drop_x = fx + fw.saturating_sub(2);
            canvas.set_char(drop_x, src_row, up_left_corner);
            for x in (drop_x + 1)..channel_x {
                canvas.set_char(x, src_row, h_line);
            }
        }

        // Enter the target from the right; if blocked, come in over the top
        let dst_right_blocked = Self::span_blocked(obstacles, ty_c, tx + tw, channel_x, &[to_rect])
            || canvas.get_char(tx + tw, ty_c) != ' ';
        let dst_row = if dst_right_blocked {
            ty.saturating_sub(2)
        } else {
            ty_c
        };
        if dst_right_blocked {
            let entry_x = tx + tw.saturating_sub(2);
            canvas.set_char(entry_x, ty.saturating_sub(1), arrow_down);
            canvas.set_char(entry_x, dst_row, down_left_corner);
            for x in (entry_x + 1)..channel_x {
                canvas.set_char(x, dst_row, h_line);
            }
        } else {
            let entry_x = tx + tw;
            canvas.set_char(entry_x, ty_c, arrow_left);
            for x in (entry_x + 1)..channel_x {
                canvas.set_char(x, ty_c, h_line);
            }
        }

        // Vertical run in the channel column
        let (src_corner, dst_corner) = if dst_row < src_row {
            (up_corner, down_corner)
        } else {
            (down_corner, up_corner)
        };
        canvas.set_char(channel_x, src_row, src_corner);
        let (y_min, y_max) = if dst_row < src_row {
            (dst_row, src_row)
        } else {
            (src_row, dst_row)
        };
        for y in (y_min + 1)..y_max {
            canvas.set_char(channel_x, y, v_line);
        }
        canvas.set_char(channel_x, dst_row, dst_corner);

        if let Some(lbl) = label {
            if !lbl.is_empty() {
                canvas.draw_text(channel_x + 2, (src_row + dst_row) / 2, lbl);
            }
        }
    }

    /// True if any obstacle rect (other than the excluded ones) intersects
    /// the horizontal span `x_start..x_end` at `row`
    fn span_blocked(
        obstacles: &[Rect],
        row: usize,
        x_start: usize,
        x_end: usize,
        exclude: &[Rect],
    ) -> bool {
        obstacles.iter().any(|rect| {
            let (x, y, w, h) = *rect;
            if exclude.contains(rect) {
                return false;
            }
            row >= y && row < y + h && x < x_end && x + w > x_start
        })
    }

    /// True if any obstacle rect intersects the vertical span `y_start..y_end`
    /// at `col`
    fn col_blocked(obstacles: &[Rect], col: usize, y_start: usize, y_end: usize) -> bool {
        obstacles.iter().any(|rect| {
            let (x, y, w, h) = *rect;
            col >= x && col < x + w && y < y_end && y + h > y_start
        })
    }

    /// True when the direct (straight or orthogonal) route drawn by
    /// draw_single_edge would cut through a state box
    fn direct_route_blocked(trans: &PositionedTransition, obstacles: &[Rect]) -> bool {
        let from_x = trans.from_x;
        let from_y = trans.from_y;
        let to_x = trans.to_x;
        let to_y = trans.to_y.saturating_sub(1); // arrow row above target
        if from_y >= to_y {
            return false;
        }
        if from_x == to_x {
            return Self::col_blocked(obstacles, from_x, from_y, to_y);
        }
        let mid_y = from_y + (to_y - from_y) / 2;
        let (x_min, x_max) = if to_x > from_x {
            (from_x, to_x)
        } else {
            (to_x, from_x)
        };
        Self::col_blocked(obstacles, from_x, from_y, mid_y)
            || Self::span_blocked(obstacles, mid_y, x_min, x_max + 1, &[])
            || Self::col_blocked(obstacles, to_x, mid_y + 1, to_y)
    }

    /// Draw split edges (one source to multiple targets)
    fn draw_split_edges(
        &self,
        canvas: &mut AsciiCanvas,
        from_x: usize,
        from_y: usize,
        targets: &[(usize, usize, Option<&str>)], // (to_x, to_y, label)
    ) {
        if targets.is_empty() {
            return;
        }

        let arrow_down = if self.is_unicode() { '▼' } else { 'v' };
        let v_line = if self.is_unicode() { '│' } else { '|' };
        let h_line = if self.is_unicode() { '─' } else { '-' };

        // Find the min to_y to determine junction row
        let min_to_y = targets.iter().map(|(_, y, _)| *y).min().unwrap_or(from_y);
        let junction_y = from_y + (min_to_y - from_y) / 2;

        // Find the span of target x positions
        let min_x = targets.iter().map(|(x, _, _)| *x).min().unwrap_or(from_x);
        let max_x = targets.iter().map(|(x, _, _)| *x).max().unwrap_or(from_x);

        // Draw vertical line from source down to junction
        for y in from_y..junction_y {
            canvas.set_char(from_x, y, v_line);
        }

        // Draw horizontal bar across all targets
        for x in min_x..=max_x {
            canvas.set_char(x, junction_y, h_line);
        }

        // Draw junction character where source line meets the bar
        // Use ┴ since line comes from ABOVE and goes LEFT/RIGHT (no DOWN at this point)
        let junction_char = if self.is_unicode() {
            if from_x <= min_x {
                '└' // Source at left edge
            } else if from_x >= max_x {
                '┘' // Source at right edge
            } else {
                '┴' // Source in middle - connects UP, LEFT, RIGHT
            }
        } else {
            '+'
        };
        canvas.set_char(from_x, junction_y, junction_char);

        // Draw corners and vertical lines to each target
        for (to_x, to_y, label) in targets {
            // Corner at target x on junction row
            let corner = if self.is_unicode() {
                if *to_x == min_x {
                    '┌'
                } else if *to_x == max_x {
                    '┐'
                } else {
                    '┬'
                }
            } else {
                '+'
            };
            canvas.set_char(*to_x, junction_y, corner);

            // Vertical line from junction to target
            for y in (junction_y + 1)..*to_y {
                canvas.set_char(*to_x, y, v_line);
            }
            canvas.set_char(*to_x, *to_y, arrow_down);

            // Draw label above the corner
            if let Some(lbl) = label {
                if !lbl.is_empty() {
                    let label_start = to_x.saturating_sub(lbl.chars().count() / 2);
                    canvas.draw_text(label_start, junction_y.saturating_sub(1), lbl);
                }
            }
        }
    }

    /// Draw merge edges (multiple sources to one target)
    fn draw_merge_edges(
        &self,
        canvas: &mut AsciiCanvas,
        sources: &[(usize, usize)], // (from_x, from_y)
        to_x: usize,
        to_y: usize,
    ) {
        if sources.is_empty() {
            return;
        }

        let arrow_down = if self.is_unicode() { '▼' } else { 'v' };
        let v_line = if self.is_unicode() { '│' } else { '|' };
        let h_line = if self.is_unicode() { '─' } else { '-' };

        // Find the max from_y to determine junction row
        let max_from_y = sources.iter().map(|(_, y)| *y).max().unwrap_or(0);
        let junction_y = max_from_y + (to_y - max_from_y) / 2;

        // Find the span of source x positions
        let min_x = sources.iter().map(|(x, _)| *x).min().unwrap_or(to_x);
        let max_x = sources.iter().map(|(x, _)| *x).max().unwrap_or(to_x);

        // Draw vertical lines from each source to junction row
        for (from_x, from_y) in sources {
            for y in *from_y..junction_y {
                canvas.set_char(*from_x, y, v_line);
            }
            // Corner at source x on junction row
            let corner = if self.is_unicode() {
                if *from_x == min_x {
                    '└'
                } else if *from_x == max_x {
                    '┘'
                } else {
                    '┴'
                }
            } else {
                '+'
            };
            canvas.set_char(*from_x, junction_y, corner);
        }

        // Draw horizontal bar
        for x in min_x..=max_x {
            // Don't overwrite corners
            let current = canvas
                .grid
                .get(junction_y)
                .and_then(|row| row.get(x))
                .copied();
            if current == Some(' ') || current == Some(h_line) {
                canvas.set_char(x, junction_y, h_line);
            }
        }

        // Draw junction character where target line meets the bar
        // Use ┬ since line goes DOWN from the bar
        let junction_char = if self.is_unicode() {
            if to_x <= min_x {
                '└' // Target at left edge
            } else if to_x >= max_x {
                '┘' // Target at right edge
            } else {
                '┬' // Target in middle - line goes DOWN
            }
        } else {
            '+'
        };
        canvas.set_char(to_x, junction_y, junction_char);

        // Draw vertical line from junction to target
        for y in (junction_y + 1)..to_y {
            canvas.set_char(to_x, y, v_line);
        }
        canvas.set_char(to_x, to_y, arrow_down);
    }

    /// Plan note boxes for the states present in this layout
    fn plan_notes(&self, db: &StateDatabase, layout: &StateLayoutResult) -> Vec<NotePlan> {
        db.notes()
            .iter()
            .filter_map(|note| {
                if let Some(target) = &note.target {
                    if !layout.states.iter().any(|s| &s.id == target) {
                        warn!(target = %target, "Note target not present in layout; skipping note");
                        return None;
                    }
                }
                let lines = wrap_text(&note.text, NOTE_WRAP_WIDTH);
                let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) + 4;
                let height = lines.len() + 2;
                Some(NotePlan {
                    lines,
                    width,
                    height,
                    target: note.target.clone(),
                    position: note.position,
                })
            })
            .collect()
    }

    /// Draw a note box with dashed borders
    fn draw_note_box(&self, canvas: &mut AsciiCanvas, x: usize, y: usize, plan: &NotePlan) {
        let (corner_tl, corner_tr, corner_bl, corner_br, h, v) = if self.is_unicode() {
            ('┌', '┐', '└', '┘', '┄', '┆')
        } else {
            ('+', '+', '+', '+', '.', ':')
        };
        let w = plan.width;
        canvas.set_char(x, y, corner_tl);
        canvas.set_char(x + w - 1, y, corner_tr);
        canvas.set_char(x, y + plan.height - 1, corner_bl);
        canvas.set_char(x + w - 1, y + plan.height - 1, corner_br);
        for i in 1..w - 1 {
            canvas.set_char(x + i, y, h);
            canvas.set_char(x + i, y + plan.height - 1, h);
        }
        for row in 1..plan.height - 1 {
            canvas.set_char(x, y + row, v);
            canvas.set_char(x + w - 1, y + row, v);
            // Clear the interior so notes never show through underlying art
            for col in 1..w - 1 {
                canvas.set_char(x + col, y + row, ' ');
            }
        }
        for (i, line) in plan.lines.iter().enumerate() {
            canvas.draw_text(x + 2, y + 1 + i, line);
        }
    }

    /// Draw a dashed horizontal connector, filling only empty cells that lie
    /// outside every state box
    fn draw_dashed_connector(
        &self,
        canvas: &mut AsciiCanvas,
        x_start: usize,
        x_end: usize,
        y: usize,
        obstacles: &[Rect],
    ) {
        let dash = if self.is_unicode() { '┄' } else { '.' };
        for x in x_start..x_end {
            let inside_box = obstacles
                .iter()
                .any(|&(bx, by, bw, bh)| x >= bx && x < bx + bw && y >= by && y < by + bh);
            if !inside_box && canvas.get_char(x, y) == ' ' {
                canvas.set_char(x, y, dash);
            }
        }
    }

    /// Draw the planned notes: left notes in the reserved left margin, right
    /// notes to the right of the diagram content, floating notes at the
    /// bottom
    fn draw_notes(
        &self,
        canvas: &mut AsciiCanvas,
        notes: &[NotePlan],
        rects: &HashMap<&str, Rect>,
        obstacles: &[Rect],
        left_margin: usize,
        right_base: usize,
        content_bottom: usize,
    ) {
        let mut left_bottom = 0usize;
        let mut right_bottom = 0usize;
        let mut floating_y = 0usize;
        for plan in notes {
            match (&plan.target, plan.position) {
                (Some(target), NotePosition::LeftOf) => {
                    let Some(&(tx, ty, _tw, th)) = rects.get(target.as_str()) else {
                        continue;
                    };
                    let cy = ty + th / 2;
                    let y = cy.saturating_sub(plan.height / 2).max(left_bottom);
                    let x = left_margin.saturating_sub(2 + plan.width);
                    self.draw_note_box(canvas, x, y, plan);
                    self.draw_dashed_connector(canvas, x + plan.width, tx, cy, obstacles);
                    left_bottom = y + plan.height + 1;
                }
                (Some(target), NotePosition::RightOf) => {
                    let Some(&(tx, ty, tw, th)) = rects.get(target.as_str()) else {
                        continue;
                    };
                    let cy = ty + th / 2;
                    let y = cy.saturating_sub(plan.height / 2).max(right_bottom);
                    self.draw_note_box(canvas, right_base, y, plan);
                    self.draw_dashed_connector(canvas, tx + tw, right_base, cy, obstacles);
                    right_bottom = y + plan.height + 1;
                }
                _ => {
                    // Floating note: below all diagram content
                    let y = content_bottom
                        .max(left_bottom)
                        .max(right_bottom)
                        .max(floating_y)
                        + 1;
                    self.draw_note_box(canvas, left_margin, y, plan);
                    floating_y = y + plan.height;
                }
            }
        }
    }

    /// Render the layout result
    fn render_layout(
        &self,
        layout: &StateLayoutResult,
        db: &StateDatabase,
        composite_bodies: &HashMap<String, Vec<String>>,
    ) -> String {
        if layout.states.is_empty() {
            return String::new();
        }

        // Plan notes and reserve a left margin for left-of notes by shifting
        // the whole layout right
        let notes = self.plan_notes(db, layout);
        let left_margin = notes
            .iter()
            .filter(|n| n.target.is_some() && n.position == NotePosition::LeftOf)
            .map(|n| n.width + 3)
            .max()
            .unwrap_or(0);
        let orientation = layout.orientation;
        // Horizontal layouts reserve two rows on top for self-loop arcs
        let top_margin = if orientation.is_horizontal() { 2 } else { 0 };
        let layout = &Self::shifted_layout(layout, left_margin, top_margin);

        // Rectangle lookup for edge routing
        let mut rects: HashMap<&str, Rect> = HashMap::new();
        let mut all_rects: Vec<Rect> = Vec::new();
        let mut rank_of: HashMap<&str, usize> = HashMap::new();
        for state in &layout.states {
            let rect = (state.x, state.y, state.width, state.height);
            rects.insert(&state.id, rect);
            all_rects.push(rect);
            rank_of.insert(&state.id, state.rank);
        }

        // Classify transitions: self-loops, direct forward edges (following
        // the layout direction), and side edges (back-edges/cycles plus any
        // forward edge whose direct route would cut through another state
        // box)
        let mut self_loops: Vec<&PositionedTransition> = Vec::new();
        let mut forward: Vec<&PositionedTransition> = Vec::new();
        let mut side_edges: Vec<&PositionedTransition> = Vec::new();
        for trans in &layout.transitions {
            if trans.from_id == trans.to_id {
                self_loops.push(trans);
                continue;
            }
            let rank_forward = match (
                rank_of.get(trans.from_id.as_str()),
                rank_of.get(trans.to_id.as_str()),
            ) {
                (Some(f), Some(t)) => t > f,
                _ => false,
            };
            let direct_ok = rank_forward
                && match orientation {
                    Orientation::TopBottom => {
                        trans.to_y > trans.from_y && !Self::direct_route_blocked(trans, &all_rects)
                    }
                    Orientation::BottomTop => {
                        trans.to_y < trans.from_y && !Self::up_route_blocked(trans, &all_rects)
                    }
                    Orientation::LeftRight => {
                        trans.to_x > trans.from_x
                            && !Self::h_route_blocked(
                                trans.to_x.saturating_sub(1),
                                trans,
                                &all_rects,
                            )
                    }
                    Orientation::RightLeft => {
                        trans.to_x < trans.from_x
                            && !Self::h_route_blocked(trans.to_x, trans, &all_rects)
                    }
                };
            if direct_ok {
                forward.push(trans);
            } else {
                side_edges.push(trans);
            }
        }

        // Right-side channel columns must clear both the diagram content and
        // any forward-edge label drawn beside a straight vertical edge
        // (those labels start at from_x + 2)
        let forward_label_extent = forward
            .iter()
            .filter(|t| t.from_x == t.to_x)
            .filter_map(|t| {
                t.label
                    .as_deref()
                    .filter(|l| !l.is_empty())
                    .map(|l| t.from_x + 2 + l.chars().count())
            })
            .max()
            .unwrap_or(0);
        let channel_base = layout.width.max(forward_label_extent) + 3;

        // Pre-compute channel positions, spacing them so each channel's
        // label (drawn at channel_x + 2) clears the next channel column
        let mut channel_positions: Vec<usize> = Vec::with_capacity(side_edges.len());
        let mut next_channel = channel_base;
        for trans in &side_edges {
            channel_positions.push(next_channel);
            next_channel += 3 + trans
                .label
                .as_deref()
                .map(|l| l.chars().count() + 1)
                .unwrap_or(0);
        }
        let channel_end = next_channel;

        // Calculate canvas size with extra space for arrows, labels, and
        // edge channels (right side for vertical layouts, below for
        // horizontal ones)
        let extra_height = layout.transitions.len() * 2;
        let (width, height) = if orientation.is_horizontal() {
            (layout.width + 24, layout.height + side_edges.len() * 2 + 4)
        } else {
            (channel_end + 24, layout.height + extra_height + 2)
        };

        let mut canvas = AsciiCanvas::new(width, height);

        // Draw states
        for state in &layout.states {
            match db.kind_of(&state.id) {
                StateKind::Choice => {
                    self.draw_choice(&mut canvas, state.x, state.y, state.width);
                }
                StateKind::Fork | StateKind::Join => {
                    self.draw_bar(&mut canvas, state.x, state.y, state.width);
                }
                StateKind::Composite => {
                    let body = composite_bodies
                        .get(&state.id)
                        .map(|v| v.as_slice())
                        .unwrap_or(&[]);
                    self.draw_composite(
                        &mut canvas,
                        state.x,
                        state.y,
                        state.width,
                        state.height,
                        &state.label,
                        body,
                    );
                }
                StateKind::Normal => match state.shape {
                    NodeShape::Terminal => {
                        // Use ID to determine if start or end terminal
                        let is_start = state.id == START_TERMINAL;
                        self.draw_terminal(&mut canvas, state.x, state.y, state.width, is_start);
                    }
                    _ => {
                        self.draw_state_box(
                            &mut canvas,
                            state.x,
                            state.y,
                            state.width,
                            state.height,
                            &state.label,
                        );
                    }
                },
            }
        }

        // Draw forward edges following the layout direction
        match orientation {
            Orientation::TopBottom => {
                self.draw_forward_edges_tb(&mut canvas, &forward);
            }
            Orientation::BottomTop => {
                for trans in &forward {
                    self.draw_single_edge_up(
                        &mut canvas,
                        trans.from_x,
                        trans.from_y,
                        trans.to_x,
                        trans.to_y,
                        trans.label.as_deref(),
                    );
                }
            }
            Orientation::LeftRight => {
                for trans in &forward {
                    self.draw_single_edge_h(
                        &mut canvas,
                        trans.from_x,
                        trans.from_y,
                        trans.to_x.saturating_sub(1),
                        trans.to_y,
                        trans.label.as_deref(),
                    );
                }
            }
            Orientation::RightLeft => {
                for trans in &forward {
                    self.draw_single_edge_h(
                        &mut canvas,
                        trans.from_x,
                        trans.from_y,
                        trans.to_x,
                        trans.to_y,
                        trans.label.as_deref(),
                    );
                }
            }
        }

        // Draw self-loops (on top of the box in horizontal layouts, where
        // the right side is used by outgoing edges)
        for trans in &self_loops {
            if let Some(&rect) = rects.get(trans.from_id.as_str()) {
                if orientation.is_horizontal() {
                    self.draw_self_loop_top(&mut canvas, rect, trans.label.as_deref());
                } else {
                    self.draw_self_loop(&mut canvas, rect, trans.label.as_deref());
                }
            }
        }

        // Draw side edges (cycles and blocked routes) through channels:
        // right-side columns for vertical layouts, rows below the diagram
        // for horizontal ones
        for (i, trans) in side_edges.iter().enumerate() {
            if let (Some(&from_rect), Some(&to_rect)) = (
                rects.get(trans.from_id.as_str()),
                rects.get(trans.to_id.as_str()),
            ) {
                if orientation.is_horizontal() {
                    let channel_y = layout.height + 2 + i * 2;
                    self.draw_back_edge_h(
                        &mut canvas,
                        from_rect,
                        to_rect,
                        channel_y,
                        trans.label.as_deref(),
                        &all_rects,
                    );
                } else {
                    let channel_x = channel_positions[i];
                    self.draw_back_edge(
                        &mut canvas,
                        from_rect,
                        to_rect,
                        channel_x,
                        trans.label.as_deref(),
                        &all_rects,
                    );
                }
            }
        }

        // Draw notes beside their target states (right notes go past any
        // side-edge channels so nothing collides)
        if !notes.is_empty() {
            let right_base = if side_edges.is_empty() || orientation.is_horizontal() {
                layout.width + 3
            } else {
                channel_end + 2
            };
            let content_bottom = if orientation.is_horizontal() && !side_edges.is_empty() {
                layout.height + 2 + side_edges.len() * 2
            } else {
                layout.height
            };
            self.draw_notes(
                &mut canvas,
                &notes,
                &rects,
                &all_rects,
                left_margin,
                right_base,
                content_bottom,
            );
        }

        canvas.to_string()
    }

    /// Draw TB forward edges with split (fan-out) and merge (fan-in)
    /// junctions, falling back to single orthogonal edges
    fn draw_forward_edges_tb(&self, canvas: &mut AsciiCanvas, forward: &[&PositionedTransition]) {
        // Group downward transitions by source for split detection
        let mut by_source: HashMap<String, Vec<&PositionedTransition>> = HashMap::new();
        for trans in forward {
            by_source
                .entry(trans.from_id.clone())
                .or_default()
                .push(trans);
        }

        // Group downward transitions by target for merge detection
        let mut by_target: HashMap<String, Vec<&PositionedTransition>> = HashMap::new();
        for trans in forward {
            by_target
                .entry(trans.to_id.clone())
                .or_default()
                .push(trans);
        }

        // Track which transitions we've already drawn
        let mut drawn: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();

        // Draw splits (one source to multiple targets)
        for transitions in by_source.values() {
            if transitions.len() > 1 {
                let first = transitions[0];
                let targets: Vec<(usize, usize, Option<&str>)> = transitions
                    .iter()
                    .map(|t| (t.to_x, t.to_y.saturating_sub(1), t.label.as_deref()))
                    .collect();
                self.draw_split_edges(canvas, first.from_x, first.from_y, &targets);
                for t in transitions {
                    drawn.insert((&t.from_id, &t.to_id));
                }
            }
        }

        // Draw merges (multiple sources to one target)
        for transitions in by_target.values() {
            if transitions.len() > 1 {
                // Check if any of these are already drawn (part of a split)
                let undrawn: Vec<_> = transitions
                    .iter()
                    .filter(|t| !drawn.contains(&(t.from_id.as_str(), t.to_id.as_str())))
                    .collect();
                if undrawn.len() > 1 {
                    let first = undrawn[0];
                    let sources: Vec<(usize, usize)> =
                        undrawn.iter().map(|t| (t.from_x, t.from_y)).collect();
                    self.draw_merge_edges(
                        canvas,
                        &sources,
                        first.to_x,
                        first.to_y.saturating_sub(1),
                    );
                    for t in undrawn {
                        drawn.insert((&t.from_id, &t.to_id));
                    }
                }
            }
        }

        // Draw remaining single downward edges
        for trans in forward {
            if !drawn.contains(&(trans.from_id.as_str(), trans.to_id.as_str())) {
                self.draw_single_edge(
                    canvas,
                    trans.from_x,
                    trans.from_y,
                    trans.to_x,
                    trans.to_y.saturating_sub(1),
                    trans.label.as_deref(),
                );
            }
        }
    }

    /// Return a copy of the layout with every element shifted right by `dx`
    /// and down by `dy`
    fn shifted_layout(layout: &StateLayoutResult, dx: usize, dy: usize) -> StateLayoutResult {
        let mut shifted = layout.clone();
        if dx > 0 || dy > 0 {
            for state in &mut shifted.states {
                state.x += dx;
                state.y += dy;
            }
            for trans in &mut shifted.transitions {
                trans.from_x += dx;
                trans.to_x += dx;
                trans.from_y += dy;
                trans.to_y += dy;
            }
            shifted.width += dx;
            shifted.height += dy;
        }
        shifted
    }

    /// Render a database (recursively rendering composite state bodies) to a
    /// tight canvas string
    fn render_db(&self, database: &StateDatabase) -> Result<String> {
        // Concurrent regions render side by side, separated by a dashed
        // vertical divider
        if database.has_regions() {
            let mut bodies: Vec<Vec<String>> = Vec::new();
            for region in database.regions() {
                let rendered = self.render_db(region)?;
                bodies.push(rendered.lines().map(String::from).collect());
            }
            return Ok(self.hstack_regions(&bodies));
        }

        let layout_algo = StateLayoutAlgorithm::new();

        // Recursively render composite bodies first so their size can drive
        // the parent layout
        let mut composite_bodies: HashMap<String, Vec<String>> = HashMap::new();
        let mut size_overrides: HashMap<String, (usize, usize)> = HashMap::new();
        for (id, child) in database.composites() {
            let rendered = self.render_db(child)?;
            let body: Vec<String> = if rendered.is_empty() {
                vec![]
            } else {
                rendered.lines().map(String::from).collect()
            };
            let body_width = body.iter().map(|l| l.chars().count()).max().unwrap_or(0);
            let body_height = body.len();
            let title_width = database
                .get_node(id)
                .map(|n| n.label.chars().count())
                .unwrap_or_else(|| id.chars().count());
            let width = (body_width.max(title_width) + 4).max(8);
            let height = if body.is_empty() { 3 } else { body_height + 4 };
            trace!(
                composite = %id,
                width,
                height,
                "Computed composite state size"
            );
            size_overrides.insert(id.clone(), (width, height));
            composite_bodies.insert(id.clone(), body);
        }

        let layout = layout_algo.layout_with_sizes(database, &size_overrides)?;
        Ok(self.render_layout(&layout, database, &composite_bodies))
    }

    /// Stack region renders horizontally with a dashed vertical divider
    /// between neighbouring regions
    fn hstack_regions(&self, bodies: &[Vec<String>]) -> String {
        let divider = if self.is_unicode() { '┆' } else { ':' };
        let widths: Vec<usize> = bodies
            .iter()
            .map(|b| b.iter().map(|l| l.chars().count()).max().unwrap_or(0))
            .collect();
        let height = bodies.iter().map(|b| b.len()).max().unwrap_or(0);

        let mut rows: Vec<String> = Vec::with_capacity(height);
        for row in 0..height {
            let mut line = String::new();
            for (i, body) in bodies.iter().enumerate() {
                if i > 0 {
                    line.push(' ');
                    line.push(divider);
                    line.push(' ');
                }
                let cell = body.get(row).map(String::as_str).unwrap_or("");
                line.push_str(cell);
                let pad = widths[i].saturating_sub(cell.chars().count());
                line.push_str(&" ".repeat(pad));
            }
            rows.push(line.trim_end().to_string());
        }
        rows.join("\n")
    }

    /// Render the database to ASCII
    pub fn render(&self, database: &StateDatabase) -> Result<String> {
        let render_span = span!(
            Level::INFO,
            "render_state_diagram",
            state_count = database.state_count()
        );
        let _enter = render_span.enter();

        let body = self.render_db(database)?;
        debug!(output_len = body.len(), "State diagram rendered");

        // Render frontmatter title (if any) as a centered heading
        match database.title() {
            Some(title) if !body.is_empty() => {
                let body_width = body.lines().map(|l| l.chars().count()).max().unwrap_or(0);
                let pad = body_width.saturating_sub(title.chars().count()) / 2;
                Ok(format!("{}{}\n\n{}", " ".repeat(pad), title, body))
            }
            Some(title) => Ok(title.to_string()),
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
        self.render(database)
    }

    fn name(&self) -> &'static str {
        "ascii"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn format(&self) -> &'static str {
        "ascii"
    }
}

#[cfg(test)]
mod tests {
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
        // pointing back into a box on its right side
        assert!(
            output.contains('◄'),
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

        assert!(output.contains('◄'), "Self loop missing:\n{}", output);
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
            let child = db.composite_mut("First").unwrap();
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
        assert!(row.contains('►'), "row: {row}");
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
        assert!(output.contains('◄'), "output:\n{output}");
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
    fn test_render_lr_self_loop_on_top() {
        let mut db = StateDatabase::new();
        db.set_direction("LR");
        db.add_transition(EdgeData::with_label("A", "A", EdgeType::Arrow, "retry"))
            .unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let renderer = StateRenderer::new();
        let output = renderer.render(&db).unwrap();
        assert!(output.contains("retry"), "output:\n{output}");
        assert!(output.contains('▼'), "loop arrow missing:\n{output}");
        // Loop is above the box: the retry label row is above the A row
        let lines: Vec<&str> = output.lines().collect();
        let retry_row = lines.iter().position(|l| l.contains("retry")).unwrap();
        let a_row = lines
            .iter()
            .position(|l| l.contains("│ A") || l.contains("A"))
            .unwrap();
        assert!(retry_row <= a_row, "output:\n{output}");
    }

    #[test]
    fn test_render_concurrent_regions_side_by_side() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Active")).unwrap();
        {
            let child = db.composite_mut("Active").unwrap();
            {
                let r1 = child.add_region();
                r1.add_transition(EdgeData::new("[*]", "NumLockOff"))
                    .unwrap();
            }
            let r2 = child.add_region();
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
            let child = db.composite_mut("Active").unwrap();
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
    fn test_note_text_wrapping() {
        let lines = super::wrap_text(
            "this is a fairly long note text that must wrap onto several lines",
            28,
        );
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| l.chars().count() <= 28));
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
}
