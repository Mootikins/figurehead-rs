//! Class diagram renderer
//!
//! Renders class diagrams to ASCII art (Unicode or plain ASCII character sets).

use anyhow::Result;
use unicode_width::UnicodeWidthStr;

use super::database::{ClassDatabase, HeadKind, LineStyle};
use super::layout::{
    ClassLayoutAlgorithm, ClassLayoutResult, PositionedClass, PositionedNamespace, PositionedNote,
    PositionedRelationship,
};
use super::router::{self, Dir, Pass};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet};

/// Obstacle rectangle: (x, y, width, height)
type Rect = (usize, usize, usize, usize);

fn rect_contains(r: &Rect, x: usize, y: usize) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn in_obstacle(obstacles: &[Rect], x: usize, y: usize) -> bool {
    obstacles.iter().any(|r| rect_contains(r, x, y))
}

/// Direction an arrowhead points (toward the class it touches)
#[derive(Debug, Clone, Copy)]
enum HeadDirection {
    Left,
    Right,
    Up,
    Down,
}

/// Class diagram renderer
pub struct ClassRenderer {
    charset: CharacterSet,
}

impl ClassRenderer {
    pub fn new() -> Self {
        Self {
            charset: CharacterSet::Unicode,
        }
    }

    /// Create a renderer using the given character set (ascii or unicode)
    pub fn with_charset(charset: CharacterSet) -> Self {
        Self { charset }
    }

    fn is_unicode(&self) -> bool {
        matches!(self.charset, CharacterSet::Unicode)
    }

    fn solid_h(&self) -> char {
        if self.is_unicode() {
            '─'
        } else {
            '-'
        }
    }

    fn dashed_h(&self) -> char {
        if self.is_unicode() {
            '╌'
        } else {
            '.'
        }
    }

    fn solid_v(&self) -> char {
        if self.is_unicode() {
            '│'
        } else {
            '|'
        }
    }

    fn dashed_v(&self) -> char {
        if self.is_unicode() {
            '┆'
        } else {
            ':'
        }
    }

    fn line_char(&self, line: LineStyle, horizontal: bool) -> char {
        match (line, horizontal) {
            (LineStyle::Solid, true) => self.solid_h(),
            (LineStyle::Dashed, true) => self.dashed_h(),
            (LineStyle::Solid, false) => self.solid_v(),
            (LineStyle::Dashed, false) => self.dashed_v(),
        }
    }

    /// Arrowhead glyph for a head kind pointing in a direction
    fn head_char(&self, kind: HeadKind, dir: HeadDirection) -> Option<char> {
        let unicode = self.is_unicode();
        match kind {
            HeadKind::None => None,
            HeadKind::Arrow => Some(match dir {
                HeadDirection::Left => '<',
                HeadDirection::Right => '>',
                HeadDirection::Up => '^',
                HeadDirection::Down => 'v',
            }),
            HeadKind::Triangle => Some(if unicode {
                match dir {
                    HeadDirection::Left => '◁',
                    HeadDirection::Right => '▷',
                    HeadDirection::Up => '△',
                    HeadDirection::Down => '▽',
                }
            } else {
                match dir {
                    HeadDirection::Left => '<',
                    HeadDirection::Right => '>',
                    HeadDirection::Up => '^',
                    HeadDirection::Down => 'v',
                }
            }),
            HeadKind::FilledDiamond => Some(if unicode { '◆' } else { '*' }),
            HeadKind::OpenDiamond => Some(if unicode { '◇' } else { 'o' }),
            HeadKind::Lollipop => Some(if unicode { '○' } else { 'O' }),
        }
    }

    /// Draw text centered within a given width
    fn draw_text_in_box(
        &self,
        canvas: &mut AsciiCanvas,
        x: usize,
        y: usize,
        width: usize,
        text: &str,
    ) {
        let text_width = UnicodeWidthStr::width(text);
        let padding = (width.saturating_sub(text_width)) / 2;
        canvas.draw_text(x + padding, y, text);
    }

