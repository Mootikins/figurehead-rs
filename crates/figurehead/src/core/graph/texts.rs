//! The texts of the labels of a layout: where each text goes, the list of
//! footnotes, and the reason for each label without room. Each plugin
//! with edge labels uses it, so the footnote rules are in one place.

use super::{EdgeId, EdgeLabels, Item, Layout, Place, Rule, Size, Violation};
use crate::core::text_cells;

/// The label texts of a layout, ready to draw
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LabelTexts {
    /// For each edge: each text to draw and the cell of its first
    /// character. A footnote marker `[n]` stands in place of its label.
    pub texts: Vec<Vec<(String, usize, usize)>>,
    /// The lines `[n] text`, for the list below the drawing
    pub footnotes: Vec<String>,
    /// Each label without room, in the order of the edges
    pub problems: Vec<LabelProblem>,
}

/// A label without room. The plugin writes the warning text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LabelProblem {
    pub edge: EdgeId,
    /// The text of the label
    pub text: String,
    /// `Some(n)`: the label is footnote `[n]` below the drawing. `None`:
    /// the label stands beside its line and covers other lines.
    pub note: Option<usize>,
}

/// Place the texts of the labels. `texts` holds the texts of the labels
/// of each edge (the layout got their sizes). `pad` is the number of cells
/// before the text in its rectangle (a plugin can pad a label with a
/// space). A footnote marker fills its rectangle, without padding.
pub(crate) fn label_texts(
    layout: &Layout,
    texts: &[EdgeLabels<String>],
    pad: usize,
    name: impl Fn(Item) -> String,
) -> LabelTexts {
    let text_at = |e: usize, place: Place| texts.get(e).and_then(|t| text_at_ref(t, place));
    let mut footnotes: Vec<(usize, String)> = Vec::new();
    let mut problems = Vec::new();
    for f in &layout.fallbacks {
        let text = text_at(f.edge.0, f.place).cloned().unwrap_or_default();
        // A footnote without a marker in the drawing names its edge.
        let marked = layout.edges[f.edge.0]
            .as_ref()
            .is_some_and(|r| r.labels.places()[f.place as usize].is_some());
        match (f.note, marked) {
            (Some(n), true) => footnotes.push((n, format!("[{n}] {text}"))),
            (Some(n), false) => {
                footnotes.push((n, format!("[{n}] {}: {text}", name(Item::Edge(f.edge)))));
            }
            (None, _) => {}
        }
        if !f.failure {
            continue;
        }
        problems.push(LabelProblem {
            edge: f.edge,
            text,
            note: f.note,
        });
    }
    let note = |e: usize, place: Place| {
        layout
            .fallbacks
            .iter()
            .find(|f| f.edge.0 == e && f.place == place)
            .and_then(|f| f.note)
    };
    let places = [Place::Start, Place::Middle, Place::End];
    let texts = layout
        .edges
        .iter()
        .enumerate()
        .map(|(e, route)| {
            let Some(route) = route else {
                return Vec::new();
            };
            places
                .iter()
                .zip(route.labels.places())
                .filter_map(|(&place, rect)| {
                    let rect = rect?;
                    match note(e, place) {
                        Some(n) => Some((format!("[{n}]"), rect.x, rect.y)),
                        None => Some((text_at(e, place)?.clone(), rect.x + pad, rect.y)),
                    }
                })
                .collect()
        })
        .collect();
    // The parts of a layout with `Own` groups count their footnotes in
    // the order of the work list, not of the edges: the list goes by number.
    footnotes.sort_by_key(|f| f.0);
    LabelTexts {
        texts,
        footnotes: footnotes.into_iter().map(|f| f.1).collect(),
        problems,
    }
}

fn text_at_ref(labels: &EdgeLabels<String>, place: Place) -> Option<&String> {
    match place {
        Place::Start => labels.start.as_ref(),
        Place::Middle => labels.middle.as_ref(),
        Place::End => labels.end.as_ref(),
    }
}

/// The size of a label, one row for each line, with one space at each
/// side of its widest line. The spaces keep two labels in one row apart;
/// `label_texts` with `pad` 1 puts the text after the first space.
pub(crate) fn padded_size(text: &str) -> Size {
    let lines = text.split('\n');
    let w = lines.clone().map(text_cells).max().unwrap_or(0);
    Size::new(w + 2, lines.count())
}

/// The drawing with the list of footnotes below it
pub(crate) fn with_footnotes(mut drawing: String, footnotes: &[String]) -> String {
    for note in footnotes {
        drawing.push('\n');
        drawing.push_str(note);
    }
    drawing
}

/// The violations that `problems` reports: a label violation has its
/// fallback, and a line that leaves its group has its path violation.
fn reported(v: &Violation) -> bool {
    v.rule != Rule::Label && v.rule != Rule::LeavesGroup
}

/// The number of failures that `problems` reports for a layout
pub(super) fn problem_count(layout: &Layout) -> usize {
    let labels = layout.fallbacks.iter().filter(|f| f.failure).count();
    labels + layout.violations.iter().filter(|v| reported(v)).count()
}

