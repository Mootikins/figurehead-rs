//! Requirement diagram renderer
//!
//! Renders positioned requirement/element boxes and labeled relationship
//! edges to ASCII or Unicode text.

use anyhow::Result;
use unicode_width::UnicodeWidthStr;

use super::layout::{
    ArrowDirection, CornerKind, PositionedNode, PositionedRelationship, RequirementLayoutResult,
};
use crate::core::{AsciiCanvas, BoxChars, CharacterSet, LineChars, Rect};

/// Requirement diagram renderer
pub struct RequirementRenderer {
    charset: CharacterSet,
}

impl RequirementRenderer {
    pub fn new(charset: CharacterSet) -> Self {
        Self { charset }
    }

    /// Draw text centered within a box's content width
    fn draw_centered(canvas: &mut AsciiCanvas, x: usize, y: usize, width: usize, text: &str) {
        let text_width = UnicodeWidthStr::width(text);
        let padding = width.saturating_sub(text_width) / 2;
        canvas.draw_text(x + padding, y, text);
    }

    /// Draw a node box: tag header, name, separator, fields
    fn draw_node(&self, canvas: &mut AsciiCanvas, node: &PositionedNode) {
        let chars = BoxChars::rectangle(self.charset);
        let frame = Rect::new(node.x, node.y, node.width, node.height);
        let (x, y, inner) = (node.x, node.y, node.width - 2);
        canvas.clear_inside(frame);
        Self::draw_centered(canvas, x + 1, y + 1, inner, &node.type_tag);
        Self::draw_centered(canvas, x + 1, y + 2, inner, &node.name);
        for (i, field) in node.fields.iter().enumerate() {
            canvas.draw_text(x + 2, y + 4 + i, field);
        }

        // The border covers text that is too wide for the box
        canvas.draw_frame(frame, &chars);
        if !node.fields.is_empty() {
            canvas.draw_divider(frame, y + 3, &chars);
        }
    }

    /// Corner character for the current charset
    fn corner_char(&self, kind: CornerKind) -> char {
        let chars = BoxChars::rectangle(self.charset);
        match kind {
            CornerKind::TopLeft => chars.top_left,
            CornerKind::TopRight => chars.top_right,
            CornerKind::BottomLeft => chars.bottom_left,
            CornerKind::BottomRight => chars.bottom_right,
        }
    }

    /// Draw one relationship's line segments and corners
    fn draw_edge_lines(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let lines = LineChars::new(self.charset);

        for seg in &rel.segments {
            if seg.y1 == seg.y2 {
                for x in seg.x1..=seg.x2 {
                    canvas.set_char(x, seg.y1, lines.horizontal);
                }
            } else {
                for y in seg.y1..=seg.y2 {
                    canvas.set_char(seg.x1, y, lines.vertical);
                }
            }
        }

        for &(x, y, kind) in &rel.corners {
            canvas.set_char(x, y, self.corner_char(kind));
        }
    }

    /// Draw one relationship's arrow head (after all lines, so crossing
    /// edges cannot erase it)
    fn draw_arrow(&self, canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let lines = LineChars::new(self.charset);
        let arrow_char = match rel.arrow_direction {
            ArrowDirection::Up => lines.arrow_up,
            ArrowDirection::Down => lines.arrow_down,
            ArrowDirection::Left => lines.arrow_left,
            ArrowDirection::Right => lines.arrow_right,
        };
        canvas.set_char(rel.arrow.0, rel.arrow.1, arrow_char);
    }

    /// Draw a relationship label (drawn last so it stays visible)
    fn draw_label(canvas: &mut AsciiCanvas, rel: &PositionedRelationship) {
        let text = if rel.label_on_line {
            format!(" {} ", rel.label)
        } else {
            rel.label.clone()
        };
        let width = UnicodeWidthStr::width(text.as_str());
        let start_x = rel.label_center.0.saturating_sub(width / 2);
        canvas.draw_text(start_x, rel.label_center.1, &text);
    }

    /// Render the layout to text
    pub fn render(&self, layout: &RequirementLayoutResult) -> Result<String> {
        if layout.nodes.is_empty() {
            return Ok(String::new());
        }

        let mut canvas = AsciiCanvas::new(layout.width + 1, layout.height + 1);

        for rel in &layout.relationships {
            self.draw_edge_lines(&mut canvas, rel);
        }

        for rel in &layout.relationships {
            self.draw_arrow(&mut canvas, rel);
        }

        for node in &layout.nodes {
            self.draw_node(&mut canvas, node);
        }

        for rel in &layout.relationships {
            Self::draw_label(&mut canvas, rel);
        }

        Ok(canvas.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::super::database::{
        Element, Relationship, RelationshipKind, Requirement, RequirementDatabase, RequirementKind,
        RiskLevel, VerifyMethod,
    };
    use super::super::layout::RequirementLayoutAlgorithm;
    use super::*;

    fn render(db: &RequirementDatabase, charset: CharacterSet) -> String {
        let layout = RequirementLayoutAlgorithm::new().layout(db).unwrap();
        RequirementRenderer::new(charset).render(&layout).unwrap()
    }

    fn sample_db() -> RequirementDatabase {
        let mut db = RequirementDatabase::new();
        let mut r = Requirement::new("test_req", RequirementKind::Requirement);
        r.req_id = Some("1".to_string());
        r.text = Some("the test text.".to_string());
        r.risk = Some(RiskLevel::High);
        r.verify_method = Some(VerifyMethod::Test);
        db.add_requirement(r);
        let mut e = Element::new("test_entity");
        e.element_type = Some("simulation".to_string());
        db.add_element(e);
        db.add_relationship(Relationship {
            source: "test_entity".to_string(),
            target: "test_req".to_string(),
            kind: RelationshipKind::Satisfies,
        });
        db
    }

    #[test]
    fn test_render_empty() {
        let db = RequirementDatabase::new();
        assert_eq!(render(&db, CharacterSet::Unicode), "");
    }

    #[test]
    fn test_render_unicode_boxes_and_label() {
        let output = render(&sample_db(), CharacterSet::Unicode);
        assert!(output.contains("<<requirement>>"));
        assert!(output.contains("<<element>>"));
        assert!(output.contains("test_req"));
        assert!(output.contains("test_entity"));
        assert!(output.contains("id: 1"));
        assert!(output.contains("text: the test text."));
        assert!(output.contains("risk: high"));
        assert!(output.contains("verifyMethod: test"));
        assert!(output.contains("type: simulation"));
        assert!(output.contains("satisfies"));
        assert!(output.contains('┌'));
        assert!(output.contains('├'));
    }

    #[test]
    fn test_render_ascii_mode_has_no_unicode() {
        let output = render(&sample_db(), CharacterSet::Ascii);
        assert!(output.contains("satisfies"));
        assert!(
            output.is_ascii(),
            "ascii output contains non-ascii: {output}"
        );
        assert!(output.contains('+'));
        assert!(output.contains('-'));
    }

    #[test]
    fn test_render_arrow_direction() {
        let output = render(&sample_db(), CharacterSet::Unicode);
        // test_entity (right box) -> test_req (left box): arrow points left
        assert!(output.contains('◀'));
    }
}