    /// Draw a class box on the canvas
    fn draw_class(&self, canvas: &mut AsciiCanvas, class: &PositionedClass) {
        let x = class.x;
        let y = class.y;
        let w = class.width;

        let chars = BoxChars::rectangle(self.charset);

        let mut cy = y;

        // Top border
        canvas.set_char(x, cy, chars.top_left);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, cy, chars.top_right);
        cy += 1;

        // Annotation (centered above the class name)
        if let Some(annotation) = &class.annotation {
            let text = if self.is_unicode() {
                format!("«{}»", annotation)
            } else {
                format!("<<{}>>", annotation)
            };
            canvas.set_char(x, cy, chars.vertical);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
            self.draw_text_in_box(canvas, x + 1, cy, w - 2, &text);
            canvas.set_char(x + w - 1, cy, chars.vertical);
            cy += 1;
        }

        // Class name (centered)
        canvas.set_char(x, cy, chars.vertical);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
        self.draw_text_in_box(canvas, x + 1, cy, w - 2, &class.display_name);
        canvas.set_char(x + w - 1, cy, chars.vertical);
        cy += 1;

        // Attributes section
        if !class.attributes.is_empty() {
            canvas.set_char(x, cy, chars.t_right);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
            canvas.set_char(x + w - 1, cy, chars.t_left);
            cy += 1;

            for attr in &class.attributes {
                canvas.set_char(x, cy, chars.vertical);
                canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
                canvas.draw_text(x + 2, cy, attr);
                canvas.set_char(x + w - 1, cy, chars.vertical);
                cy += 1;
            }
        }

        // Methods section
        if !class.methods.is_empty() {
            canvas.set_char(x, cy, chars.t_right);
            canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
            canvas.set_char(x + w - 1, cy, chars.t_left);
            cy += 1;

            for method in &class.methods {
                canvas.set_char(x, cy, chars.vertical);
                canvas.draw_horizontal_line(x + 1, cy, w - 2, ' ');
                canvas.draw_text(x + 2, cy, method);
                canvas.set_char(x + w - 1, cy, chars.vertical);
                cy += 1;
            }
        }

