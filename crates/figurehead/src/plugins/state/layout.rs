//! State diagram layout algorithm
//!
//! Positions states and transitions for rendering.

use super::database::{StateDatabase, StateKind, END_TERMINAL, START_TERMINAL};
use crate::core::{text_cells, LayoutAlgorithm, NodeShape};
use anyhow::Result;
use std::collections::{HashMap, HashSet, VecDeque};

/// Width of the choice diamond glyph area
const CHOICE_WIDTH: usize = 5;
/// Width of the fork/join bar
const BAR_WIDTH: usize = 9;

/// Type alias for rank layout info: (state dimensions, max height, row width)
type RankInfo = (Vec<(usize, usize)>, usize, usize);

/// Type alias for column layout info: (state dimensions, column width,
/// column height)
type ColInfo = (Vec<(usize, usize)>, usize, usize);

/// Layout flow orientation, from the mermaid `direction` statement
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    /// TB / TD (default): flow top to bottom
    #[default]
    TopBottom,
    /// BT: flow bottom to top
    BottomTop,
    /// LR: flow left to right
    LeftRight,
    /// RL: flow right to left
    RightLeft,
}

impl Orientation {
    /// Map a mermaid direction string to an orientation
    pub fn from_direction(direction: Option<&str>) -> Self {
        match direction {
            Some("BT") => Orientation::BottomTop,
            Some("LR") => Orientation::LeftRight,
            Some("RL") => Orientation::RightLeft,
            _ => Orientation::TopBottom,
        }
    }

    /// True for LR / RL layouts
    pub fn is_horizontal(self) -> bool {
        matches!(self, Orientation::LeftRight | Orientation::RightLeft)
    }
}

/// Positioned state for rendering
#[derive(Debug, Clone)]
pub struct PositionedState {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub rank: usize,
}

/// Positioned transition for rendering
#[derive(Debug, Clone)]
pub struct PositionedTransition {
    pub from_id: String,
    pub to_id: String,
    pub label: Option<String>,
    pub from_x: usize,
    pub from_y: usize,
    pub to_x: usize,
    pub to_y: usize,
}

/// Layout result containing positioned elements
#[derive(Debug, Clone)]
pub struct StateLayoutResult {
    pub states: Vec<PositionedState>,
    pub transitions: Vec<PositionedTransition>,
    pub width: usize,
    pub height: usize,
    pub orientation: Orientation,
}

/// State diagram layout algorithm
pub struct StateLayoutAlgorithm {
    /// Minimum state box width
    min_state_width: usize,
    /// State box height (for normal states)
    state_height: usize,
    /// Terminal state size
    terminal_size: usize,
    /// Horizontal spacing between states
    h_spacing: usize,
    /// Vertical spacing between ranks
    v_spacing: usize,
    /// Padding around labels
    padding: usize,
}

impl StateLayoutAlgorithm {
    pub fn new() -> Self {
        Self {
            min_state_width: 8,
            state_height: 3,
            terminal_size: 3,
            h_spacing: 4,
            v_spacing: 3,
            padding: 2,
        }
    }

    /// Assign ranks to states using BFS from start state
    fn assign_ranks(&self, db: &StateDatabase) -> HashMap<String, usize> {
        let mut ranks: HashMap<String, usize> = HashMap::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<(String, usize)> = VecDeque::new();

        // Find start terminal or first state
        let start = if db.has_start_terminal() {
            START_TERMINAL.to_string()
        } else if let Some(first) = db.states().first() {
            first.id.clone()
        } else {
            return ranks;
        };

        // The targets of each state, in the order of the transitions
        let mut targets: HashMap<&str, Vec<&String>> = HashMap::new();
        for edge in db.transitions() {
            targets.entry(&edge.from).or_default().push(&edge.to);
        }

        // BFS from start
        queue.push_back((start, 0));

        while let Some((state_id, rank)) = queue.pop_front() {
            if visited.contains(&state_id) {
                continue;
            }
            visited.insert(state_id.clone());
            ranks.insert(state_id.clone(), rank);

            // Add all states reachable from this one
            for &to in targets.get(state_id.as_str()).into_iter().flatten() {
                if !visited.contains(to) {
                    queue.push_back((to.clone(), rank + 1));
                }
            }
        }

        // The end terminal belongs below everything that transitions into it
        // (BFS can otherwise pull it up next to intermediate states, which
        // forces spurious back-edges through occupied rows)
        if ranks.contains_key(END_TERMINAL) {
            let pred_max = db
                .transitions()
                .iter()
                .filter(|e| e.to == END_TERMINAL && e.from != END_TERMINAL)
                .filter_map(|e| ranks.get(&e.from))
                .copied()
                .max();
            if let Some(m) = pred_max {
                let entry = ranks.entry(END_TERMINAL.to_string()).or_insert(0);
                if *entry < m + 1 {
                    *entry = m + 1;
                }
            }
        }

        // Handle any unvisited states (disconnected)
        let max_rank = ranks.values().copied().max().unwrap_or(0);
        for state in db.states() {
            if !ranks.contains_key(&state.id) {
                ranks.insert(state.id.clone(), max_rank + 1);
            }
        }

        ranks
    }

