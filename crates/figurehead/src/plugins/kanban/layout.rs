//! Kanban layout: sizes columns and wraps card text
//!
//! All columns share a uniform width derived from the board content. Rows
//! of columns wrap when the total width would exceed [`MAX_TOTAL_WIDTH`].

use super::parser::KanbanBoard;
use crate::core::{text_cells, wrap_label};
use tracing::{debug, span, trace, Level};

/// Maximum board width in character cells before wrapping column rows
pub const MAX_TOTAL_WIDTH: usize = 100;
/// Maximum card text width
const MAX_CARD_TEXT_WIDTH: usize = 20;
/// Minimum card text width
const MIN_CARD_TEXT_WIDTH: usize = 8;
/// Horizontal gap between columns
const COL_GAP: usize = 2;
/// Card border + padding overhead (`| text |`)
const CARD_OVERHEAD: usize = 4;
/// Column border + padding overhead around the card boxes
const COLUMN_OVERHEAD: usize = 4;

/// Computed layout for a kanban board
#[derive(Debug, Clone, Default)]
pub struct KanbanLayout {
    /// Rows of columns, top to bottom
    pub rows: Vec<KanbanRowLayout>,
    /// Uniform total column width
    pub column_width: usize,
    /// Card text content width
    pub card_text_width: usize,
}

/// One horizontal row of columns
#[derive(Debug, Clone, Default)]
pub struct KanbanRowLayout {
    /// Columns left-to-right with x offsets
    pub columns: Vec<KanbanColumnLayout>,
    /// Uniform column height within this row
    pub height: usize,
}

/// A laid-out column
#[derive(Debug, Clone, Default)]
pub struct KanbanColumnLayout {
    /// Left x of the column
    pub x: usize,
    /// Wrapped title lines
    pub title_lines: Vec<String>,
    /// Laid-out cards
    pub cards: Vec<KanbanCardLayout>,
    /// Natural height of this column (before row equalization)
    pub natural_height: usize,
}

/// A laid-out card
#[derive(Debug, Clone, Default)]
pub struct KanbanCardLayout {
    /// Wrapped body text lines
    pub text_lines: Vec<String>,
    /// Wrapped metadata footer lines (empty when the card has no metadata)
    pub meta_lines: Vec<String>,
}

impl KanbanCardLayout {
    /// Height of the card box in rows
    pub fn height(&self) -> usize {
        let meta = if self.meta_lines.is_empty() {
            0
        } else {
            1 + self.meta_lines.len()
        };
        2 + self.text_lines.len() + meta
    }
}

/// Layout algorithm for kanban boards
#[derive(Debug)]
pub struct KanbanLayoutAlgorithm {
    /// Separator between metadata parts (style dependent)
    meta_separator: &'static str,
    /// Maximum board width before wrapping column rows
    max_total_width: usize,
}

impl Default for KanbanLayoutAlgorithm {
    fn default() -> Self {
        Self {
            meta_separator: " · ",
            max_total_width: MAX_TOTAL_WIDTH,
        }
    }
}

impl KanbanLayoutAlgorithm {
    pub fn new(ascii: bool) -> Self {
        Self {
            meta_separator: if ascii { " | " } else { " · " },
            max_total_width: MAX_TOTAL_WIDTH,
        }
    }

    pub fn with_max_width(mut self, max_width: Option<usize>) -> Self {
        if let Some(w) = max_width.filter(|&w| w > 0) {
            self.max_total_width = w;
        }
        self
    }

