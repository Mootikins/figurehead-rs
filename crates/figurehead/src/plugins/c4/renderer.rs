//! C4 ASCII renderer
//!
//! Renders the parsed C4 tree: elements as boxes containing the label, a
//! `<<type>>` marker and the wrapped description; boundaries as captioned
//! enclosing frames; relationships as labeled arrows that the graph core
//! routes between the boxes of the row flow. All five C4 variants share
//! this renderer (Dynamic diagrams additionally number their
//! relationships in statement order).

use super::database::{C4Boundary, C4Diagram, C4Element, C4Item, C4Type};
use super::layout::{self, Block};
use crate::core::graph::{
    self, draw_routes, with_footnotes, EdgeGlyphs, End, GroupBox, GroupFlow, GroupId, Item, Lines,
    Mark, MarkKind, Marks, NodeId, Sides, Size, StyleClass,
};
use crate::core::{
    skip, text_cells, wrap_label, AsciiCanvas, BoxChars, Diagnostics, Direction, Rect, RenderConfig,
};
use tracing::{debug, info, span, Level};

/// Maximum width for wrapped label text inside an element box
const LABEL_WRAP: usize = 22;
/// Maximum width for wrapped marker/description text inside an element box
const TEXT_WRAP: usize = 26;

/// ASCII/Unicode renderer for C4 diagrams
pub struct C4Renderer {
    config: RenderConfig,
    gaps: layout::Gaps,
}

impl C4Renderer {
    pub fn new(config: RenderConfig) -> Self {
        Self {
            config,
            gaps: layout::Gaps::plain(),
        }
    }

