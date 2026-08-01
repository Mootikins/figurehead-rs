//! ASCII/Unicode renderer for architecture diagrams
//!
//! Draws group frames as double-line boxes with the label embedded in the
//! top border, services as single-line boxes, junctions as cross points,
//! and edges as orthogonal line runs honoring the declared attachment
//! sides, with optional arrowheads and labels.

use super::database::Side;
use super::layout::{ArchLayout, NodeKind, PlacedGroup, PlacedNode};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet, LineChars};
use anyhow::Result;
use std::collections::HashMap;
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

/// Renderer for architecture diagram layouts
pub struct ArchRenderer {
    style: CharacterSet,
}

impl ArchRenderer {
    pub fn new(style: CharacterSet) -> Self {
        Self { style }
    }

    pub fn render(&self, layout: &ArchLayout) -> Result<String> {
        let render_span = span!(
            Level::INFO,
            "architecture_render",
            nodes = layout.nodes.len(),
            groups = layout.groups.len(),
            edges = layout.edges.len()
        );
        let _enter = render_span.enter();

        let mut canvas = AsciiCanvas::new(1, 1);

        for group in &layout.groups {
            self.draw_group(&mut canvas, group);
        }
        self.draw_edges(&mut canvas, layout);
        for node in &layout.nodes {
            self.draw_node(&mut canvas, node);
        }

        debug!(
            width = canvas.width,
            height = canvas.height,
            "architecture canvas complete"
        );
        Ok(canvas.to_string())
    }

    // -- groups -------------------------------------------------------------

    fn draw_group(&self, canvas: &mut AsciiCanvas, group: &PlacedGroup) {
        let chars = BoxChars::double(self.style);
        let (x, y, w, h) = (group.x, group.y, group.width, group.height);
        if w < 2 || h < 2 {
            return;
        }
        canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
        canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
        canvas.draw_vertical_line(x, y + 1, h - 2, chars.vertical);
        canvas.draw_vertical_line(x + w - 1, y + 1, h - 2, chars.vertical);
        canvas.set_char(x, y, chars.top_left);
        canvas.set_char(x + w - 1, y, chars.top_right);
        canvas.set_char(x, y + h - 1, chars.bottom_left);
        canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);