    /// Calculate state dimensions
    fn calculate_state_size(&self, label: &str, shape: NodeShape) -> (usize, usize) {
        match shape {
            NodeShape::Terminal => (self.terminal_size, self.terminal_size),
            _ => {
                let label_width = text_cells(label);
                let width = (label_width + self.padding * 2).max(self.min_state_width);
                (width, self.state_height)
            }
        }
    }

    /// Size of a state, considering explicit overrides (composites) and
    /// pseudo-state kinds (choice diamonds, fork/join bars)
    fn state_size(
        &self,
        db: &StateDatabase,
        overrides: &HashMap<String, (usize, usize)>,
        state: &crate::core::NodeData,
    ) -> (usize, usize) {
        if let Some(&size) = overrides.get(&state.id) {
            return size;
        }
        match db.kind_of(&state.id) {
            StateKind::Choice => (CHOICE_WIDTH, self.state_height),
            StateKind::Fork | StateKind::Join => (BAR_WIDTH, self.state_height),
            _ => self.calculate_state_size(&state.label, state.shape),
        }
    }

    /// Layout the database
    pub fn layout(&self, db: &StateDatabase) -> Result<StateLayoutResult> {
        self.layout_with_sizes(db, &HashMap::new())
    }

    /// Layout the database with explicit per-state size overrides
    /// (used for composite states whose size depends on their rendered body)
    pub fn layout_with_sizes(
        &self,
        db: &StateDatabase,
        size_overrides: &HashMap<String, (usize, usize)>,
    ) -> Result<StateLayoutResult> {
        let orientation = Orientation::from_direction(db.direction());
        if db.state_count() == 0 {
            return Ok(StateLayoutResult {
                states: vec![],
                transitions: vec![],
                width: 0,
                height: 0,
                orientation,
            });
        }

        let ranks = self.assign_ranks(db);

        // Group states by rank
        let mut by_rank: HashMap<usize, Vec<&crate::core::NodeData>> = HashMap::new();
        for state in db.states() {
            let rank = ranks.get(&state.id).copied().unwrap_or(0);
            by_rank.entry(rank).or_default().push(state);
        }

        let max_rank = *ranks.values().max().unwrap_or(&0);

        // Rank display order: BT and RL reverse the flow axis
        let rank_order: Vec<usize> = match orientation {
            Orientation::TopBottom | Orientation::LeftRight => (0..=max_rank).collect(),
            Orientation::BottomTop | Orientation::RightLeft => (0..=max_rank).rev().collect(),
        };

        let positioned_states = if orientation.is_horizontal() {
            self.place_columns(db, size_overrides, &by_rank, &rank_order)
        } else {
            self.place_rows(db, size_overrides, &by_rank, &rank_order)
        };

        let mut state_positions: HashMap<String, (usize, usize, usize, usize)> = HashMap::new();
        for s in &positioned_states {
            state_positions.insert(s.id.clone(), (s.x, s.y, s.width, s.height));
        }

        // Position transitions with attach points chosen from the relative
        // geometry (target below/above/right/left of source)
        let mut positioned_transitions: Vec<PositionedTransition> = Vec::new();
        for edge in db.transitions() {
            if let (Some(&(fx, fy, fw, fh)), Some(&(tx, ty, tw, th))) = (
                state_positions.get(&edge.from),
                state_positions.get(&edge.to),
            ) {
                let (from_x, from_y, to_x, to_y) = if orientation.is_horizontal() {
                    if tx >= fx + fw {
                        // Target to the right: exit right edge, enter left edge
                        (fx + fw, fy + fh / 2, tx, ty + th / 2)
                    } else if fx >= tx + tw {
                        // Target to the left: exit left edge, enter right edge
                        (fx.saturating_sub(1), fy + fh / 2, tx + tw, ty + th / 2)
                    } else {
                        // Overlapping columns: centers (routed via channels)
                        (fx + fw / 2, fy + fh / 2, tx + tw / 2, ty + th / 2)
                    }
                } else if ty >= fy + fh {
                    // Target below: exit bottom edge, enter top edge
                    (fx + fw / 2, fy + fh, tx + tw / 2, ty)
                } else if fy >= ty + th {
                    // Target above: exit top edge, enter bottom edge
                    (fx + fw / 2, fy.saturating_sub(1), tx + tw / 2, ty + th)
                } else {
                    (fx + fw / 2, fy + fh, tx + tw / 2, ty)
                };

                positioned_transitions.push(PositionedTransition {
                    from_id: edge.from.clone(),
                    to_id: edge.to.clone(),
                    label: edge.label.clone(),
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                });
            }
        }

        // Calculate total dimensions
        let width = positioned_states
            .iter()
            .map(|s| s.x + s.width)
            .max()
            .unwrap_or(0);
        let height = positioned_states
            .iter()
            .map(|s| s.y + s.height)
            .max()
            .unwrap_or(0);

        Ok(StateLayoutResult {
            states: positioned_states,
            transitions: positioned_transitions,
            width,
            height,
            orientation,
        })
    }