/// The layout failures as `(part, reason)` pairs, with the default English
/// text: each label without room, then each other broken rule. `name`
/// gives the name of an edge, a node or a group, for example `A to B`.
pub(crate) fn problems(
    layout: &Layout,
    texts: &LabelTexts,
    name: impl Fn(Item) -> String,
) -> Vec<(String, String)> {
    let labels = texts.problems.iter().map(|p| {
        let text = &p.text;
        let reason = match p.note {
            Some(n) => {
                format!("the label '{text}' has no room, so it is footnote [{n}] below the drawing")
            }
            None => format!("the label '{text}' has no room, so it covers other lines"),
        };
        (name(Item::Edge(p.edge)), reason)
    });
    // A line without a route that leaves its group has one reason: it
    // leaves the group.
    let leaves = |item: Item| {
        layout
            .violations
            .iter()
            .any(|v| v.rule == Rule::LeavesGroup && v.item == item)
    };
    let others = layout.violations.iter().filter(|v| reported(v)).map(|v| {
        let reason = match v.rule {
            Rule::Path if leaves(v.item) => {
                "the relationship has no free route inside its group, so its line leaves the group"
                    .to_string()
            }
            // No route at all: the drawing has no line for it.
            Rule::Path if matches!(v.item, Item::Edge(e) if layout.edges[e.0].is_none()) => {
                "the relationship has no route, so its line is missing".to_string()
            }
            Rule::Path => {
                "the relationship has no free route, so its line can cross other parts".to_string()
            }
            rule => format!("the layout breaks the rule {rule:?}"),
        };
        (name(v.item), reason)
    });
    labels.chain(others).collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Fallback, Route, Side, Size};
    use super::*;
    use crate::core::Rect;

    /// One edge with a middle label that is footnote `[1]`, and a start
    /// label with room
    #[test]
    fn a_footnote_label_is_a_marker_and_a_list_line() {
        let route = Route {
            cells: crate::core::graph::Path::from_cells(&[(0, 0), (0, 1), (0, 2)]),
            labels: EdgeLabels {
                start: Some(Rect::new(1, 0, 3, 1)),
                middle: Some(Rect::new(1, 1, 3, 1)),
                end: None,
            },
            reversed: false,
            fallback: false,
            toward: (Side::Top, Side::Bottom),
        };
        let layout = Layout {
            size: Size::new(4, 3),
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: vec![Some(route)],
            violations: Vec::new(),
            fallbacks: vec![Fallback {
                edge: EdgeId(0),
                place: Place::Middle,
                note: Some(1),
                failure: true,
            }],
        };
        let texts = [EdgeLabels {
            start: Some("1".to_string()),
            middle: Some("owns".to_string()),
            end: None,
        }];
        let placed = label_texts(&layout, &texts, 1, |_| String::new());
        assert_eq!(
            placed.texts[0],
            [("1".to_string(), 2, 0), ("[1]".to_string(), 1, 1)]
        );
        assert_eq!(placed.footnotes, ["[1] owns"]);
        assert_eq!(placed.problems[0].note, Some(1));
        let named = problems(&layout, &placed, |_| "A to B".to_string());
        assert_eq!(
            named,
            [(
                "A to B".to_string(),
                "the label 'owns' has no room, so it is footnote [1] below the drawing".to_string()
            )]
        );
        assert_eq!(
            with_footnotes("x".to_string(), &placed.footnotes),
            "x\n[1] owns"
        );
    }

    /// A trim attempt is rejected if it gives more problems (plan item B14,
    /// review b4): the count of the trim test is the count of `problems`,
    /// so a label that becomes a footnote counts.
    #[test]
    fn the_trim_test_counts_each_problem() {
        let route = Route {
            cells: crate::core::graph::Path::from_cells(&[(0, 0), (0, 1), (0, 2)]),
            labels: EdgeLabels {
                start: None,
                middle: Some(Rect::new(1, 1, 3, 1)),
                end: None,
            },
            reversed: false,
            fallback: false,
            toward: (Side::Top, Side::Bottom),
        };
        let layout = Layout {
            size: Size::new(4, 3),
            nodes: Vec::new(),
            groups: Vec::new(),
            edges: vec![Some(route)],
            violations: Vec::new(),
            fallbacks: vec![Fallback {
                edge: EdgeId(0),
                place: Place::Middle,
                note: Some(1),
                failure: true,
            }],
        };
        let texts = [EdgeLabels {
            start: None,
            middle: Some("owns".to_string()),
            end: None,
        }];
        let placed = label_texts(&layout, &texts, 1, |_| String::new());
        let named = problems(&layout, &placed, |_| String::new());
        assert_eq!(super::super::counts(&layout)[0], named.len());
        // A footnote counts again: a trim must not move a label from its
        // line into a footnote.
        let mut covers = layout.clone();
        covers.fallbacks[0].note = None;
        assert_eq!(super::super::counts(&covers), [1, 0, 0]);
        assert_eq!(super::super::counts(&layout), [1, 1, 0]);
    }
}