        // Label embedded in the top border: ╔═ (cloud) API ═╗
        if !group.label.is_empty() {
            let label = format!(" {} ", group.label);
            let width = UnicodeWidthStr::width(label.as_str());
            if width + 2 <= w {
                canvas.draw_text(x + 2, y, &label);
            } else {
                canvas.draw_text(x + 1, y, &label);
            }
        }
    }

    // -- nodes --------------------------------------------------------------

    fn draw_node(&self, canvas: &mut AsciiCanvas, node: &PlacedNode) {
        match node.kind {
            NodeKind::Junction => {
                let c = if self.style.is_ascii() { '+' } else { '┼' };
                canvas.set_char(node.x, node.y, c);
            }
            NodeKind::Service => {
                let chars = BoxChars::rectangle(self.style);
                let (x, y, w, h) = (node.x, node.y, node.width, node.height);
                // Clear the interior so edges never bleed through boxes
                for row in y..y + h {
                    for col in x..x + w {
                        canvas.set_char(col, row, ' ');
                    }
                }
                canvas.draw_horizontal_line(x + 1, y, w - 2, chars.horizontal);
                canvas.draw_horizontal_line(x + 1, y + h - 1, w - 2, chars.horizontal);
                canvas.draw_vertical_line(x, y + 1, h - 2, chars.vertical);
                canvas.draw_vertical_line(x + w - 1, y + 1, h - 2, chars.vertical);
                canvas.set_char(x, y, chars.top_left);
                canvas.set_char(x + w - 1, y, chars.top_right);
                canvas.set_char(x, y + h - 1, chars.bottom_left);
                canvas.set_char(x + w - 1, y + h - 1, chars.bottom_right);
                canvas.draw_text(x + 2, y + h / 2, &node.content);
            }
        }
    }

    // -- edges --------------------------------------------------------------

    fn draw_edges(&self, canvas: &mut AsciiCanvas, layout: &ArchLayout) {
        // Spread multiple edges leaving the same node side so their
        // attachment points do not coincide
        let mut side_counts: HashMap<(usize, u8), usize> = HashMap::new();
        let mut side_index = |node: usize, side: Side| -> usize {
            let key = (node, side as u8);
            let index = *side_counts.get(&key).unwrap_or(&0);
            side_counts.insert(key, index + 1);
            index
        };

        for edge in &layout.edges {
            let lhs_offset = side_index(edge.lhs_node, edge.lhs_side);
            let rhs_offset = side_index(edge.rhs_node, edge.rhs_side);
            let p1 = attachment(
                &layout.nodes[edge.lhs_node],
                edge.lhs_side,
                lhs_offset,
                edge.lhs_frame.map(|i| &layout.groups[i]),
            );
            let p2 = attachment(
                &layout.nodes[edge.rhs_node],
                edge.rhs_side,
                rhs_offset,
                edge.rhs_frame.map(|i| &layout.groups[i]),
            );
            let path = route(p1, edge.lhs_side, p2, edge.rhs_side);
            self.draw_path(canvas, &path);
            if edge.lhs_arrow {
                self.draw_arrow(canvas, p1, edge.lhs_side);
            }
            if edge.rhs_arrow {
                self.draw_arrow(canvas, p2, edge.rhs_side);
            }
            if let Some(title) = &edge.title {
                self.draw_edge_label(canvas, &path, title);
            }
        }
    }

    fn draw_path(&self, canvas: &mut AsciiCanvas, path: &[(usize, usize)]) {
        let lines = LineChars::new(self.style);
        let corner = if self.style.is_ascii() { '+' } else { '·' };
        let cross = if self.style.is_ascii() { '+' } else { '┼' };

        for pair in path.windows(2) {
            let (x1, y1) = pair[0];
            let (x2, y2) = pair[1];
            if y1 == y2 {
                let (lo, hi) = (x1.min(x2), x1.max(x2));
                for x in lo..=hi {
                    let existing = canvas.get_char(x, y1);
                    let c = if existing == lines.vertical {
                        cross
                    } else {
                        lines.horizontal
                    };
                    canvas.set_char(x, y1, c);
                }
            } else {
                let (lo, hi) = (y1.min(y2), y1.max(y2));
                for y in lo..=hi {
                    let existing = canvas.get_char(x1, y);
                    let c = if existing == lines.horizontal {
                        cross
                    } else {
                        lines.vertical
                    };
                    canvas.set_char(x1, y, c);
                }
            }
        }
        // Mark interior bend points
        for i in 1..path.len().saturating_sub(1) {
            let (px, py) = path[i - 1];
            let (cx, cy) = path[i];
            let (nx, ny) = path[i + 1];
            let is_bend = (px == cx) != (nx == cx) || (py == cy) != (ny == cy);
            if is_bend {
                canvas.set_char(cx, cy, corner);
            }
        }
    }

    fn draw_arrow(&self, canvas: &mut AsciiCanvas, point: (usize, usize), side: Side) {
        let lines = LineChars::new(self.style);
        // Arrow points back toward the node the side belongs to
        let c = match side {
            Side::Left => lines.arrow_right,
            Side::Right => lines.arrow_left,
            Side::Top => lines.arrow_down,
            Side::Bottom => lines.arrow_up,
        };
        canvas.set_char(point.0, point.1, c);
    }

    fn draw_edge_label(&self, canvas: &mut AsciiCanvas, path: &[(usize, usize)], title: &str) {
        // Place the label near the midpoint of the longest segment
        let longest = path
            .windows(2)
            .max_by_key(|pair| {
                let (x1, y1) = pair[0];
                let (x2, y2) = pair[1];
                x1.abs_diff(x2) + y1.abs_diff(y2)
            })
            .map(|pair| (pair[0], pair[1]));
        let Some(((x1, y1), (x2, y2))) = longest else {
            return;
        };
        let (mx, my) = ((x1 + x2) / 2, (y1 + y2) / 2);
        if y1 == y2 {
            // Horizontal segment: label above the line
            canvas.draw_text_centered(mx, my.saturating_sub(1), title);
        } else {
            // Vertical segment: label to the right of the line
            canvas.draw_text(mx + 2, my, title);
        }
    }
}

// ---------------------------------------------------------------------------
// Attachment + routing (pure geometry)
// ---------------------------------------------------------------------------

/// The first point just outside a node (or its group frame) on the given
/// side. `offset` spreads parallel edges that share a side.
fn attachment(
    node: &PlacedNode,
    side: Side,
    offset: usize,
    frame: Option<&PlacedGroup>,
) -> (usize, usize) {
    let (cx, cy) = (node.cx(), node.cy());
    // Alternate +0, +1, -1, +2, ... around the side center
    let spread: isize = match offset {
        0 => 0,
        n if n % 2 == 1 => n.div_ceil(2) as isize,
        n => -((n / 2) as isize),
    };
    let clamp_add = |v: usize, d: isize| -> usize { (v as isize + d).max(0) as usize };

    let (x, y, w, h) = match frame {
        Some(f) => (f.x, f.y, f.width, f.height),
        None => (node.x, node.y, node.width, node.height),
    };
    match side {
        Side::Left => (x.saturating_sub(1), clamp_add(cy, spread)),
        Side::Right => (x + w, clamp_add(cy, spread)),
        Side::Top => (clamp_add(cx, spread), y.saturating_sub(1)),
        Side::Bottom => (clamp_add(cx, spread), y + h),
    }
}