    /// Place ranks as horizontal rows (TB/BT), centered on a shared vertical
    /// axis
    fn place_rows(
        &self,
        db: &StateDatabase,
        size_overrides: &HashMap<String, (usize, usize)>,
        by_rank: &HashMap<usize, Vec<&crate::core::NodeData>>,
        rank_order: &[usize],
    ) -> Vec<PositionedState> {
        // First pass: calculate dimensions and find max row width
        let mut rank_info: HashMap<usize, RankInfo> = HashMap::new();
        let mut max_row_width = 0;

        for &rank in rank_order {
            let states_in_rank = by_rank.get(&rank).map(|v| v.as_slice()).unwrap_or(&[]);
            if states_in_rank.is_empty() {
                rank_info.insert(rank, (vec![], 0, 0));
                continue;
            }

            let mut max_height = 0;
            let mut state_dims: Vec<(usize, usize)> = Vec::new();
            let mut row_width = 0;

            for (i, state) in states_in_rank.iter().enumerate() {
                let (w, h) = self.state_size(db, size_overrides, state);
                state_dims.push((w, h));
                max_height = max_height.max(h);
                row_width += w;
                if i > 0 {
                    row_width += self.h_spacing;
                }
            }

            max_row_width = max_row_width.max(row_width);
            rank_info.insert(rank, (state_dims, max_height, row_width));
        }

        // The center line for the entire diagram
        let center_x = max_row_width / 2;

        // Second pass: position states with centers aligned
        let mut positioned_states: Vec<PositionedState> = Vec::new();
        let mut current_y = 0;

        for &rank in rank_order {
            let states_in_rank = by_rank.get(&rank).map(|v| v.as_slice()).unwrap_or(&[]);
            if states_in_rank.is_empty() {
                continue;
            }
            let (state_dims, max_height, row_width) = &rank_info[&rank];

            // Center this row on center_x
            let row_start = center_x.saturating_sub(row_width / 2);
            let mut current_x = row_start;

            for (i, state) in states_in_rank.iter().enumerate() {
                let (w, h) = state_dims[i];
                let y_offset = (max_height - h) / 2;

                positioned_states.push(PositionedState {
                    id: state.id.clone(),
                    label: state.label.clone(),
                    shape: state.shape,
                    x: current_x,
                    y: current_y + y_offset,
                    width: w,
                    height: h,
                    rank,
                });

                current_x += w + self.h_spacing;
            }

            current_y += max_height + self.v_spacing;
        }

        positioned_states
    }