    /// Compute the layout for a parsed board
    pub fn layout(&self, board: &KanbanBoard) -> KanbanLayout {
        let layout_span = span!(
            Level::INFO,
            "layout_kanban",
            columns = board.columns.len(),
            cards = board.card_count()
        );
        let _enter = layout_span.enter();

        // Uniform card text width from board content
        let natural = board
            .columns
            .iter()
            .flat_map(|c| {
                std::iter::once(text_cells(c.title.as_str()))
                    .chain(c.cards.iter().map(|card| text_cells(card.text.as_str())))
            })
            .max()
            .unwrap_or(MIN_CARD_TEXT_WIDTH);
        let max_card_width = self
            .max_total_width
            .saturating_sub(CARD_OVERHEAD + COLUMN_OVERHEAD)
            .clamp(MIN_CARD_TEXT_WIDTH, MAX_CARD_TEXT_WIDTH);
        let card_text_width = natural.clamp(MIN_CARD_TEXT_WIDTH, max_card_width);
        let column_width = card_text_width + CARD_OVERHEAD + COLUMN_OVERHEAD;
        let title_width = column_width - 4;

        let mut layout = KanbanLayout {
            column_width,
            card_text_width,
            ..KanbanLayout::default()
        };

        let mut row = KanbanRowLayout::default();
        let mut x = 0;
        for column in &board.columns {
            if !row.columns.is_empty() && x + column_width > self.max_total_width {
                finish_row(&mut layout, &mut row);
                x = 0;
            }

            let title_lines = wrap_label(&column.title, title_width);
            let cards: Vec<KanbanCardLayout> = column
                .cards
                .iter()
                .map(|card| {
                    let mut meta_parts = Vec::new();
                    if let Some(ticket) = &card.ticket {
                        meta_parts.push(ticket.clone());
                    }
                    if let Some(assigned) = &card.assigned {
                        meta_parts.push(assigned.clone());
                    }
                    if let Some(priority) = &card.priority {
                        meta_parts.push(priority.clone());
                    }
                    let meta_lines = if meta_parts.is_empty() {
                        Vec::new()
                    } else {
                        wrap_label(&meta_parts.join(self.meta_separator), card_text_width)
                    };
                    KanbanCardLayout {
                        text_lines: wrap_label(&card.text, card_text_width),
                        meta_lines,
                    }
                })
                .collect();

            // top border + title + separator + cards + bottom border
            let cards_height: usize = cards.iter().map(KanbanCardLayout::height).sum();
            let natural_height = 1 + title_lines.len() + 1 + cards_height + 1;
            trace!(title = %column.title, natural_height, "Laid out kanban column");

            row.columns.push(KanbanColumnLayout {
                x,
                title_lines,
                cards,
                natural_height,
            });
            x += column_width + COL_GAP;
        }
        finish_row(&mut layout, &mut row);

        debug!(
            rows = layout.rows.len(),
            column_width, "Kanban layout completed"
        );
        layout
    }
}

/// Equalize column heights and push the finished row into the layout
fn finish_row(layout: &mut KanbanLayout, row: &mut KanbanRowLayout) {
    if row.columns.is_empty() {
        return;
    }
    row.height = row
        .columns
        .iter()
        .map(|c| c.natural_height)
        .max()
        .unwrap_or(0);
    layout.rows.push(std::mem::take(row));
}

#[cfg(test)]
mod tests {
    use super::super::parser::KanbanParser;
    use super::*;

    fn layout_of(input: &str) -> KanbanLayout {
        let board = KanbanParser::new()
            .parse(input, &mut crate::core::Diagnostics::default())
            .unwrap();
        KanbanLayoutAlgorithm::new(false).layout(&board)
    }

    #[test]
    fn test_single_row() {
        let layout = layout_of("kanban\n  a[Alpha]\n    t[one]\n  b[Beta]\n");
        assert_eq!(layout.rows.len(), 1);
        assert_eq!(layout.rows[0].columns.len(), 2);
        assert_eq!(layout.rows[0].columns[1].x, layout.column_width + COL_GAP);
    }

    #[test]
    fn test_row_wrapping() {
        let mut input = String::from("kanban\n");
        for i in 0..8 {
            input.push_str(&format!("  c{i}[Column number {i}]\n    t{i}[task]\n"));
        }
        let layout = layout_of(&input);
        assert!(layout.rows.len() > 1, "expected row wrap");
        for row in &layout.rows {
            let last = row.columns.last().unwrap();
            assert!(last.x + layout.column_width <= MAX_TOTAL_WIDTH);
        }
    }

    #[test]
    fn test_card_text_wrapping() {
        let layout = layout_of(
            "kanban\n  a[A]\n    t[a very long card description that definitely wraps]\n",
        );
        let card = &layout.rows[0].columns[0].cards[0];
        assert!(card.text_lines.len() > 1);
        for line in &card.text_lines {
            assert!(text_cells(line.as_str()) <= layout.card_text_width);
        }
    }

    #[test]
    fn test_metadata_footer_lines() {
        let layout = layout_of(
            "kanban\n  a[A]\n    t[Card]@{ ticket: MC-1, assigned: knsv, priority: High }\n",
        );
        let card = &layout.rows[0].columns[0].cards[0];
        assert!(!card.meta_lines.is_empty());
        let joined = card.meta_lines.join(" ");
        assert!(joined.contains("MC-1"));
        assert!(joined.contains("knsv"));
        assert!(joined.contains("High"));
    }

    #[test]
    fn test_row_height_equalized() {
        let layout = layout_of("kanban\n  a[A]\n    t1[one]\n    t2[two]\n  b[B]\n");
        let row = &layout.rows[0];
        assert!(row.height >= row.columns[0].natural_height);
        assert!(row.height >= row.columns[1].natural_height);
    }
}
