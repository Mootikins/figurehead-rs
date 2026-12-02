//! C4 ASCII renderer
//!
//! Renders the parsed C4 tree: elements as boxes containing the label, a
//! `<<type>>` marker and the wrapped description; boundaries as captioned
//! enclosing frames; relationships as labeled orthogonal arrows routed
//! between box edges. All five C4 variants share this renderer (Dynamic
//! diagrams additionally number their relationships in statement order).

use super::database::{C4Boundary, C4Diagram, C4Element, C4Item, C4Rel, C4Type};
use super::layout::{self, Block};
use crate::core::{
    skip, text_cells, wrap_label, AsciiCanvas, BoxChars, Diagnostics, LineChars, Rect, RenderConfig,
};
use crate::plugins::class::router::{self, Dir, Pass, RectMask};
use std::collections::HashMap;
use tracing::{debug, info, span, warn, Level};

/// Maximum width for wrapped label text inside an element box
const LABEL_WRAP: usize = 22;
/// Maximum width for wrapped marker/description text inside an element box
const TEXT_WRAP: usize = 26;

/// ASCII/Unicode renderer for C4 diagrams
pub struct C4Renderer {
    config: RenderConfig,
}

impl C4Renderer {
    pub fn new(config: RenderConfig) -> Self {
        Self { config }
    }

    /// Render the diagram to a string
    pub fn render(&self, diagram: &C4Diagram, diagnostics: &mut Diagnostics) -> String {
        let render_span = span!(
            Level::INFO,
            "render_c4",
            elements = diagram.element_count(),
            rels = diagram.rels.len()
        );
        let _enter = render_span.enter();

        let element_chars = BoxChars::rectangle(self.config.style);
        let boundary_chars = BoxChars::double(self.config.style);

        let children: Vec<(Block, bool)> = diagram
            .items
            .iter()
            .map(|item| self.item_block(item, &element_chars, &boundary_chars))
            .collect();
        let root = layout::flow(children);

        let mut canvas = AsciiCanvas::new(root.width.max(1), 1);
        let y0 = if diagram.title.is_some() { 2 } else { 0 };
        for (i, line) in root.lines.iter().enumerate() {
            canvas.draw_text(0, y0 + i, line);
        }
        if let Some(title) = &diagram.title {
            let len = text_cells(title);
            let center = root.width.max(len) / 2;
            canvas.draw_text(center - len / 2, 0, title);
        }

        let rects: HashMap<&str, Rect> = root
            .rects
            .iter()
            .map(|(alias, r)| (alias.as_str(), Rect { y: r.y + y0, ..*r }))
            .collect();

        let mut element_aliases: Vec<String> = Vec::new();
        let mut boundary_aliases: Vec<String> = Vec::new();
        collect_aliases(&diagram.items, &mut element_aliases, &mut boundary_aliases);
        let elements = RectMask::new(
            element_aliases
                .iter()
                .filter_map(|alias| rects.get(alias.as_str()).copied()),
        );

        for (i, rel) in diagram.rels.iter().enumerate() {
            self.draw_rel(
                &mut canvas,
                &rects,
                &elements,
                &boundary_aliases,
                rel,
                i,
                diagram.c4_type,
                diagnostics,
            );
        }

        let output = canvas.to_string();
        info!(output_len = output.len(), "c4 rendering completed");
        output
    }

    fn item_block(
        &self,
        item: &C4Item,
        element_chars: &BoxChars,
        boundary_chars: &BoxChars,
    ) -> (Block, bool) {
        match item {
            C4Item::Element(el) => (element_block(el, element_chars), false),
            C4Item::Boundary(b) => (self.boundary_block(b, element_chars, boundary_chars), true),
        }
    }

    fn boundary_block(
        &self,
        boundary: &C4Boundary,
        element_chars: &BoxChars,
        boundary_chars: &BoxChars,
    ) -> Block {
        let children: Vec<(Block, bool)> = boundary
            .children
            .iter()
            .map(|item| self.item_block(item, element_chars, boundary_chars))
            .collect();
        let inner = layout::flow(children);
        let mut block = layout::framed(inner, &boundary.caption(), boundary_chars);
        if !boundary.alias.is_empty() {
            block.rects.push((
                boundary.alias.clone(),
                Rect::new(0, 0, block.width, block.height()),
            ));
        }
        block
    }