    /// Place ranks as vertical columns (LR/RL), centered on a shared
    /// horizontal axis
    fn place_columns(
        &self,
        db: &StateDatabase,
        size_overrides: &HashMap<String, (usize, usize)>,
        by_rank: &HashMap<usize, Vec<&crate::core::NodeData>>,
        rank_order: &[usize],
    ) -> Vec<PositionedState> {
        // First pass: per-column dimensions
        // (state dims, column width, column height)
        let mut col_info: HashMap<usize, ColInfo> = HashMap::new();
        let mut max_col_height = 0;

        for &rank in rank_order {
            let states_in_rank = by_rank.get(&rank).map(|v| v.as_slice()).unwrap_or(&[]);
            if states_in_rank.is_empty() {
                col_info.insert(rank, (vec![], 0, 0));
                continue;
            }

            let mut col_width = 0;
            let mut col_height = 0;
            let mut state_dims: Vec<(usize, usize)> = Vec::new();

            for (i, state) in states_in_rank.iter().enumerate() {
                let (w, h) = self.state_size(db, size_overrides, state);
                state_dims.push((w, h));
                col_width = col_width.max(w);
                col_height += h;
                if i > 0 {
                    col_height += self.v_spacing;
                }
            }

            max_col_height = max_col_height.max(col_height);
            col_info.insert(rank, (state_dims, col_width, col_height));
        }

        let center_y = max_col_height / 2;

        // Column gaps: wide enough for the h_spacing default and for any
        // transition label between adjacent columns
        let display_pos: HashMap<usize, usize> = rank_order
            .iter()
            .enumerate()
            .map(|(i, &r)| (r, i))
            .collect();
        let state_rank: HashMap<&str, usize> = by_rank
            .iter()
            .flat_map(|(&rank, states)| states.iter().map(move |s| (s.id.as_str(), rank)))
            .collect();
        let mut gaps = vec![self.h_spacing; rank_order.len().saturating_sub(1)];
        for edge in db.transitions() {
            if let (Some(&fr), Some(&tr)) = (
                state_rank.get(edge.from.as_str()),
                state_rank.get(edge.to.as_str()),
            ) {
                let (Some(&fp), Some(&tp)) = (display_pos.get(&fr), display_pos.get(&tr)) else {
                    continue;
                };
                if fp.abs_diff(tp) == 1 {
                    if let Some(label) = &edge.label {
                        let needed = text_cells(label) + 4;
                        let gap = fp.min(tp);
                        if gap < gaps.len() && gaps[gap] < needed {
                            gaps[gap] = needed;
                        }
                    }
                }
            }
        }

        // Second pass: position states column by column
        let mut positioned_states: Vec<PositionedState> = Vec::new();
        let mut current_x = 0;

        for (col, &rank) in rank_order.iter().enumerate() {
            let states_in_rank = by_rank.get(&rank).map(|v| v.as_slice()).unwrap_or(&[]);
            if states_in_rank.is_empty() {
                continue;
            }
            let (state_dims, col_width, col_height) = &col_info[&rank];

            let mut current_y = center_y.saturating_sub(col_height / 2);

            for (i, state) in states_in_rank.iter().enumerate() {
                let (w, h) = state_dims[i];
                let x_offset = (col_width - w) / 2;

                positioned_states.push(PositionedState {
                    id: state.id.clone(),
                    label: state.label.clone(),
                    shape: state.shape,
                    x: current_x + x_offset,
                    y: current_y,
                    width: w,
                    height: h,
                    rank,
                });

                current_y += h + self.v_spacing;
            }

            current_x += col_width + gaps.get(col).copied().unwrap_or(self.h_spacing);
        }

        positioned_states
    }
}

impl Default for StateLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutAlgorithm<StateDatabase> for StateLayoutAlgorithm {
    type Output = StateLayoutResult;

    fn layout(&self, database: &StateDatabase) -> Result<Self::Output> {
        self.layout(database)
    }

