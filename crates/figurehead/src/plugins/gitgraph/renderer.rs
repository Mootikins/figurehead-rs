//! ASCII rendering implementation for git graphs
//!
//! Draws the branch-lane layout: commit glyphs per type, commit labels,
//! branch name labels, and lane/elbow edges. Edges are accumulated as
//! per-cell direction bits so corners, tees and crossings pick the right
//! box-drawing character automatically.

use anyhow::Result;
use std::collections::HashMap;
use tracing::{debug, info, span, trace, Level};

use unicode_width::UnicodeWidthStr;

use super::database::CommitType;
use super::layout::{GitGraphLayoutAlgorithm, GitGraphLayoutResult};
use super::GitGraphDatabase;
use crate::core::{AsciiCanvas, CharacterSet, LayoutAlgorithm, Renderer};

/// Direction bits for line cells
const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;

/// Git graph ASCII renderer
pub struct GitGraphRenderer {
    style: CharacterSet,
}

impl GitGraphRenderer {
    pub fn new() -> Self {
        Self {
            style: CharacterSet::default(),
        }
    }

    pub fn with_style(style: CharacterSet) -> Self {
        Self { style }
    }

    /// Glyph for a commit, distinct per commit type (mermaid parity: NORMAL,
    /// REVERSE, HIGHLIGHT, merge commits and cherry-picks all look different)
    fn commit_glyph(&self, commit_type: CommitType) -> char {
        let ascii = self.style.is_ascii();
        match commit_type {
            CommitType::Normal => {
                if ascii {
                    '*'
                } else {
                    '○'
                }
            }
            CommitType::Reverse => {
                if ascii {
                    'x'
                } else {
                    '⊗'
                }
            }
            CommitType::Highlight => {
                if ascii {
                    '#'
                } else {
                    '■'
                }
            }
            CommitType::Merge => {
                if ascii {
                    '@'
                } else {
                    '◉'
                }
            }
            CommitType::CherryPick => {
                if ascii {
                    'o'
                } else {
                    '◎'
                }
            }
        }
    }

    /// Character for a cell's accumulated line-direction bits
    fn line_char(&self, bits: u8) -> char {
        let has_v = bits & (UP | DOWN) != 0;
        let has_h = bits & (LEFT | RIGHT) != 0;
        if self.style.is_ascii() {
            return match (has_v, has_h) {
                (true, true) => '+',
                (true, false) => '|',
                _ => '-',
            };
        }
        match (
            bits & UP != 0,
            bits & DOWN != 0,
            bits & LEFT != 0,
            bits & RIGHT != 0,
        ) {
            (true, true, true, true) => '┼',
            (true, true, true, false) => '┤',
            (true, true, false, true) => '├',
            (true, false, true, true) => '┴',
            (false, true, true, true) => '┬',
            (true, false, true, false) => '┘',
            (true, false, false, true) => '└',
            (false, true, true, false) => '┐',
            (false, true, false, true) => '┌',
            (true, true, false, false)
            | (true, false, false, false)
            | (false, true, false, false) => '│',
            _ => '─',
        }
    }

    /// Accumulate an axis-aligned polyline into the direction-bit grid
    fn mark_polyline(bits: &mut HashMap<(usize, usize), u8>, waypoints: &[(usize, usize)]) {
        for pair in waypoints.windows(2) {
            let ((x1, y1), (x2, y2)) = (pair[0], pair[1]);
            if y1 == y2 {
                let (lo, hi) = (x1.min(x2), x1.max(x2));
                for x in lo..hi {
                    *bits.entry((x, y1)).or_default() |= RIGHT;
                    *bits.entry((x + 1, y1)).or_default() |= LEFT;
                }
            } else if x1 == x2 {
                let (lo, hi) = (y1.min(y2), y1.max(y2));
                for y in lo..hi {
                    *bits.entry((x1, y)).or_default() |= DOWN;
                    *bits.entry((x1, y + 1)).or_default() |= UP;
                }
            }
        }
    }