    // -----------------------------------------------------------------------
    // Relationship drawing
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn draw_rel(
        &self,
        canvas: &mut AsciiCanvas,
        rects: &HashMap<&str, Rect>,
        elements: &RectMask,
        boundary_aliases: &[String],
        rel: &C4Rel,
        index: usize,
        c4_type: C4Type,
        diagnostics: &mut Diagnostics,
    ) {
        let (Some(&a), Some(&b)) = (rects.get(rel.from.as_str()), rects.get(rel.to.as_str()))
        else {
            let text = format!("{} -> {}", rel.from, rel.to);
            skip!(diagnostics, None, text, "relationship endpoint not found");
            return;
        };
        if a.contains(&b) || b.contains(&a) {
            debug!(from = %rel.from, to = %rel.to, "skipping nested relationship");
            return;
        }

        // Regions the connector must not enter: every element box, plus any
        // boundary that contains neither endpoint (the line passes "behind"
        // those). Boundaries enclosing an endpoint stay open so the line can
        // reach elements inside them.
        let blocked = Blocked {
            elements,
            boundaries: boundary_aliases
                .iter()
                .filter_map(|alias| {
                    rects
                        .get(alias.as_str())
                        .filter(|r| !r.contains(&a) && !r.contains(&b))
                        .copied()
                })
                .collect(),
        };

        let chars = LineChars::new(self.config.style);
        let corner = if self.config.style.is_ascii() {
            '+'
        } else {
            '·'
        };

        let mut label = rel.display_label();
        if c4_type == C4Type::Dynamic && !label.is_empty() {
            label = format!("{}. {}", index + 1, label);
        }

        let x_lo = a.x.max(b.x);
        let x_hi = (a.right().min(b.right())).saturating_sub(1);
        let y_lo = a.y.max(b.y);
        let y_hi = (a.bottom().min(b.bottom())).saturating_sub(1);
        let x_overlap = x_lo <= x_hi;
        let y_overlap = y_lo <= y_hi;
        let vertically_separated = a.bottom() <= b.y || b.bottom() <= a.y;

        if vertically_separated {
            let (top, bottom, down) = if a.bottom() <= b.y {
                (a, b, true)
            } else {
                (b, a, false)
            };
            if x_overlap {
                let y_span = (top.bottom(), bottom.y.saturating_sub(1));
                match pick_clear_column(canvas, &blocked, &chars, x_lo, x_hi, y_span.0, y_span.1) {
                    Some(x) => {
                        self.draw_vertical_rel(
                            canvas, &blocked, x, top, bottom, down, rel, &chars, &label,
                        );
                    }
                    None => {
                        // Straight column would cut through boxes: detour
                        if !self.route_rel(canvas, &blocked, a, b, rel, &chars, corner, &label) {
                            let x = pick_free_column(
                                canvas, &blocked, &chars, x_lo, x_hi, y_span.0, y_span.1,
                            );
                            self.draw_vertical_rel(
                                canvas, &blocked, x, top, bottom, down, rel, &chars, &label,
                            );
                        }
                    }
                }
            } else if l_rel_is_clear(&blocked, a, b)
                || !self.route_rel(canvas, &blocked, a, b, rel, &chars, corner, &label)
            {
                self.draw_l_rel(canvas, &blocked, a, b, rel, &chars, corner, &label);
            }
        } else if !x_overlap && y_overlap {
            match pick_clear_row(canvas, &blocked, &chars, y_lo, y_hi, a, b) {
                Some(y) => self.draw_horizontal_rel(canvas, &blocked, y, a, b, rel, &chars, &label),
                None => {
                    if !self.route_rel(canvas, &blocked, a, b, rel, &chars, corner, &label) {
                        let y = pick_free_row(canvas, &blocked, &chars, y_lo, y_hi, a, b);
                        self.draw_horizontal_rel(canvas, &blocked, y, a, b, rel, &chars, &label);
                    }
                }
            }
        } else {
            debug!(from = %rel.from, to = %rel.to, "skipping overlapping relationship");
        }
    }