        // Bottom border
        canvas.set_char(x, cy, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, cy, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, cy, chars.bottom_right);
    }

    /// Draw a namespace enclosure frame (double-line box with title)
    fn draw_namespace(&self, canvas: &mut AsciiCanvas, ns: &PositionedNamespace) {
        let chars = BoxChars::double(self.charset);
        let x = ns.x;
        let y = ns.y;
        let w = ns.width;
        let h = ns.height;

        // Borders
        canvas.set_char(x, y, chars.top_left);
        canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y, chars.top_right);
        for row in y + 1..y + h - 1 {
            canvas.set_char(x, row, chars.vertical);
            canvas.set_char(x + w - 1, row, chars.vertical);
        }
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);

        // Title on the top border
        let title = format!(" {} ", ns.name);
        canvas.draw_text(x + 2, y, &title);
    }

    /// Draw a note box with an optional dashed connector to its class
    fn draw_note(&self, canvas: &mut AsciiCanvas, note: &PositionedNote) {
        let chars = BoxChars::rectangle(self.charset);
        let x = note.x;
        let y = note.y;
        let w = note.width;
        let h = note.height;

        canvas.set_char(x, y, chars.top_left);
        canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y, chars.top_right);
        for (i, line) in note.lines.iter().enumerate() {
            let row = y + 1 + i;
            canvas.set_char(x, row, chars.vertical);
            canvas.draw_horizontal_line(x + 1, row, w - 2, ' ');
            canvas.draw_text(x + 2, row, line);
            canvas.set_char(x + w - 1, row, chars.vertical);
        }
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);
    }

    fn draw_note_connector(&self, canvas: &mut AsciiCanvas, note: &PositionedNote) {
        if let Some((x, top, bottom)) = note.connector {
            for row in top..bottom {
                canvas.set_char(x, row, self.dashed_v());
            }
        }
    }

    /// Draw relationship line (without arrow heads)
    fn draw_relationship_line(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let is_horizontal = rel.from_y == rel.to_y;
        let line_char = self.line_char(rel.kind.line, is_horizontal);

        if is_horizontal {
            let y = rel.from_y;
            let (left_x, right_x) = if rel.from_x < rel.to_x {
                (rel.from_x, rel.to_x)
            } else {
                (rel.to_x, rel.from_x)
            };

            for x in left_x..right_x {
                canvas.set_char(x, y, line_char);
            }
        } else {
            let x = rel.from_x;
            let (top_y, bottom_y) = if rel.from_y < rel.to_y {
                (rel.from_y, rel.to_y)
            } else {
                (rel.to_y, rel.from_y)
            };

            for y in top_y..bottom_y {
                canvas.set_char(x, y, line_char);
            }
        }
    }

    /// Draw arrow heads on both ends as dictated by the relationship kind
    fn draw_relationship_heads(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let is_horizontal = rel.from_y == rel.to_y;

        if is_horizontal {
            let y = rel.from_y;
            let from_is_left = rel.from_x < rel.to_x;
            let (left_x, right_x) = if from_is_left {
                (rel.from_x, rel.to_x)
            } else {
                (rel.to_x, rel.from_x)
            };
            let (left_head, right_head) = if from_is_left {
                (rel.kind.from_head, rel.kind.to_head)
            } else {
                (rel.kind.to_head, rel.kind.from_head)
            };

            if let Some(c) = self.head_char(left_head, HeadDirection::Left) {
                canvas.set_char(left_x, y, c);
            }
            if let Some(c) = self.head_char(right_head, HeadDirection::Right) {
                canvas.set_char(right_x.saturating_sub(1), y, c);
            }
        } else {
            let x = rel.from_x;
            let from_is_top = rel.from_y < rel.to_y;
            let (top_y, bottom_y) = if from_is_top {
                (rel.from_y, rel.to_y)
            } else {
                (rel.to_y, rel.from_y)
            };
            let (top_head, bottom_head) = if from_is_top {
                (rel.kind.from_head, rel.kind.to_head)
            } else {
                (rel.kind.to_head, rel.kind.from_head)
            };

            if let Some(c) = self.head_char(top_head, HeadDirection::Up) {
                canvas.set_char(x, top_y, c);
            }
            if let Some(c) = self.head_char(bottom_head, HeadDirection::Down) {
                canvas.set_char(x, bottom_y.saturating_sub(1), c);
            }
        }
    }

    /// Draw cardinality labels near the line endpoints
    fn draw_relationship_cardinalities(
        &self,
        canvas: &mut AsciiCanvas,
        rel: &PositionedRelationship,
    ) {
        if rel.from_cardinality.is_none() && rel.to_cardinality.is_none() {
            return;
        }
        let is_horizontal = rel.from_y == rel.to_y;

        if is_horizontal {
            let y = rel.from_y;
            let from_is_left = rel.from_x < rel.to_x;
            let (left_x, right_x) = if from_is_left {
                (rel.from_x, rel.to_x)
            } else {
                (rel.to_x, rel.from_x)
            };
            let (left_card, right_card) = if from_is_left {
                (&rel.from_cardinality, &rel.to_cardinality)
            } else {
                (&rel.to_cardinality, &rel.from_cardinality)
            };

            if let Some(card) = left_card {
                canvas.draw_text(left_x + 1, y, card);
            }
            if let Some(card) = right_card {
                let len = card.chars().count();
                let start = right_x.saturating_sub(1 + len);
                canvas.draw_text(start, y, card);
            }
        } else {
            let x = rel.from_x;
            let from_is_top = rel.from_y < rel.to_y;
            let (top_y, bottom_y) = if from_is_top {
                (rel.from_y, rel.to_y)
            } else {
                (rel.to_y, rel.from_y)
            };
            let (top_card, bottom_card) = if from_is_top {
                (&rel.from_cardinality, &rel.to_cardinality)
            } else {
                (&rel.to_cardinality, &rel.from_cardinality)
            };

            if let Some(card) = top_card {
                canvas.draw_text(x + 2, top_y, card);
            }
            if let Some(card) = bottom_card {
                canvas.draw_text(x + 2, bottom_y.saturating_sub(1), card);
            }
        }
    }

    /// Draw relationship label (drawn last so it's on top)
    fn draw_relationship_label(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        if let Some(ref label) = rel.label {
            let is_horizontal = rel.from_y == rel.to_y;

            if is_horizontal {
                let y = rel.from_y;
                let (left_x, right_x) = if rel.from_x < rel.to_x {
                    (rel.from_x, rel.to_x)
                } else {
                    (rel.to_x, rel.from_x)
                };
                let mid_x = (left_x + right_x) / 2;
                let label_start = mid_x.saturating_sub(label.chars().count() / 2);
                canvas.draw_text(label_start, y.saturating_sub(1), label);
            } else {
                // Vertical edge: draw the label beside the line at its midpoint
                let x = rel.from_x;
                let (top_y, bottom_y) = if rel.from_y < rel.to_y {
                    (rel.from_y, rel.to_y)
                } else {
                    (rel.to_y, rel.from_y)
                };
                let mid_y = (top_y + bottom_y) / 2;
                canvas.draw_text(x + 2, mid_y, label);
            }
        }
    }

    /// Map a travel direction onto the arrowhead direction pointing that way
    fn head_dir(d: Dir) -> HeadDirection {
        match d {
            Dir::Up => HeadDirection::Up,
            Dir::Down => HeadDirection::Down,
            Dir::Left => HeadDirection::Left,
            Dir::Right => HeadDirection::Right,
        }
    }

    /// Corner glyph for a turn entered traveling `in_dir` and left traveling
    /// `out_dir`
    fn corner_char(&self, in_dir: Dir, out_dir: Dir) -> char {
        if !self.is_unicode() {
            return '+';
        }
        match (in_dir, out_dir) {
            (Dir::Right, Dir::Down) | (Dir::Up, Dir::Left) => '┐',
            (Dir::Left, Dir::Down) | (Dir::Up, Dir::Right) => '┌',
            (Dir::Right, Dir::Up) | (Dir::Down, Dir::Left) => '┘',
            (Dir::Left, Dir::Up) | (Dir::Down, Dir::Right) => '└',
            _ => self.solid_h(),
        }
    }

    /// True when the straight from→to segment computed by the layout does
    /// not cut through any class or note box and actually lands on the
    /// target box.
    fn straight_is_clear(
        &self,
        rel: &PositionedRelationship,
        layout: &ClassLayoutResult,
        obstacles: &[Rect],
    ) -> bool {
        // Self-relationships keep the legacy rendering
        if rel.from_class == rel.to_class {
            return true;
        }
        if rel.from_y == rel.to_y {
            // Horizontal: check the drawn open range between the boxes
            let y = rel.from_y;
            let (lo, hi) = (rel.from_x.min(rel.to_x), rel.from_x.max(rel.to_x));
            !(lo..hi).any(|x| in_obstacle(obstacles, x, y))
        } else {
            // Vertical: the shared column must lie strictly inside both
            // boxes and cross no other box on the way
            let x = rel.from_x;
            let inside =
                |c: &PositionedClass| c.width >= 3 && x >= c.x + 1 && x <= c.x + c.width - 2;
            let (Some(from), Some(to)) = (
                layout.classes.iter().find(|c| c.name == rel.from_class),
                layout.classes.iter().find(|c| c.name == rel.to_class),
            ) else {
                return true;
            };
            if !inside(from) || !inside(to) {
                return false;
            }
            let (lo, hi) = (rel.from_y.min(rel.to_y), rel.from_y.max(rel.to_y));
            !(lo..hi).any(|y| in_obstacle(obstacles, x, y))
        }
    }

    /// Route a relationship around obstacles; `None` when no path exists
    fn route_relationship(
        &self,
        canvas: &AsciiCanvas,
        rel: &PositionedRelationship,
        layout: &ClassLayoutResult,
        obstacles: &[Rect],
    ) -> Option<Vec<(usize, usize)>> {
        let from = layout.classes.iter().find(|c| c.name == rel.from_class)?;
        let to = layout.classes.iter().find(|c| c.name == rel.to_class)?;
        let starts = router::perimeter(from.x, from.y, from.width, from.height, true);
        let goals = router::perimeter(to.x, to.y, to.width, to.height, false);
        let width = (layout.width + 8).max(canvas.width + 2);
        let height = (layout.height + 8).max(canvas.height + 2);

        let passable = |x: usize, y: usize, d: Dir| -> Pass {
            if in_obstacle(obstacles, x, y) {
                return Pass::Blocked;
            }
            match canvas.get_char(x, y) {
                ' ' => Pass::Free,
                // Plain edge lines: crossable perpendicular
                '─' | '╌' | '-' | '.' => {
                    if d.is_horizontal() {
                        Pass::Blocked
                    } else {
                        Pass::Cross(2)
                    }
                }
                '│' | '┆' | '|' | ':' => {
                    if d.is_horizontal() {
                        Pass::Cross(2)
                    } else {
                        Pass::Blocked
                    }
                }
                // Namespace frame borders: crossable but expensive
                '═' | '=' => {
                    if d.is_horizontal() {
                        Pass::Blocked
                    } else {
                        Pass::Cross(10)
                    }
                }
                '║' | '#' => {
                    if d.is_horizontal() {
                        Pass::Cross(10)
                    } else {
                        Pass::Blocked
                    }
                }
                // Namespace captions sit on the top border: allow a
                // vertical crossing so boxed classes stay reachable
                c if !d.is_horizontal() && c.is_alphanumeric() => Pass::Cross(12),
                _ => Pass::Blocked,
            }
        };

        router::route(width, height, &starts, &goals, &passable)
    }

    /// Direction from an attach cell toward the box it touches; falls back
    /// to `fallback` when the cell is not directly adjacent
    fn dir_toward_box(cell: (usize, usize), class: &PositionedClass, fallback: Dir) -> Dir {
        let (x, y) = cell;
        if y + 1 == class.y {
            Dir::Down
        } else if y == class.y + class.height {
            Dir::Up
        } else if x + 1 == class.x {
            Dir::Right
        } else if x == class.x + class.width {
            Dir::Left
        } else {
            fallback
        }
    }

    /// Draw a routed relationship path with corners, crossings and heads
    fn draw_routed_relationship(
        &self,
        canvas: &mut AsciiCanvas,
        rel: &PositionedRelationship,
        path: &[(usize, usize)],
        layout: &ClassLayoutResult,
    ) {
        let n = path.len();
        if n == 0 {
            return;
        }
        let from_box = layout.classes.iter().find(|c| c.name == rel.from_class);
        let to_box = layout.classes.iter().find(|c| c.name == rel.to_class);
        let h_char = self.line_char(rel.kind.line, true);
        let v_char = self.line_char(rel.kind.line, false);
        let cross = if self.is_unicode() { '┼' } else { '+' };

        for i in 0..n {
            let (x, y) = path[i];
            let first_move = if n > 1 {
                router::dir_between(path[0], path[1])
            } else {
                Dir::Down
            };
            // At the endpoints, pretend the line comes out of / goes into
            // the attached box so the end cells connect visually.
            let in_dir = if i == 0 {
                from_box
                    .map(|b| Self::dir_toward_box((x, y), b, first_move.opposite()).opposite())
                    .unwrap_or(first_move)
            } else {
                router::dir_between(path[i - 1], path[i])
            };
            let out_dir = if i + 1 < n {
                router::dir_between(path[i], path[i + 1])
            } else {
                let last_move = in_dir;
                to_box
                    .map(|b| Self::dir_toward_box((x, y), b, last_move))
                    .unwrap_or(last_move)
            };

            // Heads point back into the from box / forward into the to box
            if i == 0 {
                let dir = in_dir.opposite();
                if let Some(c) = self.head_char(rel.kind.from_head, Self::head_dir(dir)) {
                    canvas.set_char(x, y, c);
                    continue;
                }
            }
            if i == n - 1 {
                if let Some(c) = self.head_char(rel.kind.to_head, Self::head_dir(out_dir)) {
                    canvas.set_char(x, y, c);
                    continue;
                }
            }

            let existing = canvas.get_char(x, y);
            if existing != ' ' {
                // Crossing another edge: mark it; leave frames untouched
                if matches!(existing, '─' | '│' | '╌' | '┆' | '-' | '|' | '.' | ':') {
                    canvas.set_char(x, y, cross);
                }
                continue;
            }

            let c = if in_dir == out_dir {
                if in_dir.is_horizontal() {
                    h_char
                } else {
                    v_char
                }
            } else {
                self.corner_char(in_dir, out_dir)
            };
            canvas.set_char(x, y, c);
        }
    }

    /// Cardinalities and label for a routed relationship
    fn draw_routed_extras(
        &self,
        canvas: &mut AsciiCanvas,
        rel: &PositionedRelationship,
        path: &[(usize, usize)],
    ) {
        let n = path.len();
        if n == 0 {
            return;
        }
        let seg_dir = |i: usize| {
            if n < 2 {
                Dir::Down
            } else if i == 0 {
                router::dir_between(path[0], path[1])
            } else {
                router::dir_between(path[i - 1], path[i])
            }
        };

        if let Some(card) = &rel.from_cardinality {
            let (x, y) = path[0];
            if seg_dir(0).is_horizontal() {
                canvas.draw_text(x.min(x + 1), y.saturating_sub(1), card);
            } else {
                canvas.draw_text(x + 2, y, card);
            }
        }
        if let Some(card) = &rel.to_cardinality {
            let (x, y) = path[n - 1];
            if seg_dir(n - 1).is_horizontal() {
                canvas.draw_text(x, y.saturating_sub(1), card);
            } else {
                canvas.draw_text(x + 2, y, card);
            }
        }
        if let Some(label) = &rel.label {
            let mid = n / 2;
            let (x, y) = path[mid];
            if seg_dir(mid).is_horizontal() {
                let start = x.saturating_sub(label.chars().count() / 2);
                canvas.draw_text(start, y.saturating_sub(1), label);
            } else {
                canvas.draw_text(x + 2, y, label);
            }
        }
    }

    /// Render the layout to ASCII art
    pub fn render(&self, layout: &ClassLayoutResult) -> Result<String> {
        if layout.classes.is_empty() && layout.notes.is_empty() {
            return Ok(String::new());
        }

        // Add extra space for relationship lines
        let extra_height = if layout.relationships.is_empty() {
            0
        } else {
            2
        };
        let mut canvas = AsciiCanvas::new(layout.width + 1, layout.height + extra_height + 1);

        // Namespace frames behind everything else
        for ns in &layout.namespaces {
            self.draw_namespace(&mut canvas, ns);
        }

        // Box rectangles the relationship lines must not cut through
        let obstacles: Vec<Rect> = layout
            .classes
            .iter()
            .map(|c| (c.x, c.y, c.width, c.height))
            .chain(layout.notes.iter().map(|n| (n.x, n.y, n.width, n.height)))
            .collect();

        let needs_route: Vec<bool> = layout
            .relationships
            .iter()
            .map(|rel| !self.straight_is_clear(rel, layout, &obstacles))
            .collect();

        // Straight relationship lines first, then their arrow heads
        for (rel, routed) in layout.relationships.iter().zip(&needs_route) {
            if !routed {
                self.draw_relationship_line(&mut canvas, rel);
            }
        }
        for (rel, routed) in layout.relationships.iter().zip(&needs_route) {
            if !routed {
                self.draw_relationship_heads(&mut canvas, rel);
            }
        }

        // Blocked relationships detour around occupied cells; when no
        // route exists fall back to the straight line
        let mut routed_paths: Vec<Option<Vec<(usize, usize)>>> =
            vec![None; layout.relationships.len()];
        for (i, rel) in layout.relationships.iter().enumerate() {
            if !needs_route[i] {
                continue;
            }
            match self.route_relationship(&canvas, rel, layout, &obstacles) {
                Some(path) => {
                    self.draw_routed_relationship(&mut canvas, rel, &path, layout);
                    routed_paths[i] = Some(path);
                }
                None => {
                    self.draw_relationship_line(&mut canvas, rel);
                    self.draw_relationship_heads(&mut canvas, rel);
                }
            }
        }

        // Note connectors (before boxes so boxes overwrite crossings)
        for note in &layout.notes {
            self.draw_note_connector(&mut canvas, note);
        }

        // Class boxes on top
        for class in &layout.classes {
            self.draw_class(&mut canvas, class);
        }

        // Note boxes
        for note in &layout.notes {
            self.draw_note(&mut canvas, note);
        }

        // Cardinalities and labels last (visible on top)
        for (i, rel) in layout.relationships.iter().enumerate() {
            match &routed_paths[i] {
                Some(path) => self.draw_routed_extras(&mut canvas, rel, path),
                None => {
                    self.draw_relationship_cardinalities(&mut canvas, rel);
                    self.draw_relationship_label(&mut canvas, rel);
                }
            }
        }

        Ok(canvas.to_string())
    }

    /// Convenience method to render directly from database
    pub fn render_database(&self, database: &ClassDatabase) -> Result<String> {
        let layout = ClassLayoutAlgorithm::new();
        let result = layout.layout(database)?;
        self.render(&result)
    }
}