/// Orthogonal path between two attachment points as a polyline
fn route(p1: (usize, usize), s1: Side, p2: (usize, usize), s2: Side) -> Vec<(usize, usize)> {
    let (x1, y1) = p1;
    let (x2, y2) = p2;
    match (s1.is_horizontal(), s2.is_horizontal()) {
        (true, true) => {
            if y1 == y2 {
                vec![p1, p2]
            } else {
                let xm = (x1 + x2) / 2;
                vec![p1, (xm, y1), (xm, y2), p2]
            }
        }
        (false, false) => {
            if x1 == x2 {
                vec![p1, p2]
            } else {
                let ym = (y1 + y2) / 2;
                vec![p1, (x1, ym), (x2, ym), p2]
            }
        }
        // One horizontal exit, one vertical exit: single bend
        (true, false) => vec![p1, (x2, y1), p2],
        (false, true) => vec![p1, (x1, y2), p2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(x: usize, y: usize, w: usize, h: usize) -> PlacedNode {
        PlacedNode {
            id: "n".into(),
            kind: NodeKind::Service,
            content: "n".into(),
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn test_attachment_sides() {
        let n = node(10, 5, 8, 3);
        assert_eq!(attachment(&n, Side::Left, 0, None), (9, 6));
        assert_eq!(attachment(&n, Side::Right, 0, None), (18, 6));
        assert_eq!(attachment(&n, Side::Top, 0, None), (14, 4));
        assert_eq!(attachment(&n, Side::Bottom, 0, None), (14, 8));
    }

    #[test]
    fn test_attachment_offsets_spread() {
        let n = node(10, 5, 8, 3);
        let ys: Vec<usize> = (0..3)
            .map(|i| attachment(&n, Side::Right, i, None).1)
            .collect();
        assert_eq!(ys, vec![6, 7, 5]);
    }

    #[test]
    fn test_attachment_uses_group_frame() {
        let n = node(10, 5, 8, 3);
        let frame = PlacedGroup {
            id: "g".into(),
            label: String::new(),
            x: 5,
            y: 2,
            width: 20,
            height: 10,
        };
        assert_eq!(attachment(&n, Side::Right, 0, Some(&frame)), (25, 6));
        assert_eq!(attachment(&n, Side::Bottom, 0, Some(&frame)), (14, 12));
    }

    #[test]
    fn test_route_straight_horizontal() {
        assert_eq!(
            route((2, 5), Side::Right, (10, 5), Side::Left),
            vec![(2, 5), (10, 5)]
        );
    }

    #[test]
    fn test_route_horizontal_jog() {
        let path = route((2, 3), Side::Right, (10, 7), Side::Left);
        assert_eq!(path.len(), 4);
        assert_eq!(path[0], (2, 3));
        assert_eq!(path[3], (10, 7));
    }

    #[test]
    fn test_route_mixed_single_bend() {
        assert_eq!(
            route((2, 3), Side::Right, (8, 10), Side::Top),
            vec![(2, 3), (8, 3), (8, 10)]
        );
        assert_eq!(
            route((4, 2), Side::Bottom, (12, 6), Side::Left),
            vec![(4, 2), (4, 6), (12, 6)]
        );
    }

    #[test]
    fn test_render_single_service_ascii() {
        let layout = ArchLayout {
            nodes: vec![PlacedNode {
                id: "db".into(),
                kind: NodeKind::Service,
                content: "(db) Database".into(),
                x: 0,
                y: 0,
                width: 17,
                height: 3,
            }],
            groups: vec![],
            edges: vec![],
        };
        let out = ArchRenderer::new(CharacterSet::Ascii)
            .render(&layout)
            .unwrap();
        assert!(out.contains("(db) Database"));
        assert!(out.contains('+'));
        assert!(!out.contains('┌'));
    }

    #[test]
    fn test_render_group_label_in_border() {
        let layout = ArchLayout {
            nodes: vec![PlacedNode {
                id: "s".into(),
                kind: NodeKind::Service,
                content: "s".into(),
                x: 3,
                y: 2,
                width: 5,
                height: 3,
            }],
            groups: vec![PlacedGroup {
                id: "api".into(),
                label: "(cloud) API".into(),
                x: 1,
                y: 1,
                width: 20,
                height: 6,
            }],
            edges: vec![],
        };
        let out = ArchRenderer::new(CharacterSet::Unicode)
            .render(&layout)
            .unwrap();
        assert!(out.contains("(cloud) API"));
        assert!(out.contains('╔'));
    }
}