    /// Route a relationship around blocked boxes with an orthogonal
    /// detour. Returns false when no route exists (caller falls back to
    /// the straight drawing).
    #[allow(clippy::too_many_arguments)]
    fn route_rel(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        a: Rect,
        b: Rect,
        rel: &C4Rel,
        chars: &LineChars,
        corner: char,
        label: &str,
    ) -> bool {
        let starts = router::perimeter(a.x, a.y, a.w, a.h, true);
        let goals = router::perimeter(b.x, b.y, b.w, b.h, false);
        let width = canvas.width() + 6;
        let height = canvas.height() + 4;

        let is_h_char = |c: char| matches!(c, '─' | '═' | '╌' | '-' | '=');
        let is_v_char = |c: char| matches!(c, '│' | '║' | '┆' | '|' | '#');
        let passable = |x: usize, y: usize, d: Dir| -> Pass {
            if in_blocked(blocked, x, y) {
                return Pass::Blocked;
            }
            let c = canvas.get_char(x, y);
            if c == ' ' {
                // A blank cell inside caption text may be crossed
                // vertically but not drawn on (would split the text)
                if !d.is_horizontal() && splits_text(canvas, x, y) {
                    return Pass::Cross(8);
                }
                return Pass::Free;
            }
            if is_h_char(c) {
                return if d.is_horizontal() {
                    Pass::Blocked
                } else {
                    Pass::Cross(if c == '═' || c == '=' { 10 } else { 2 })
                };
            }
            if is_v_char(c) {
                return if d.is_horizontal() {
                    Pass::Cross(if c == '║' || c == '#' { 10 } else { 2 })
                } else {
                    Pass::Blocked
                };
            }
            // Caption/label text may be crossed vertically at a steep
            // price; arrowheads and corners of other connectors are hard
            // obstacles so edges never appear to merge.
            if !d.is_horizontal() && (c.is_alphanumeric() || matches!(c, '[' | ']' | ',')) {
                Pass::Cross(12)
            } else {
                Pass::Blocked
            }
        };

        let Some(path) = router::route(width, height, &starts, &goals, &passable) else {
            debug!(from = %rel.from, to = %rel.to, "no detour route found");
            return false;
        };

        // Direction from an attach cell toward the box it touches
        let toward = |cell: (usize, usize), r: Rect, fallback: Dir| {
            if cell.1 + 1 == r.y {
                Dir::Down
            } else if cell.1 == r.bottom() {
                Dir::Up
            } else if cell.0 + 1 == r.x {
                Dir::Right
            } else if cell.0 == r.right() {
                Dir::Left
            } else {
                fallback
            }
        };

        let n = path.len();
        for i in 0..n {
            let (x, y) = path[i];
            if canvas.get_char(x, y) != ' ' {
                continue; // crossing existing art: leave it intact
            }
            let first_move = if n > 1 {
                router::dir_between(path[0], path[1])
            } else {
                Dir::Down
            };
            let in_dir = if i == 0 {
                // Pretend the line comes out of the source box so the
                // first cell connects to it (corner when it turns away)
                toward(path[0], a, first_move.opposite()).opposite()
            } else {
                router::dir_between(path[i - 1], path[i])
            };
            let out_dir = if i + 1 < n {
                router::dir_between(path[i], path[i + 1])
            } else {
                in_dir
            };
            if !in_dir.is_horizontal() && splits_text(canvas, x, y) {
                continue; // pass through caption text without drawing
            }
            let c = if i == n - 1 {
                arrow_for(chars, in_dir)
            } else if i == 0 && rel.bidirectional {
                arrow_for(chars, toward(path[0], a, out_dir.opposite()))
            } else if in_dir == out_dir {
                if in_dir.is_horizontal() {
                    chars.horizontal
                } else {
                    chars.vertical
                }
            } else {
                corner
            };
            canvas.set_char(x, y, c);
        }

        self.place_label_along_path(canvas, blocked, &path, label);
        true
    }

    /// Place a label near the middle of a routed path, sliding along the
    /// path until a free spot is found.
    fn place_label_along_path(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        path: &[(usize, usize)],
        label: &str,
    ) {
        if label.is_empty() || path.is_empty() {
            return;
        }
        let n = path.len();
        let anchors = [n / 2, n / 3, 2 * n / 3, n / 4, 3 * n / 4, 0, n - 1];
        for idx in anchors {
            let (x, y) = path[idx.min(n - 1)];
            if self.try_place_label_near_point(canvas, blocked, x, y, label) {
                return;
            }
        }
        warn!(label = %label, "no room to place relationship label");
    }