    /// Render the diagram to a string
    pub fn render(&self, diagram: &C4Diagram, diagnostics: &mut Diagnostics) -> String {
        // A gap between two blocks holds the longest label of the
        // relationships between them; a gap between two rows holds a run of
        // a line with a label row on each side.
        let labels: Vec<(String, String, usize)> = diagram
            .rels
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let number = if diagram.c4_type == C4Type::Dynamic {
                    2 + (i + 1).to_string().len()
                } else {
                    0
                };
                (
                    r.from.clone(),
                    r.to.clone(),
                    text_cells(&r.display_label()) + number,
                )
            })
            .collect();
        let plain = layout::Gaps::plain();
        let renderer = Self {
            config: self.config,
            gaps: layout::Gaps {
                across: if self.config.compact || self.config.max_width.is_some() {
                    2
                } else {
                    plain.across
                },
                down: if labels.is_empty() {
                    if self.config.compact {
                        1
                    } else {
                        plain.down
                    }
                } else if self.config.compact {
                    3
                } else {
                    4
                },
                // Room for a line between two nested borders
                pad: if labels.is_empty() { plain.pad } else { 2 },
                labels,
                max_width: self.config.max_width,
                ..plain
            },
        };
        renderer.render_with_gaps(diagram, diagnostics)
    }

    fn render_with_gaps(&self, diagram: &C4Diagram, diagnostics: &mut Diagnostics) -> String {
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
        let root = layout::flow(children, &self.gaps);
        let y0 = if diagram.title.is_some() { 2 } else { 0 };
        let rect_of = |alias: &str| {
            root.rects
                .iter()
                .find(|(a, _)| a == alias)
                .map(|(_, r)| Rect { y: r.y + y0, ..*r })
        };

        // The boxes of the row flow: the elements (and the title) are the
        // nodes of the core, the aliased boundaries are its groups.
        let mut elements: Vec<String> = Vec::new();
        let mut boundaries: Vec<(String, usize)> = Vec::new();
        collect(&diagram.items, &mut elements, &mut boundaries);
        let mut node_rects: Vec<Rect> = elements.iter().filter_map(|a| rect_of(a)).collect();
        let elements: Vec<String> = elements
            .into_iter()
            .filter(|a| rect_of(a).is_some())
            .collect();
        let boundaries: Vec<(String, usize, Rect)> = boundaries
            .into_iter()
            .filter_map(|(a, len)| Some((a.clone(), len, rect_of(&a)?)))
            .collect();
        let title = diagram.title.as_ref().map(|title| {
            let len = text_cells(title);
            let center = root.width.max(len) / 2;
            (title, Rect::new(center - len / 2, 0, len, 1))
        });
        if let Some((_, r)) = title {
            node_rects.push(r);
        }
        // The innermost boundary that holds a rectangle
        let holder = |r: &Rect| {
            boundaries
                .iter()
                .enumerate()
                .filter(|(_, (_, _, b))| b != r && b.contains(r))
                .min_by_key(|(_, (_, _, b))| b.w * b.h)
                .map(|(g, _)| GroupId(g))
        };
        let end_of = |alias: &str| {
            elements
                .iter()
                .position(|a| a == alias)
                .map(|v| End::Node(NodeId(v)))
                .or_else(|| {
                    boundaries
                        .iter()
                        .position(|(a, _, _)| a == alias)
                        .map(|g| End::Group(GroupId(g)))
                })
        };
        let rect_of_end = |end: End| match end {
            End::Node(v) => node_rects[v.0],
            End::Group(g) => boundaries[g.0].2,
        };

        let mut edges = Vec::new();
        let mut texts = Vec::new();
        let mut names = Vec::new();
        for (i, rel) in diagram.rels.iter().enumerate() {
            let (Some(from), Some(to)) = (end_of(&rel.from), end_of(&rel.to)) else {
                let text = format!("{} -> {}", rel.from, rel.to);
                skip!(diagnostics, None, text, "relationship endpoint not found");
                continue;
            };
            let (a, b) = (rect_of_end(from), rect_of_end(to));
            if a.contains(&b) || b.contains(&a) {
                debug!(from = %rel.from, to = %rel.to, "skipping nested relationship");
                continue;
            }
            let mut label = rel.display_label();
            if diagram.c4_type == C4Type::Dynamic && !label.is_empty() {
                label = format!("{}. {}", i + 1, label);
            }
            let label = Some(label).filter(|l| !l.is_empty());
            edges.push(graph::Edge {
                from,
                to,
                labels: graph::EdgeLabels {
                    middle: label.as_deref().map(graph::padded_size),
                    ..graph::EdgeLabels::default()
                },
                style: StyleClass(0),
                marks: Marks {
                    start: rel.bidirectional.then_some(MarkKind(0)),
                    end: Some(MarkKind(0)),
                },
                visible: true,
                alone: true,
            });
            texts.push(graph::EdgeLabels {
                middle: label,
                ..graph::EdgeLabels::default()
            });
            names.push(format!("{} to {}", rel.from, rel.to));
        }

        let graph = graph::Graph {
            direction: Direction::TopDown,
            nodes: node_rects
                .iter()
                .map(|r| {
                    let size = Size::new(r.w, r.h);
                    graph::Node {
                        size,
                        group: holder(r),
                        ports: Sides::off_corners(size),
                        beside: None,
                    }
                })
                .collect(),
            groups: boundaries
                .iter()
                .map(|(_, len, r)| graph::Group {
                    parent: holder(r),
                    title: Size::new(len + 2, 1),
                    flow: GroupFlow::Shared,
                })
                .collect(),
            edges,
            spacing: graph::Spacing {
                node_gap: self.gaps.across,
                rank_gap: self.gaps.down,
                padding: 1,
            },
        };
        let groups = boundaries
            .iter()
            .map(|(_, len, r)| GroupBox {
                rect: *r,
                title: Rect::new(r.x + 2, r.y, len + 2, 1),
                dividers: Vec::new(),
            })
            .collect();
        let size = Size::new(root.width.max(1), root.height() + y0);
        let (out, (dx, dy)) = graph::layout_placed(&graph, node_rects.clone(), groups, size);
        graph::debug_assert_sound(&graph, &out);

        let mut canvas = AsciiCanvas::new(out.size.w.max(1), out.size.h.max(1));
        for (i, line) in root.lines.iter().enumerate() {
            canvas.draw_text(dx, dy + y0 + i, line);
        }
        if let Some((title, r)) = title {
            canvas.draw_text(r.x + dx, r.y + dy, title);
        }
        let style = self.config.style;
        draw_routes(&mut canvas, &out.edges, |e| EdgeGlyphs {
            lines: Lines::solid(style),
            start: graph.edges[e].marks.start.map(|_| Mark::arrow(style)),
            end: Some(Mark::arrow(style)),
        });
        let item_name = |item| match item {
            Item::Edge(e) => names[e.0].clone(),
            Item::Node(n) => elements
                .get(n.0)
                .cloned()
                .unwrap_or_else(|| "the title".into()),
            Item::Group(g) => boundaries[g.0].0.clone(),
        };
        let placed = graph::label_texts(&out, &texts, 1, item_name);
        for (text, x, y) in placed.texts.iter().flatten() {
            canvas.draw_text(*x, *y, text);
        }
        let problems = graph::problems(&out, &placed, item_name);
        diagnostics.layout(problems);

        let output = with_footnotes(canvas.to_string(), &placed.footnotes);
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
        let inner = layout::flow(children, &self.gaps);
        let mut block = layout::framed(inner, &boundary.caption(), boundary_chars, self.gaps.pad);
        if !boundary.alias.is_empty() {
            block.rects.push((
                boundary.alias.clone(),
                Rect::new(0, 0, block.width, block.height()),
            ));
        }
        block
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

/// Collect the element aliases, and the aliases and caption widths of the
/// boundaries, from the item tree
fn collect(items: &[C4Item], elements: &mut Vec<String>, boundaries: &mut Vec<(String, usize)>) {
    for item in items {
        match item {
            C4Item::Element(el) => elements.push(el.alias.clone()),
            C4Item::Boundary(b) => {
                if !b.alias.is_empty() {
                    boundaries.push((b.alias.clone(), text_cells(&b.caption())));
                }
                collect(&b.children, elements, boundaries);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::CharacterSet;
    use crate::plugins::c4::database::{C4Rel, ElementClass, ElementVariant};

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