    fn name(&self) -> &'static str {
        "state"
    }

    fn version(&self) -> &'static str {
        "0.1.0"
    }

    fn direction(&self) -> &'static str {
        "TB"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::EdgeData;

    #[test]
    fn test_empty_layout() {
        let db = StateDatabase::new();
        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();

        assert!(result.states.is_empty());
        assert!(result.transitions.is_empty());
    }

    #[test]
    fn test_single_state_layout() {
        let mut db = StateDatabase::new();
        db.add_state(crate::core::NodeData::new("Idle", "Idle"))
            .unwrap();

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();

        assert_eq!(result.states.len(), 1);
        assert_eq!(result.states[0].id, "Idle");
    }

    #[test]
    fn test_linear_layout() {
        let mut db = StateDatabase::new();
        db.add_transition(EdgeData::new("[*]", "Idle")).unwrap();
        db.add_transition(EdgeData::new("Idle", "Running")).unwrap();
        db.add_transition(EdgeData::new("Running", "[*]")).unwrap();

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();

        // Should have 3 states (2x [*] collapsed + Idle + Running)
        assert!(result.states.len() >= 3);

        // States should be in different ranks (y positions)
        let y_positions: Vec<usize> = result.states.iter().map(|s| s.y).collect();
        // Multiple y positions means vertical layout
        assert!(y_positions.iter().collect::<HashSet<_>>().len() > 1);
    }

    #[test]
    fn test_terminal_state_size() {
        let algo = StateLayoutAlgorithm::new();
        let (w, h) = algo.calculate_state_size("", NodeShape::Terminal);
        assert_eq!(w, algo.terminal_size);
        assert_eq!(h, algo.terminal_size);
    }

    #[test]
    fn test_orientation_from_direction() {
        assert_eq!(Orientation::from_direction(None), Orientation::TopBottom);
        assert_eq!(
            Orientation::from_direction(Some("TB")),
            Orientation::TopBottom
        );
        assert_eq!(
            Orientation::from_direction(Some("TD")),
            Orientation::TopBottom
        );
        assert_eq!(
            Orientation::from_direction(Some("BT")),
            Orientation::BottomTop
        );
        assert_eq!(
            Orientation::from_direction(Some("LR")),
            Orientation::LeftRight
        );
        assert_eq!(
            Orientation::from_direction(Some("RL")),
            Orientation::RightLeft
        );
    }

    #[test]
    fn test_lr_layout_places_ranks_left_to_right() {
        let mut db = StateDatabase::new();
        db.set_direction("LR");
        db.add_transition(EdgeData::new("[*]", "A")).unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();
        assert_eq!(result.orientation, Orientation::LeftRight);

        let x_of = |id: &str| result.states.iter().find(|s| s.id == id).unwrap().x;
        assert!(x_of(START_TERMINAL) < x_of("A"));
        assert!(x_of("A") < x_of("B"));
    }

    #[test]
    fn test_rl_layout_places_ranks_right_to_left() {
        let mut db = StateDatabase::new();
        db.set_direction("RL");
        db.add_transition(EdgeData::new("[*]", "A")).unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();

        let x_of = |id: &str| result.states.iter().find(|s| s.id == id).unwrap().x;
        assert!(x_of(START_TERMINAL) > x_of("A"));
        assert!(x_of("A") > x_of("B"));
    }

    #[test]
    fn test_bt_layout_places_start_at_bottom() {
        let mut db = StateDatabase::new();
        db.set_direction("BT");
        db.add_transition(EdgeData::new("[*]", "A")).unwrap();
        db.add_transition(EdgeData::new("A", "B")).unwrap();

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();

        let y_of = |id: &str| result.states.iter().find(|s| s.id == id).unwrap().y;
        assert!(y_of(START_TERMINAL) > y_of("A"));
        assert!(y_of("A") > y_of("B"));
    }

    #[test]
    fn test_lr_gap_widens_for_edge_labels() {
        let mut db = StateDatabase::new();
        db.set_direction("LR");
        db.add_transition(crate::core::EdgeData::with_label(
            "A",
            "B",
            crate::core::EdgeType::Arrow,
            "a rather long transition label",
        ))
        .unwrap();

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();
        let a = result.states.iter().find(|s| s.id == "A").unwrap();
        let b = result.states.iter().find(|s| s.id == "B").unwrap();
        let gap = b.x - (a.x + a.width);
        assert!(gap >= 34, "gap {gap} too small for label");
    }

    #[test]
    fn test_branching_layout() {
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

        let algo = StateLayoutAlgorithm::new();
        let result = algo.layout(&db).unwrap();

        // Find the start terminal
        let start = result
            .states
            .iter()
            .find(|s| s.id == START_TERMINAL)
            .unwrap();

        // The start terminal should be horizontally centered
        // It should NOT be at x=0 for a branching diagram
        assert!(start.x > 0, "Start terminal x={} should be > 0", start.x);
    }
}