    /// Straight vertical connector between a box above and a box below.
    #[allow(clippy::too_many_arguments)]
    fn draw_vertical_rel(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        x: usize,
        top: Rect,
        bottom: Rect,
        down: bool,
        rel: &C4Rel,
        chars: &LineChars,
        label: &str,
    ) {
        let y_start = top.bottom();
        let y_end = bottom.y.saturating_sub(1);
        for y in y_start..=y_end {
            set_vline_if_free(canvas, blocked, x, y, chars.vertical);
        }
        if down {
            place_arrow_on_column(canvas, chars, x, y_end, y_start, chars.arrow_down);
            if rel.bidirectional {
                place_arrow_on_column(canvas, chars, x, y_start, y_end, chars.arrow_up);
            }
        } else {
            place_arrow_on_column(canvas, chars, x, y_start, y_end, chars.arrow_up);
            if rel.bidirectional {
                place_arrow_on_column(canvas, chars, x, y_end, y_start, chars.arrow_down);
            }
        }
        self.place_label_near_vertical(canvas, blocked, x, y_start, y_end, label);
    }

    /// Straight horizontal connector between two boxes side by side.
    #[allow(clippy::too_many_arguments)]
    fn draw_horizontal_rel(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        y: usize,
        a: Rect,
        b: Rect,
        rel: &C4Rel,
        chars: &LineChars,
        label: &str,
    ) {
        let (left, right, rightward) = if a.right() <= b.x {
            (a, b, true)
        } else {
            (b, a, false)
        };
        let x_start = left.right();
        let x_end = right.x.saturating_sub(1);
        for x in x_start..=x_end {
            set_if_free(canvas, blocked, x, y, chars.horizontal);
        }
        if rightward {
            place_arrow_on_row(canvas, chars, y, x_end, x_start, chars.arrow_right);
            if rel.bidirectional {
                place_arrow_on_row(canvas, chars, y, x_start, x_end, chars.arrow_left);
            }
        } else {
            place_arrow_on_row(canvas, chars, y, x_start, x_end, chars.arrow_left);
            if rel.bidirectional {
                place_arrow_on_row(canvas, chars, y, x_end, x_start, chars.arrow_right);
            }
        }
        let mid_x = (x_start + x_end) / 2;
        self.place_label_near_point(canvas, blocked, mid_x, y, label);
    }

    /// L-shaped connector: vertical out of `a`, then horizontal into the
    /// side of `b`.
    #[allow(clippy::too_many_arguments)]
    fn draw_l_rel(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        a: Rect,
        b: Rect,
        rel: &C4Rel,
        chars: &LineChars,
        corner: char,
        label: &str,
    ) {
        let x = a.cx();
        let y = b.cy();
        let below = b.cy() > a.cy();
        let (y_start, y_exit) = if below {
            (a.bottom(), y)
        } else {
            (y, a.y.saturating_sub(1))
        };
        for yy in y_start.min(y_exit)..=y_start.max(y_exit) {
            if yy != y {
                set_vline_if_free(canvas, blocked, x, yy, chars.vertical);
            }
        }
        set_if_free(canvas, blocked, x, y, corner);

        let rightward = b.cx() > a.cx();
        let (x_from, x_to) = if rightward {
            (x + 1, b.x.saturating_sub(1))
        } else {
            (b.right(), x.saturating_sub(1))
        };
        for xx in x_from..=x_to.max(x_from) {
            if xx != x {
                set_if_free(canvas, blocked, xx, y, chars.horizontal);
            }
        }
        if rightward {
            place_arrow_on_row(canvas, chars, y, x_to, x_from, chars.arrow_right);
        } else {
            place_arrow_on_row(canvas, chars, y, x_from, x_to, chars.arrow_left);
        }
        if rel.bidirectional {
            let (back_y, limit_y, back_arrow) = if below {
                (a.bottom(), y, chars.arrow_up)
            } else {
                (a.y.saturating_sub(1), y, chars.arrow_down)
            };
            place_arrow_on_column(canvas, chars, x, back_y, limit_y, back_arrow);
        }
        self.place_label_near_point(canvas, blocked, x, y, label);
    }

    /// Try to place a label beside a vertical segment without covering
    /// existing artwork; falls back to overwriting near the middle.
    fn place_label_near_vertical(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        x: usize,
        y_start: usize,
        y_end: usize,
        label: &str,
    ) {
        if label.is_empty() {
            return;
        }
        let len = text_cells(label);
        let mid = (y_start + y_end) / 2;
        for dy in offsets(y_end.saturating_sub(y_start) + 1) {
            let y = mid as i64 + dy;
            if y < y_start as i64 || y > y_end as i64 {
                continue;
            }
            let y = y as usize;
            // Prefer right of the line, sliding outward (a long slide can
            // escape enclosing frames); then left.
            for slide in 0..40 {
                let cx = x + 2 + slide;
                if region_is_free(canvas, blocked, cx, y, len) {
                    canvas.draw_text(cx, y, label);
                    return;
                }
                if x >= len + 2 + slide {
                    let cx = x - len - 2 - slide;
                    if region_is_free(canvas, blocked, cx, y, len) {
                        canvas.draw_text(cx, y, label);
                        return;
                    }
                }
            }
        }
        // Last resort: the gap row next to the line start, only over blank
        // cells; better an omitted label than corrupted artwork.
        if (0..len).all(|i| {
            canvas.get_char(x + 2 + i, y_start) == ' ' && !in_blocked(blocked, x + 2 + i, y_start)
        }) {
            canvas.draw_text(x + 2, y_start, label);
        } else {
            warn!(label = %label, "no room to place relationship label");
        }
    }