    fn draw_layout(&self, database: &GitGraphDatabase, layout: &GitGraphLayoutResult) -> String {
        let mut canvas = AsciiCanvas::new(layout.width, layout.height);

        // Edges first (as direction bits), so glyphs and labels overlay them
        let mut bits: HashMap<(usize, usize), u8> = HashMap::new();
        for edge in &layout.edges {
            Self::mark_polyline(&mut bits, &edge.waypoints);
        }
        for (&(x, y), &b) in &bits {
            canvas.set_char(x, y, self.line_char(b));
        }

        // Branch name labels
        for label in &layout.branch_labels {
            if label.centered {
                canvas.draw_text_centered(label.x, label.y, &label.name);
            } else {
                canvas.draw_text(label.x, label.y, &label.name);
            }
        }

        // Commit glyphs and labels
        for commit in &layout.commits {
            let commit_type = database
                .commit_meta(&commit.id)
                .map(|m| m.commit_type)
                .unwrap_or_default();
            canvas.set_char(commit.x, commit.y, self.commit_glyph(commit_type));

            let label = database.display_label(&commit.id);
            if !label.is_empty() {
                if commit.label_centered {
                    canvas.draw_text_centered(commit.label_x, commit.label_y, &label);
                } else {
                    canvas.draw_text(commit.label_x, commit.label_y, &label);
                }
            }
        }

        canvas.to_string()
    }
}

impl Default for GitGraphRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer<GitGraphDatabase> for GitGraphRenderer {
    type Output = String;

    fn render(&self, database: &GitGraphDatabase) -> Result<Self::Output> {
        let render_span = span!(
            Level::INFO,
            "render_gitgraph",
            style = ?self.style,
            commit_count = database.commit_sequence().len()
        );
        let _enter = render_span.enter();

        trace!("Starting git graph rendering");

        let layout_algo = GitGraphLayoutAlgorithm::new();
        let layout = layout_algo.layout(database)?;

        if layout.commits.is_empty() {
            debug!("Empty layout, returning empty string");
            return Ok(String::new());
        }

        let mut output = self.draw_layout(database, &layout);

        // Frontmatter title: centered line above the diagram
        if let Some(title) = database.title() {
            let title_width = UnicodeWidthStr::width(title);
            let pad = layout.width.saturating_sub(title_width) / 2;
            output = format!("{}{}\n\n{}", " ".repeat(pad), title, output);
        }
        info!(
            output_len = output.len(),
            canvas_width = layout.width,
            canvas_height = layout.height,
            "Git graph rendering completed"
        );

        Ok(output)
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
    use crate::core::Database;

    #[test]
    fn test_basic_rendering() {
        let mut db = GitGraphDatabase::new();
        db.add_commit("c1", Some("Initial")).unwrap();
        db.add_commit("c2", Some("Feature")).unwrap();
        db.add_parent_edge("c2", "c1").unwrap();

        let renderer = GitGraphRenderer::new();
        let output = renderer.render(&db).unwrap();

        assert!(!output.is_empty());
        assert!(output.contains("Initial") || output.contains("Feature"));
    }

    #[test]
    fn test_line_char_junctions() {
        let r = GitGraphRenderer::new();
        assert_eq!(r.line_char(LEFT | RIGHT), '─');
        assert_eq!(r.line_char(UP | DOWN), '│');
        assert_eq!(r.line_char(LEFT | RIGHT | DOWN), '┬');
        assert_eq!(r.line_char(LEFT | RIGHT | UP), '┴');
        assert_eq!(r.line_char(UP | RIGHT), '└');
        assert_eq!(r.line_char(LEFT | DOWN), '┐');
        assert_eq!(r.line_char(UP | DOWN | LEFT | RIGHT), '┼');

        let a = GitGraphRenderer::with_style(CharacterSet::Ascii);
        assert_eq!(a.line_char(LEFT | RIGHT), '-');
        assert_eq!(a.line_char(UP | DOWN), '|');
        assert_eq!(a.line_char(LEFT | RIGHT | DOWN), '+');
    }
}