impl Default for ClassRenderer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{
        Class, Classifier, Member, Note, Relationship, RelationshipKind, Visibility,
    };
    use super::*;

    #[test]
    fn test_render_empty() {
        let db = ClassDatabase::new();
        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();
        assert_eq!(result, "");
    }

    #[test]
    fn test_render_simple_class() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains("┌"));
        assert!(result.contains("└"));
    }

    #[test]
    fn test_render_ascii_charset() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();

        let renderer = ClassRenderer::with_charset(CharacterSet::Ascii);
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains('+'));
        assert!(!result.contains('┌'));
    }

    #[test]
    fn test_render_class_with_attributes() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("Person");
        class.add_attribute(
            Member::attribute("name")
                .with_visibility(Visibility::Public)
                .with_type("string"),
        );
        class.add_attribute(
            Member::attribute("age")
                .with_visibility(Visibility::Private)
                .with_type("int"),
        );
        db.add_class(class).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Person"));
        assert!(result.contains("+name: string"));
        assert!(result.contains("-age: int"));
        // Has separator
        assert!(result.contains("├"));
    }

    #[test]
    fn test_render_class_with_methods() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("Animal");
        class.add_attribute(Member::attribute("name").with_visibility(Visibility::Public));
        class.add_method(
            Member::method("eat")
                .with_visibility(Visibility::Public)
                .with_params(""),
        );
        class.add_method(
            Member::method("digest")
                .with_visibility(Visibility::Protected)
                .with_params("")
                .with_classifier(Classifier::Abstract),
        );
        db.add_class(class).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("+eat()"));
        assert!(result.contains("#digest()*"));
    }

    #[test]
    fn test_render_annotation() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Shape").with_annotation("interface"))
            .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("«interface»"));
        assert!(result.contains("Shape"));
        // Annotation line appears above the class name
        let annotation_line = result
            .lines()
            .position(|l| l.contains("«interface»"))
            .unwrap();
        let name_line = result.lines().position(|l| l.contains("Shape")).unwrap();
        assert!(annotation_line < name_line);
    }

    #[test]
    fn test_render_class_label() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal").with_label("Animal with a label"))
            .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal with a label"));
    }

    #[test]
    fn test_render_multiple_classes() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();
        db.add_class(Class::new("Dog")).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains("Dog"));
    }

    #[test]
    fn test_box_structure() {
        let mut db = ClassDatabase::new();
        let mut class = Class::new("X");
        class.add_attribute(Member::attribute("a"));
        class.add_method(Member::method("m").with_params(""));
        db.add_class(class).unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Should have top border, name, separator, attr, separator, method, bottom border
        let lines: Vec<_> = result.lines().collect();
        assert!(lines.len() >= 7);
        assert!(lines[0].starts_with('┌'));
        assert!(lines[lines.len() - 1].starts_with('└'));
    }

    // =========================================================================
    // Relationship rendering tests
    // =========================================================================

    #[test]
    fn test_render_inheritance() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Animal")).unwrap();
        db.add_class(Class::new("Dog")).unwrap();
        db.add_relationship(Relationship::new(
            "Animal",
            "Dog",
            RelationshipKind::INHERITANCE,
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("Animal"));
        assert!(result.contains("Dog"));
        // Inheritance triangle points at Animal (the from/parent side, on the left)
        assert!(result.contains("│◁"));
    }

    #[test]
    fn test_render_composition() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Person")).unwrap();
        db.add_class(Class::new("Heart")).unwrap();
        db.add_relationship(Relationship::new(
            "Person",
            "Heart",
            RelationshipKind::COMPOSITION,
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Filled diamond at the Person (from) side
        assert!(result.contains('◆'));
    }

    #[test]
    fn test_render_association_arrow_at_target() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Order")).unwrap();
        db.add_relationship(Relationship::new(
            "Customer",
            "Order",
            RelationshipKind::ASSOCIATION,
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Arrow points at Order (the to side, on the right)
        assert!(result.contains(">│"));
    }

    #[test]
    fn test_render_two_way() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_relationship(Relationship::new(
            "A",
            "B",
            RelationshipKind::new(HeadKind::Triangle, HeadKind::Triangle, LineStyle::Solid),
        ))
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains('◁'));
        assert!(result.contains('▷'));
    }

    #[test]
    fn test_render_relationship_with_label() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Order")).unwrap();
        db.add_relationship(
            Relationship::new("Customer", "Order", RelationshipKind::ASSOCIATION)
                .with_label("places"),
        )
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("places"));
    }

    #[test]
    fn test_render_cardinalities() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Customer")).unwrap();
        db.add_class(Class::new("Ticket")).unwrap();
        db.add_relationship(
            Relationship::new("Customer", "Ticket", RelationshipKind::ASSOCIATION)
                .with_from_cardinality("1")
                .with_to_cardinality("*"),
        )
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        // Both cardinalities on the line row
        let line = result.lines().find(|l| l.contains('>')).unwrap();
        assert!(line.contains('1'));
        assert!(line.contains('*'));
    }

    #[test]
    fn test_render_vertical_label() {
        let mut db = ClassDatabase::new();
        // Force different rows (4 classes, 3 per row)
        db.add_class(Class::new("A")).unwrap();
        db.add_class(Class::new("B")).unwrap();
        db.add_class(Class::new("C")).unwrap();
        db.add_class(Class::new("D")).unwrap();
        db.add_relationship(
            Relationship::new("A", "D", RelationshipKind::ASSOCIATION).with_label("owns"),
        )
        .unwrap();

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("owns"));
    }

    #[test]
    fn test_render_note() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Duck")).unwrap();
        db.add_note(Note {
            lines: vec!["can fly".to_string(), "can swim".to_string()],
            for_class: Some("Duck".to_string()),
        });

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("can fly"));
        assert!(result.contains("can swim"));
        // Dashed connector to the class
        assert!(result.contains('┆'));
    }

    #[test]
    fn test_render_namespace_frame() {
        let mut db = ClassDatabase::new();
        db.add_class(Class::new("Triangle")).unwrap();
        db.add_class_to_namespace("BaseShapes", "Triangle");

        let renderer = ClassRenderer::new();
        let result = renderer.render_database(&db).unwrap();

        assert!(result.contains("BaseShapes"));
        assert!(result.contains('╔'));
        assert!(result.contains('╚'));
        assert!(result.contains("Triangle"));
    }
}