    /// Try to place a label above/below a point; false when no free spot
    /// was found.
    fn try_place_label_near_point(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        x: usize,
        y: usize,
        label: &str,
    ) -> bool {
        let len = text_cells(label);
        let start_x = x.saturating_sub(len / 2);
        // Ring search around the point: nearby rows first, sliding the label
        // horizontally to find a fully free strip.
        for dy in offsets(8).into_iter().skip(1) {
            let cy = y as i64 + dy;
            if cy < 0 {
                continue;
            }
            let cy = cy as usize;
            for slide in 0..12i64 {
                for sx in [start_x as i64 + slide, start_x as i64 - slide] {
                    if sx < 0 {
                        continue;
                    }
                    if region_is_free(canvas, blocked, sx as usize, cy, len) {
                        canvas.draw_text(sx as usize, cy, label);
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Try to place a label above/below a point; warns when there is no
    /// room anywhere nearby.
    fn place_label_near_point(
        &self,
        canvas: &mut AsciiCanvas,
        blocked: &Blocked,
        x: usize,
        y: usize,
        label: &str,
    ) {
        if label.is_empty() {
            return;
        }
        if !self.try_place_label_near_point(canvas, blocked, x, y, label) {
            warn!(label = %label, "no room to place relationship label");
        }
    }
}

/// Arrow glyph pointing in a travel direction
fn arrow_for(chars: &LineChars, d: Dir) -> char {
    match d {
        Dir::Up => chars.arrow_up,
        Dir::Down => chars.arrow_down,
        Dir::Left => chars.arrow_left,
        Dir::Right => chars.arrow_right,
    }
}

/// Build the box for a single element: wrapped label, `<<type>>` marker and
/// wrapped description.
fn element_block(el: &C4Element, chars: &BoxChars) -> Block {
    let mut content: Vec<String> = wrap_label(&el.label, LABEL_WRAP);
    content.extend(wrap_label(&el.type_marker(), TEXT_WRAP));
    if let Some(descr) = el.descr.as_deref().filter(|d| !d.is_empty()) {
        content.push(String::new());
        content.extend(wrap_label(descr, TEXT_WRAP));
    }
    let lines = layout::boxed(&content, chars, 0);
    let mut block = Block::from_lines(lines);
    block.rects.push((
        el.alias.clone(),
        Rect::new(0, 0, block.width, block.height()),
    ));
    block
}

/// Center-out offset sequence: 0, 1, -1, 2, -2, ...
fn offsets(span: usize) -> Vec<i64> {
    let mut out = vec![0];
    for d in 1..=(span as i64) {
        out.push(d);
        out.push(-d);
    }
    out
}

/// Collect element and boundary aliases from the item tree.
fn collect_aliases(items: &[C4Item], elements: &mut Vec<String>, boundaries: &mut Vec<String>) {
    for item in items {
        match item {
            C4Item::Element(el) => elements.push(el.alias.clone()),
            C4Item::Boundary(b) => {
                if !b.alias.is_empty() {
                    boundaries.push(b.alias.clone());
                }
                collect_aliases(&b.children, elements, boundaries);
            }
        }
    }
}

/// The cells that a connector must not enter
struct Blocked<'a> {
    elements: &'a RectMask,
    boundaries: Vec<Rect>,
}

fn in_blocked(blocked: &Blocked, x: usize, y: usize) -> bool {
    blocked.elements.contains(x, y) || blocked.boundaries.iter().any(|r| r.contains_point(x, y))
}

/// Draw `c` only on cells that are blank and outside all blocked regions,
/// so connectors pass "behind" boxes instead of through them.
fn set_if_free(canvas: &mut AsciiCanvas, blocked: &Blocked, x: usize, y: usize, c: char) {
    if canvas.get_char(x, y) == ' ' && !in_blocked(blocked, x, y) {
        canvas.set_char(x, y, c);
    }
}

/// True if the cell sits between word characters (e.g. inside a boundary
/// caption) where drawing a line char would split text.
fn splits_text(canvas: &AsciiCanvas, x: usize, y: usize) -> bool {
    let left = canvas.get_char(x.saturating_sub(1), y);
    let right = canvas.get_char(x + 1, y);
    left.is_alphanumeric() || right.is_alphanumeric()
}

/// [`set_if_free`] for vertical line chars: additionally refuses to draw in
/// the middle of caption text it is crossing.
fn set_vline_if_free(canvas: &mut AsciiCanvas, blocked: &Blocked, x: usize, y: usize, c: char) {
    if canvas.get_char(x, y) == ' ' && !in_blocked(blocked, x, y) && !splits_text(canvas, x, y) {
        canvas.set_char(x, y, c);
    }
}

/// Place a vertical arrowhead at `y` if the cell is ours (line char or
/// blank); otherwise back off toward `limit_y` to the nearest such cell.
/// Overwrites `y` as a last resort so the arrow is never lost.
fn place_arrow_on_column(
    canvas: &mut AsciiCanvas,
    chars: &LineChars,
    x: usize,
    y: usize,
    limit_y: usize,
    arrow: char,
) {
    let range: Vec<usize> = if y <= limit_y {
        (y..=limit_y).collect()
    } else {
        (limit_y..=y).rev().collect()
    };
    for yy in range {
        let c = canvas.get_char(x, yy);
        if (c == ' ' && !splits_text(canvas, x, yy)) || c == chars.vertical {
            canvas.set_char(x, yy, arrow);
            return;
        }
    }
    canvas.set_char(x, y, arrow);
}

/// Horizontal counterpart of [`place_arrow_on_column`].
fn place_arrow_on_row(
    canvas: &mut AsciiCanvas,
    chars: &LineChars,
    y: usize,
    x: usize,
    limit_x: usize,
    arrow: char,
) {
    let range: Vec<usize> = if x <= limit_x {
        (x..=limit_x).collect()
    } else {
        (limit_x..=x).rev().collect()
    };
    for xx in range {
        let c = canvas.get_char(xx, y);
        if c == ' ' || c == chars.horizontal {
            canvas.set_char(xx, y, arrow);
            return;
        }
    }
    canvas.set_char(x, y, arrow);
}

/// Like [`pick_free_column`], but only returns columns whose whole span
/// stays outside every blocked box; `None` when the straight connector
/// would inevitably pass through a box and must be routed instead.
fn pick_clear_column(
    canvas: &AsciiCanvas,
    blocked: &Blocked,
    chars: &LineChars,
    x_lo: usize,
    x_hi: usize,
    y_start: usize,
    y_end: usize,
) -> Option<usize> {
    let mid = (x_lo + x_hi) / 2;
    let conflict = |x: usize, y: usize| {
        let c = canvas.get_char(x, y);
        !in_blocked(blocked, x, y)
            && (c == chars.vertical
                || c == chars.arrow_up
                || c == chars.arrow_down
                || c == chars.horizontal)
    };
    let clear = |x: usize| (y_start..=y_end.max(y_start)).all(|y| !in_blocked(blocked, x, y));
    let mut first_clear = None;
    for dx in offsets(x_hi.saturating_sub(x_lo)) {
        let x = mid as i64 + dx;
        if x < x_lo as i64 || x > x_hi as i64 {
            continue;
        }
        let x = x as usize;
        if !clear(x) {
            continue;
        }
        if first_clear.is_none() {
            first_clear = Some(x);
        }
        let ok = (y_start..=y_end.max(y_start))
            .all(|y| !conflict(x, y) && !conflict(x + 1, y) && !conflict(x.saturating_sub(1), y));
        if ok {
            return Some(x);
        }
    }
    first_clear
}

/// Row counterpart of [`pick_clear_column`] for horizontal connectors.
fn pick_clear_row(
    canvas: &AsciiCanvas,
    blocked: &Blocked,
    chars: &LineChars,
    y_lo: usize,
    y_hi: usize,
    a: Rect,
    b: Rect,
) -> Option<usize> {
    let (left, right) = if a.right() <= b.x { (a, b) } else { (b, a) };
    let x_start = left.right();
    let x_end = right.x.saturating_sub(1);
    let mid = (y_lo + y_hi) / 2;
    let conflict = |x: usize, y: usize| {
        let c = canvas.get_char(x, y);
        !in_blocked(blocked, x, y)
            && (c == chars.horizontal
                || c == chars.arrow_left
                || c == chars.arrow_right
                || c == chars.vertical)
    };
    let clear = |y: usize| (x_start..=x_end.max(x_start)).all(|x| !in_blocked(blocked, x, y));
    let mut first_clear = None;
    for dy in offsets(y_hi.saturating_sub(y_lo)) {
        let y = mid as i64 + dy;
        if y < y_lo as i64 || y > y_hi as i64 {
            continue;
        }
        let y = y as usize;
        if !clear(y) {
            continue;
        }
        if first_clear.is_none() {
            first_clear = Some(y);
        }
        let ok = (x_start..=x_end.max(x_start))
            .all(|x| !conflict(x, y) && !conflict(x, y + 1) && !conflict(x, y.saturating_sub(1)));
        if ok {
            return Some(y);
        }
    }
    first_clear
}

/// True when the L-shaped connector between `a` and `b` stays outside all
/// blocked boxes.
fn l_rel_is_clear(blocked: &Blocked, a: Rect, b: Rect) -> bool {
    let x = a.cx();
    let y = b.cy();
    let below = b.cy() > a.cy();
    let (y_start, y_exit) = if below {
        (a.bottom(), y)
    } else {
        (y, a.y.saturating_sub(1))
    };
    let v_ok = (y_start.min(y_exit)..=y_start.max(y_exit)).all(|yy| !in_blocked(blocked, x, yy));
    let rightward = b.cx() > a.cx();
    let (x_from, x_to) = if rightward {
        (x + 1, b.x.saturating_sub(1))
    } else {
        (b.right(), x.saturating_sub(1))
    };
    let h_ok = (x_from..=x_to.max(x_from)).all(|xx| !in_blocked(blocked, xx, y));
    v_ok && h_ok
}

/// Choose a column for a vertical connector within `[x_lo, x_hi]`,
/// preferring (center-out) columns not already used by another connector.
fn pick_free_column(
    canvas: &AsciiCanvas,
    blocked: &Blocked,
    chars: &LineChars,
    x_lo: usize,
    x_hi: usize,
    y_start: usize,
    y_end: usize,
) -> usize {
    let mid = (x_lo + x_hi) / 2;
    // Cells inside blocked regions are skipped when drawing, so only
    // connector chars outside blocked regions count as conflicts.
    let conflict = |x: usize, y: usize| {
        let c = canvas.get_char(x, y);
        !in_blocked(blocked, x, y)
            && (c == chars.vertical
                || c == chars.arrow_up
                || c == chars.arrow_down
                || c == chars.horizontal)
    };
    for dx in offsets(x_hi.saturating_sub(x_lo)) {
        let x = mid as i64 + dx;
        if x < x_lo as i64 || x > x_hi as i64 {
            continue;
        }
        let x = x as usize;
        // Also check neighbor columns so parallel connectors keep a gap.
        let ok = (y_start..=y_end.max(y_start))
            .all(|y| !conflict(x, y) && !conflict(x + 1, y) && !conflict(x.saturating_sub(1), y));
        if ok {
            return x;
        }
    }
    mid
}

/// Row counterpart of [`pick_free_column`] for horizontal connectors.
fn pick_free_row(
    canvas: &AsciiCanvas,
    blocked: &Blocked,
    chars: &LineChars,
    y_lo: usize,
    y_hi: usize,
    a: Rect,
    b: Rect,
) -> usize {
    let (left, right) = if a.right() <= b.x { (a, b) } else { (b, a) };
    let x_start = left.right();
    let x_end = right.x.saturating_sub(1);
    let mid = (y_lo + y_hi) / 2;
    let conflict = |x: usize, y: usize| {
        let c = canvas.get_char(x, y);
        !in_blocked(blocked, x, y)
            && (c == chars.horizontal
                || c == chars.arrow_left
                || c == chars.arrow_right
                || c == chars.vertical)
    };
    for dy in offsets(y_hi.saturating_sub(y_lo)) {
        let y = mid as i64 + dy;
        if y < y_lo as i64 || y > y_hi as i64 {
            continue;
        }
        let y = y as usize;
        let ok = (x_start..=x_end.max(x_start))
            .all(|x| !conflict(x, y) && !conflict(x, y + 1) && !conflict(x, y.saturating_sub(1)));
        if ok {
            return y;
        }
    }
    mid
}

/// True if the label region (with one cell of margin each side) is blank
/// and outside all blocked regions.
fn region_is_free(canvas: &AsciiCanvas, blocked: &Blocked, x: usize, y: usize, len: usize) -> bool {
    (0..len + 2).all(|i| {
        let cx = (x + i).saturating_sub(1);
        canvas.get_char(cx, y) == ' ' && !in_blocked(blocked, cx, y)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::CharacterSet;
    use crate::plugins::c4::database::{ElementClass, ElementVariant};

    fn person(alias: &str, label: &str, descr: Option<&str>) -> C4Element {
        C4Element {
            alias: alias.into(),
            label: label.into(),
            techn: None,
            descr: descr.map(str::to_string),
            class: ElementClass::Person,
            variant: ElementVariant::Plain,
            external: false,
        }
    }

    #[test]
    fn element_block_contains_label_marker_descr() {
        let chars = BoxChars::rectangle(CharacterSet::Ascii);
        let block = element_block(&person("a", "Customer", Some("A bank customer")), &chars);
        let text = block.lines.join("\n");
        assert!(text.contains("Customer"));
        assert!(text.contains("<<person>>"));
        assert!(text.contains("A bank customer"));
        assert!(text.starts_with('+'));
    }

    #[test]
    fn render_simple_context_ascii() {
        let diagram = C4Diagram {
            title: Some("Ctx".into()),
            items: vec![
                C4Item::Element(person("a", "Alice", None)),
                C4Item::Element(person("b", "Bob", None)),
            ],
            rels: vec![C4Rel {
                from: "a".into(),
                to: "b".into(),
                label: "Uses".into(),
                techn: None,
                bidirectional: false,
            }],
            ..Default::default()
        };
        let out = C4Renderer::new(RenderConfig {
            style: CharacterSet::Ascii,
            ..Default::default()
        })
        .render(&diagram, &mut Diagnostics::default());
        assert!(out.contains("Alice"));
        assert!(out.contains("Bob"));
        assert!(out.contains("Ctx"));
        assert!(out.contains('>'), "horizontal arrow expected:\n{}", out);
        assert!(out.contains("Uses"));
        assert!(out.is_ascii(), "ascii only:\n{}", out);
    }

    #[test]
    fn render_unicode_uses_box_drawing() {
        let diagram = C4Diagram {
            items: vec![C4Item::Element(person("a", "Alice", None))],
            ..Default::default()
        };
        let out =
            C4Renderer::new(RenderConfig::default()).render(&diagram, &mut Diagnostics::default());
        assert!(out.contains('┌'));
        assert!(out.contains('│'));
    }

    #[test]
    fn boundary_frame_has_caption() {
        let diagram = C4Diagram {
            items: vec![C4Item::Boundary(C4Boundary {
                alias: "b0".into(),
                label: "Bank".into(),
                boundary_type: None,
                kind: super::super::database::BoundaryKind::Enterprise,
                children: vec![C4Item::Element(person("a", "Alice", None))],
            })],
            ..Default::default()
        };
        let out =
            C4Renderer::new(RenderConfig::default()).render(&diagram, &mut Diagnostics::default());
        assert!(out.contains("Bank [enterprise]"), "caption in:\n{}", out);
        assert!(out.contains('╔'));
    }

    #[test]
    fn dynamic_rels_are_numbered() {
        let diagram = C4Diagram {
            c4_type: C4Type::Dynamic,
            items: vec![
                C4Item::Element(person("a", "Alice", None)),
                C4Item::Element(person("b", "Bob", None)),
            ],
            rels: vec![C4Rel {
                from: "a".into(),
                to: "b".into(),
                label: "calls".into(),
                techn: None,
                bidirectional: false,
            }],
            ..Default::default()
        };
        let out = C4Renderer::new(RenderConfig {
            style: CharacterSet::Ascii,
            ..Default::default()
        })
        .render(&diagram, &mut Diagnostics::default());
        assert!(out.contains("1. calls"), "numbered label in:\n{}", out);
    }

    #[test]
    fn missing_endpoint_does_not_panic() {
        let diagram = C4Diagram {
            items: vec![C4Item::Element(person("a", "Alice", None))],
            rels: vec![C4Rel {
                from: "a".into(),
                to: "ghost".into(),
                label: "x".into(),
                techn: None,
                bidirectional: false,
            }],
            ..Default::default()
        };
        let out =
            C4Renderer::new(RenderConfig::default()).render(&diagram, &mut Diagnostics::default());
        assert!(out.contains("Alice"));
    }
}
