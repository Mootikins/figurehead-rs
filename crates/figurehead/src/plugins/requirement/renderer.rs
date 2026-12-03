//! Requirement diagram renderer
//!
//! Renders positioned requirement/element boxes and labeled relationship
//! edges to ASCII or Unicode text.

use super::layout::{PositionedNode, RequirementLayoutResult};
use crate::core::graph::{draw_routes, with_footnotes, EdgeGlyphs, Lines, Mark};
use crate::core::{text_cells, AsciiCanvas, BoxChars, CharacterSet};

/// Requirement diagram renderer
pub(crate) struct RequirementRenderer {
    charset: CharacterSet,
}

impl RequirementRenderer {
    pub fn new(charset: CharacterSet) -> Self {
        Self { charset }
    }

    /// Draw text centered within a box's content width
    fn draw_centered(canvas: &mut AsciiCanvas, x: usize, y: usize, width: usize, text: &str) {
        let text_width = text_cells(text);
        let padding = width.saturating_sub(text_width) / 2;
        canvas.draw_text(x + padding, y, text);
    }

    /// Draw a node box: tag header, name, separator, fields
    fn draw_node(&self, canvas: &mut AsciiCanvas, node: &PositionedNode) {
        let chars = BoxChars::rectangle(self.charset);
        let frame = node.rect;
        let (x, y, inner) = (frame.x, frame.y, frame.w - 2);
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

    /// Render the layout to text
    pub fn render(&self, layout: &RequirementLayoutResult) -> String {
        if layout.nodes.is_empty() {
            return String::new();
        }
        let mut canvas = AsciiCanvas::new(layout.width, layout.height);
        for node in &layout.nodes {
            self.draw_node(&mut canvas, node);
        }
        draw_routes(&mut canvas, &layout.routes, |_| EdgeGlyphs {
            lines: Lines::solid(self.charset),
            start: None,
            end: Some(Mark::arrow(self.charset)),
        });
        for (text, x, y) in &layout.texts {
            canvas.draw_text(*x, *y, text);
        }
        with_footnotes(canvas.to_string(), &layout.footnotes)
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
        let layout = RequirementLayoutAlgorithm::new().layout(db);
        RequirementRenderer::new(charset).render(&layout)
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
        // test_entity (first rank) -> test_req (below it): arrow points down
        assert!(output.contains('▼'));
    }
}
