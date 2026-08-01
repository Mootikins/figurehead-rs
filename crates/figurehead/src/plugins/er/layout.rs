//! ER diagram layout
//!
//! Places entity boxes in layers (rows for TB/BT, columns for LR/RL) and
//! routes relationship edges between them with cardinality markers and
//! labels expressed as canvas texts.

use anyhow::Result;
use tracing::{debug, span, Level};
use unicode_width::UnicodeWidthStr;

use super::database::{Attribute, Cardinality, ErDatabase, ErDirection};

/// Horizontal spacing between boxes in the same row
const H_SPACING: usize = 4;
/// Vertical spacing between boxes in the same column (LR/RL layout)
const V_SPACING: usize = 2;

/// A positioned entity box
#[derive(Debug, Clone)]
pub struct PlacedEntity {
    pub name: String,
    pub display: String,
    pub attr_rows: Vec<String>,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Which side of a box border an edge attaches to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JunctionSide {
    Top,
    Bottom,
    Left,
    Right,
}

/// A routed relationship edge
#[derive(Debug, Clone)]
pub struct PlacedEdge {
    /// Polyline vertices (alternating horizontal/vertical segments)
    pub points: Vec<(usize, usize)>,
    /// Solid (identifying) vs dashed (non-identifying) line
    pub identifying: bool,
    /// Texts to draw on top: cardinality markers and the label
    pub texts: Vec<(String, usize, usize)>,
    /// Border cells where the edge attaches to a box
    pub junctions: Vec<(usize, usize, JunctionSide)>,
}

/// Layout result for the renderer
#[derive(Debug)]
pub struct ErLayoutResult {
    pub entities: Vec<PlacedEntity>,
    pub edges: Vec<PlacedEdge>,
    pub width: usize,
    pub height: usize,
}

/// ER diagram layout algorithm
pub struct ErLayoutAlgorithm;

/// Pad a string with spaces to the given display width
fn pad(s: &str, width: usize) -> String {
    let w = UnicodeWidthStr::width(s);
    format!("{}{}", s, " ".repeat(width.saturating_sub(w)))
}

/// Format attribute rows with aligned type/name/keys/comment columns
fn format_attr_rows(attrs: &[Attribute]) -> Vec<String> {
    if attrs.is_empty() {
        return Vec::new();
    }
    let type_w = attrs
        .iter()
        .map(|a| UnicodeWidthStr::width(a.attr_type.as_str()))
        .max()
        .unwrap_or(0);
    let name_w = attrs
        .iter()
        .map(|a| UnicodeWidthStr::width(a.name.as_str()))
        .max()
        .unwrap_or(0);
    let keys_strs: Vec<String> = attrs.iter().map(|a| a.keys.join(",")).collect();
    let keys_w = keys_strs
        .iter()
        .map(|k| UnicodeWidthStr::width(k.as_str()))
        .max()
        .unwrap_or(0);

    attrs
        .iter()
        .zip(&keys_strs)
        .map(|(a, keys)| {
            let mut row = format!("{} {}", pad(&a.attr_type, type_w), pad(&a.name, name_w));
            if keys_w > 0 {
                row.push(' ');
                row.push_str(&pad(keys, keys_w));
            }
            if let Some(comment) = &a.comment {
                row.push_str(&format!(" \"{}\"", comment));
            }
            row.trim_end().to_string()
        })
        .collect()
}

/// X position for a width-`tw` text centered on the run `lo..=hi`, shifted
/// so it never covers the connector corner cells at `lo` and `hi` whenever
/// the text fits strictly between them.
fn centered_label_x(lo: usize, hi: usize, tw: usize) -> usize {
    let lx = ((lo + hi) / 2).saturating_sub(tw / 2);
    if hi - lo + 1 >= tw + 2 {
        lx.clamp(lo + 1, hi - tw)
    } else {
        lx
    }
}

/// Place a label on a horizontal edge run between x positions `sx` and `tx`
/// at row `hrow`. If the run is wide enough the padded label is centered on
/// the line; otherwise it is placed beside the run to avoid clobbering the
/// corner characters.
fn horizontal_run_label(label: &str, sx: usize, tx: usize, hrow: usize) -> (String, usize, usize) {
    let text = format!(" {} ", label);
    let tw = UnicodeWidthStr::width(text.as_str());
    let (lo, hi) = (sx.min(tx), sx.max(tx));
    if hi - lo + 1 >= tw + 2 {
        (text, centered_label_x(lo, hi, tw), hrow)
    } else {
        (label.to_string(), hi + 2, hrow)
    }
}

/// Internal edge classification after normalizing ends by layer
struct EdgeInfo {
    /// Entity index at the earlier layer (or `from` for same-layer edges)
    upper: usize,
    /// Entity index at the later layer (or `to` for same-layer edges)
    lower: usize,
    upper_card: Cardinality,
    lower_card: Cardinality,
    identifying: bool,
    label: Option<String>,
    kind: EdgeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeKind {
    /// Both entities in the same layer: routed through the gap after it
    SameLevel,
    /// Entities in consecutive layers
    Adjacent,
    /// Entities two or more layers apart: routed via a side channel
    Long,
}

impl ErLayoutAlgorithm {
    pub fn new() -> Self {
        Self
    }

    pub fn layout(&self, db: &ErDatabase) -> Result<ErLayoutResult> {
        let layout_span = span!(
            Level::INFO,
            "er_layout",
            entities = db.entities().len(),
            relationships = db.relationships().len()
        );
        let _enter = layout_span.enter();

        if db.entities().is_empty() {
            return Ok(ErLayoutResult {
                entities: Vec::new(),
                edges: Vec::new(),
                width: 0,
                height: 0,
            });
        }

        let layers = assign_layers(db);
        debug!(?layers, direction = ?db.direction(), "assigned layers");

        match db.direction() {
            ErDirection::TB | ErDirection::BT => self.layout_vertical(db, &layers),
            ErDirection::LR | ErDirection::RL => self.layout_horizontal(db, &layers),
        }
    }

    /// Box dimensions and content for each entity
    fn box_dims(db: &ErDatabase) -> Vec<(String, Vec<String>, usize, usize)> {
        db.entities()
            .iter()
            .map(|e| {
                let display = e.display_name().to_string();
                let rows = format_attr_rows(&e.attributes);
                let content_w = rows
                    .iter()
                    .map(|r| UnicodeWidthStr::width(r.as_str()))
                    .max()
                    .unwrap_or(0)
                    .max(UnicodeWidthStr::width(display.as_str()));
                let width = content_w + 4; // borders + 1 space padding each side
                let height = 3 + if rows.is_empty() { 0 } else { rows.len() + 1 };
                (display, rows, width, height)
            })
            .collect()
    }

    /// Build normalized edge infos given a per-entity display-level mapping
    fn edge_infos(db: &ErDatabase, level_of: &[usize]) -> Vec<EdgeInfo> {
        db.relationships()
            .iter()
            .filter_map(|rel| {
                let f = db.entity_index(&rel.from)?;
                let t = db.entity_index(&rel.to)?;
                if f == t {
                    // Self relationships cannot be routed in this layout;
                    // skip drawing the edge (entity itself still renders).
                    debug!(entity = %rel.from, "skipping self relationship");
                    return None;
                }
                let (lf, lt) = (level_of[f], level_of[t]);
                let kind = match lf.abs_diff(lt) {
                    0 => EdgeKind::SameLevel,
                    1 => EdgeKind::Adjacent,
                    _ => EdgeKind::Long,
                };
                // Normalize so `upper` is in the earlier display layer
                let (upper, lower, upper_card, lower_card) = if lf <= lt {
                    (f, t, rel.from_card, rel.to_card)
                } else {
                    (t, f, rel.to_card, rel.from_card)
                };
                Some(EdgeInfo {
                    upper,
                    lower,
                    upper_card,
                    lower_card,
                    identifying: rel.identifying,
                    label: rel.label.clone(),
                    kind,
                })
            })
            .collect()
    }

    fn layout_vertical(&self, db: &ErDatabase, layers: &[usize]) -> Result<ErLayoutResult> {
        let n = db.entities().len();
        let dims = Self::box_dims(db);

        // Map layers to display rows (BT reverses)
        let max_layer = layers.iter().copied().max().unwrap_or(0);
        let row_of: Vec<usize> = layers
            .iter()
            .map(|&l| match db.direction() {
                ErDirection::BT => max_layer - l,
                _ => l,
            })
            .collect();
        let nrows = max_layer + 1;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); nrows];
        for i in 0..n {
            rows[row_of[i]].push(i);
        }

        let edges = Self::edge_infos(db, &row_of);

        // Port bookkeeping: which edges leave each entity's bottom / enter its top
        let mut bottom_ports: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut top_ports: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (idx, e) in edges.iter().enumerate() {
            match e.kind {
                EdgeKind::SameLevel => {
                    bottom_ports[e.upper].push(idx);
                    bottom_ports[e.lower].push(idx);
                }
                _ => {
                    bottom_ports[e.upper].push(idx);
                    top_ports[e.lower].push(idx);
                }
            }
        }

        // Widen boxes that need room for multiple ports on one side
        let mut dims = dims;
        for i in 0..n {
            let ports = bottom_ports[i].len().max(top_ports[i].len());
            if ports > 1 {
                dims[i].2 = dims[i].2.max(3 * ports + 2);
            }
        }
        let dims = dims;

        // Slot allocation per gap (gap r sits below row r)
        let mut gap_slots = vec![0usize; nrows];
        let mut channel_count = 0usize;
        // Per-edge routing allocations: (slot_a, slot_b, channel)
        let alloc: Vec<(usize, usize, usize)> = edges
            .iter()
            .map(|e| match e.kind {
                EdgeKind::SameLevel => {
                    let g = row_of[e.upper];
                    let s = gap_slots[g];
                    gap_slots[g] += 1;
                    (s, 0, 0)
                }
                EdgeKind::Adjacent => {
                    let g = row_of[e.upper];
                    let s = gap_slots[g];
                    gap_slots[g] += 1;
                    (s, 0, 0)
                }
                EdgeKind::Long => {
                    let g1 = row_of[e.upper];
                    let g2 = row_of[e.lower] - 1;
                    let s1 = gap_slots[g1];
                    gap_slots[g1] += 1;
                    let s2 = gap_slots[g2];
                    gap_slots[g2] += 1;
                    let ch = channel_count;
                    channel_count += 1;
                    (s1, s2, ch)
                }
            })
            .collect();

        // Row geometry
        let row_heights: Vec<usize> = rows
            .iter()
            .map(|r| r.iter().map(|&i| dims[i].3).max().unwrap_or(0))
            .collect();
        let gap_heights: Vec<usize> = (0..nrows)
            .map(|g| {
                if g + 1 < nrows {
                    if gap_slots[g] == 0 {
                        2
                    } else {
                        gap_slots[g] + 3
                    }
                } else if gap_slots[g] > 0 {
                    gap_slots[g] + 2
                } else {
                    0
                }
            })
            .collect();

        let row_widths: Vec<usize> = rows
            .iter()
            .map(|r| {
                let boxes: usize = r.iter().map(|&i| dims[i].2).sum();
                boxes + H_SPACING * r.len().saturating_sub(1)
            })
            .collect();
        let total_w = row_widths.iter().copied().max().unwrap_or(0);

        // Position boxes
        let mut placed: Vec<Option<PlacedEntity>> = vec![None; n];
        let mut row_y = vec![0usize; nrows];
        let mut gap_y = vec![0usize; nrows];
        let mut y = 0usize;
        for r in 0..nrows {
            row_y[r] = y;
            let mut x = (total_w - row_widths[r]) / 2;
            for &i in &rows[r] {
                let (display, attr_rows, w, h) = dims[i].clone();
                placed[i] = Some(PlacedEntity {
                    name: db.entities()[i].name.clone(),
                    display,
                    attr_rows,
                    x,
                    y,
                    width: w,
                    height: h,
                });
                x += w + H_SPACING;
            }
            y += row_heights[r];
            gap_y[r] = y;
            y += gap_heights[r];
        }
        let total_h = y;

        let port_x = |b: &PlacedEntity, ports: &[usize], edge_idx: usize| -> usize {
            let n_ports = ports.len();
            let i = ports.iter().position(|&e| e == edge_idx).unwrap_or(0);
            let x = b.x + (b.width * (i + 1)) / (n_ports + 1);
            x.clamp(b.x + 1, b.x + b.width.saturating_sub(2))
        };

        let placed: Vec<PlacedEntity> = placed.into_iter().map(|p| p.unwrap()).collect();

        // Route edges
        let mut placed_edges = Vec::new();
        for (idx, e) in edges.iter().enumerate() {
            let ub = &placed[e.upper];
            let lb = &placed[e.lower];
            let (slot_a, slot_b, ch) = alloc[idx];
            let sx = port_x(ub, &bottom_ports[e.upper], idx);
            let mut texts = Vec::new();
            let mut junctions = Vec::new();
            let points;

            match e.kind {
                EdgeKind::SameLevel => {
                    let hrow = gap_y[row_of[e.upper]] + 1 + slot_a;
                    let tx = port_x(lb, &bottom_ports[e.lower], idx);
                    points = vec![
                        (sx, ub.y + ub.height),
                        (sx, hrow),
                        (tx, hrow),
                        (tx, lb.y + lb.height),
                    ];
                    junctions.push((sx, ub.y + ub.height - 1, JunctionSide::Bottom));
                    junctions.push((tx, lb.y + lb.height - 1, JunctionSide::Bottom));
                    texts.push((e.upper_card.marker().to_string(), sx + 2, ub.y + ub.height));
                    texts.push((e.lower_card.marker().to_string(), tx + 2, lb.y + lb.height));
                    if let Some(label) = &e.label {
                        texts.push(horizontal_run_label(label, sx, tx, hrow));
                    }
                }
                EdgeKind::Adjacent => {
                    let hrow = gap_y[row_of[e.upper]] + 1 + slot_a;
                    let mut sx = sx;
                    let mut tx = port_x(lb, &top_ports[e.lower], idx);
                    // Snap nearly-aligned ports to a straight vertical line
                    if sx.abs_diff(tx) <= 2 {
                        let mid = (sx + tx) / 2;
                        let within = |b: &PlacedEntity, x: usize| x > b.x && x < b.x + b.width - 1;
                        if within(ub, mid) && within(lb, mid) {
                            sx = mid;
                            tx = mid;
                        }
                    }
                    points = vec![
                        (sx, ub.y + ub.height),
                        (sx, hrow),
                        (tx, hrow),
                        (tx, lb.y - 1),
                    ];
                    junctions.push((sx, ub.y + ub.height - 1, JunctionSide::Bottom));
                    junctions.push((tx, lb.y, JunctionSide::Top));
                    texts.push((e.upper_card.marker().to_string(), sx + 2, ub.y + ub.height));
                    texts.push((e.lower_card.marker().to_string(), tx + 2, lb.y - 1));
                    if let Some(label) = &e.label {
                        if sx == tx {
                            texts.push((label.clone(), sx + 2, hrow));
                        } else {
                            texts.push(horizontal_run_label(label, sx, tx, hrow));
                        }
                    }
                }
                EdgeKind::Long => {
                    let hrow1 = gap_y[row_of[e.upper]] + 1 + slot_a;
                    let hrow2 = gap_y[row_of[e.lower] - 1] + 1 + slot_b;
                    let chx = total_w + 2 + 3 * ch;
                    let tx = port_x(lb, &top_ports[e.lower], idx);
                    points = vec![
                        (sx, ub.y + ub.height),
                        (sx, hrow1),
                        (chx, hrow1),
                        (chx, hrow2),
                        (tx, hrow2),
                        (tx, lb.y - 1),
                    ];
                    junctions.push((sx, ub.y + ub.height - 1, JunctionSide::Bottom));
                    junctions.push((tx, lb.y, JunctionSide::Top));
                    texts.push((e.upper_card.marker().to_string(), sx + 2, ub.y + ub.height));
                    texts.push((e.lower_card.marker().to_string(), tx + 2, lb.y - 1));
                    if let Some(label) = &e.label {
                        let text = format!(" {} ", label);
                        let tw = UnicodeWidthStr::width(text.as_str());
                        texts.push((text, centered_label_x(sx, chx, tw), hrow1));
                    }
                }
            }

            placed_edges.push(PlacedEdge {
                points,
                identifying: e.identifying,
                texts,
                junctions,
            });
        }

        let width = total_w
            + if channel_count > 0 {
                3 * channel_count + 2
            } else {
                0
            };
        Ok(ErLayoutResult {
            entities: placed,
            edges: placed_edges,
            width,
            height: total_h,
        })
    }

    fn layout_horizontal(&self, db: &ErDatabase, layers: &[usize]) -> Result<ErLayoutResult> {
        let n = db.entities().len();
        let dims = Self::box_dims(db);

        let max_layer = layers.iter().copied().max().unwrap_or(0);
        let col_of: Vec<usize> = layers
            .iter()
            .map(|&l| match db.direction() {
                ErDirection::RL => max_layer - l,
                _ => l,
            })
            .collect();
        let ncols = max_layer + 1;
        let mut cols: Vec<Vec<usize>> = vec![Vec::new(); ncols];
        for i in 0..n {
            cols[col_of[i]].push(i);
        }

        let edges = Self::edge_infos(db, &col_of);

        // Port bookkeeping: which edges leave right edges / enter left edges
        let mut right_ports: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut left_ports: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (idx, e) in edges.iter().enumerate() {
            match e.kind {
                EdgeKind::SameLevel => {
                    right_ports[e.upper].push(idx);
                    right_ports[e.lower].push(idx);
                }
                _ => {
                    right_ports[e.upper].push(idx);
                    left_ports[e.lower].push(idx);
                }
            }
        }

        // Grow boxes that need room for multiple ports on one side
        let mut dims = dims;
        for i in 0..n {
            let ports = right_ports[i].len().max(left_ports[i].len());
            if ports > 1 {
                dims[i].3 = dims[i].3.max(2 * ports + 2);
            }
        }
        let dims = dims;

        // Slot allocation per gap (gap c sits right of column c)
        let mut gap_slots = vec![0usize; ncols];
        let mut gap_label_w = vec![0usize; ncols];
        let mut channel_count = 0usize;
        let alloc: Vec<(usize, usize, usize)> = edges
            .iter()
            .map(|e| {
                let label_w = e.label.as_deref().map(UnicodeWidthStr::width).unwrap_or(0);
                match e.kind {
                    EdgeKind::SameLevel | EdgeKind::Adjacent => {
                        let g = col_of[e.upper];
                        let s = gap_slots[g];
                        gap_slots[g] += 1;
                        gap_label_w[g] = gap_label_w[g].max(label_w);
                        (s, 0, 0)
                    }
                    EdgeKind::Long => {
                        let g1 = col_of[e.upper];
                        let g2 = col_of[e.lower] - 1;
                        let s1 = gap_slots[g1];
                        gap_slots[g1] += 1;
                        let s2 = gap_slots[g2];
                        gap_slots[g2] += 1;
                        let ch = channel_count;
                        channel_count += 1;
                        (s1, s2, ch)
                    }
                }
            })
            .collect();

        // Column geometry
        let col_widths: Vec<usize> = cols
            .iter()
            .map(|c| c.iter().map(|&i| dims[i].2).max().unwrap_or(0))
            .collect();
        let gap_widths: Vec<usize> = (0..ncols)
            .map(|g| {
                if gap_slots[g] == 0 {
                    if g + 1 < ncols {
                        H_SPACING
                    } else {
                        0
                    }
                } else {
                    (gap_label_w[g] + 14).max(12 + 2 * gap_slots[g])
                }
            })
            .collect();
        let col_heights: Vec<usize> = cols
            .iter()
            .map(|c| {
                let boxes: usize = c.iter().map(|&i| dims[i].3).sum();
                boxes + V_SPACING * c.len().saturating_sub(1)
            })
            .collect();
        let total_h = col_heights.iter().copied().max().unwrap_or(0);

        // Position boxes (centered vertically per column, centered in column width)
        let mut placed: Vec<Option<PlacedEntity>> = vec![None; n];
        let mut col_x = vec![0usize; ncols];
        let mut gap_x = vec![0usize; ncols];
        let mut x = 0usize;
        for c in 0..ncols {
            col_x[c] = x;
            let mut y = (total_h - col_heights[c]) / 2;
            for &i in &cols[c] {
                let (display, attr_rows, w, h) = dims[i].clone();
                placed[i] = Some(PlacedEntity {
                    name: db.entities()[i].name.clone(),
                    display,
                    attr_rows,
                    x: x + (col_widths[c] - w) / 2,
                    y,
                    width: w,
                    height: h,
                });
                y += h + V_SPACING;
            }
            x += col_widths[c];
            gap_x[c] = x;
            x += gap_widths[c];
        }
        let total_w = x;

        let port_y = |b: &PlacedEntity, ports: &[usize], edge_idx: usize| -> usize {
            let n_ports = ports.len();
            let i = ports.iter().position(|&e| e == edge_idx).unwrap_or(0);
            let y = b.y + (b.height * (i + 1)) / (n_ports + 1);
            y.clamp(b.y + 1, b.y + b.height.saturating_sub(2))
        };
        let vcol_at = |g: usize, slot: usize| -> usize {
            gap_x[g] + gap_widths[g] / 2 - gap_slots[g] + 1 + 2 * slot
        };

        let placed: Vec<PlacedEntity> = placed.into_iter().map(|p| p.unwrap()).collect();

        // Route edges
        let mut placed_edges = Vec::new();
        for (idx, e) in edges.iter().enumerate() {
            let ub = &placed[e.upper];
            let lb = &placed[e.lower];
            let (slot_a, slot_b, ch) = alloc[idx];
            let ey = port_y(ub, &right_ports[e.upper], idx);
            let right = ub.x + ub.width;
            let mut texts = Vec::new();
            let mut junctions = Vec::new();
            let points;

            let from_marker = format!(" {} ", e.upper_card.marker());
            let to_marker = format!(" {} ", e.lower_card.marker());

            match e.kind {
                EdgeKind::SameLevel => {
                    let g = col_of[e.upper];
                    let vcol = vcol_at(g, slot_a);
                    let ty = port_y(lb, &right_ports[e.lower], idx);
                    let lright = lb.x + lb.width;
                    points = vec![(right, ey), (vcol, ey), (vcol, ty), (lright, ty)];
                    junctions.push((right - 1, ey, JunctionSide::Right));
                    junctions.push((lright - 1, ty, JunctionSide::Right));
                    texts.push((from_marker, right + 1, ey));
                    texts.push((to_marker, lright + 1, ty));
                    if let Some(label) = &e.label {
                        let mid_y = ey.min(ty) + ey.abs_diff(ty) / 2;
                        texts.push((label.clone(), vcol + 2, mid_y));
                    }
                }
                EdgeKind::Adjacent => {
                    let g = col_of[e.upper];
                    let vcol = vcol_at(g, slot_a);
                    let mut ey = ey;
                    let mut ty = port_y(lb, &left_ports[e.lower], idx);
                    // Snap nearly-aligned ports to a straight horizontal line
                    if ey.abs_diff(ty) <= 2 {
                        let mid = (ey + ty) / 2;
                        let within = |b: &PlacedEntity, y: usize| y > b.y && y < b.y + b.height - 1;
                        if within(ub, mid) && within(lb, mid) {
                            ey = mid;
                            ty = mid;
                        }
                    }
                    points = vec![(right, ey), (vcol, ey), (vcol, ty), (lb.x - 1, ty)];
                    junctions.push((right - 1, ey, JunctionSide::Right));
                    junctions.push((lb.x, ty, JunctionSide::Left));
                    let to_w = UnicodeWidthStr::width(to_marker.as_str());
                    texts.push((from_marker, right + 1, ey));
                    texts.push((to_marker, lb.x.saturating_sub(1 + to_w), ty));
                    if let Some(label) = &e.label {
                        let text = format!(" {} ", label);
                        let tw = UnicodeWidthStr::width(text.as_str());
                        if ey == ty {
                            let mid = (right + lb.x) / 2;
                            texts.push((text, mid.saturating_sub(tw / 2), ey));
                        } else if ey.abs_diff(ty) >= 3 {
                            // Center on the vertical segment, between corners
                            let mid_y = ey.min(ty) + ey.abs_diff(ty) / 2;
                            texts.push((text, vcol.saturating_sub(tw / 2), mid_y));
                        } else {
                            // Too tight: place beside the first corner
                            texts.push((label.clone(), vcol + 2, ey));
                        }
                    }
                }
                EdgeKind::Long => {
                    let g1 = col_of[e.upper];
                    let g2 = col_of[e.lower] - 1;
                    let vcol1 = vcol_at(g1, slot_a);
                    let vcol2 = vcol_at(g2, slot_b);
                    let ch_y = total_h + 1 + 2 * ch;
                    let ty = port_y(lb, &left_ports[e.lower], idx);
                    points = vec![
                        (right, ey),
                        (vcol1, ey),
                        (vcol1, ch_y),
                        (vcol2, ch_y),
                        (vcol2, ty),
                        (lb.x - 1, ty),
                    ];
                    junctions.push((right - 1, ey, JunctionSide::Right));
                    junctions.push((lb.x, ty, JunctionSide::Left));
                    let to_w = UnicodeWidthStr::width(to_marker.as_str());
                    texts.push((from_marker, right + 1, ey));
                    texts.push((to_marker, lb.x.saturating_sub(1 + to_w), ty));
                    if let Some(label) = &e.label {
                        let text = format!(" {} ", label);
                        let tw = UnicodeWidthStr::width(text.as_str());
                        let (lo, hi) = (vcol1.min(vcol2), vcol1.max(vcol2));
                        texts.push((text, centered_label_x(lo, hi, tw), ch_y));
                    }
                }
            }

            placed_edges.push(PlacedEdge {
                points,
                identifying: e.identifying,
                texts,
                junctions,
            });
        }

        let height = total_h
            + if channel_count > 0 {
                2 * channel_count + 1
            } else {
                0
            };
        Ok(ErLayoutResult {
            entities: placed,
            edges: placed_edges,
            width: total_w,
            height,
        })
    }
}

impl Default for ErLayoutAlgorithm {
    fn default() -> Self {
        Self::new()
    }
}

/// Assign entities to layers using bounded longest-path relaxation.
///
/// Cycles are tolerated: relaxation is capped at `n` passes, then layer
/// values are compressed to a dense 0..k range.
fn assign_layers(db: &ErDatabase) -> Vec<usize> {
    let n = db.entities().len();
    let mut layer = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for rel in db.relationships() {
            let (Some(f), Some(t)) = (db.entity_index(&rel.from), db.entity_index(&rel.to)) else {
                continue;
            };
            if f != t && layer[t] <= layer[f] {
                layer[t] = layer[f] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // Compress to dense indices
    let mut values: Vec<usize> = layer.clone();
    values.sort_unstable();
    values.dedup();
    layer
        .iter()
        .map(|l| values.iter().position(|v| v == l).unwrap_or(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::er::database::Relationship;

    fn rel(from: &str, to: &str) -> Relationship {
        Relationship {
            from: from.into(),
            to: to.into(),
            from_card: Cardinality::ExactlyOne,
            to_card: Cardinality::ZeroOrMore,
            identifying: true,
            label: Some("has".into()),
        }
    }

    #[test]
    fn test_empty_layout() {
        let db = ErDatabase::new();
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        assert!(result.entities.is_empty());
        assert!(result.edges.is_empty());
    }

    #[test]
    fn test_layers_chain() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        db.add_relationship(rel("B", "C"));
        let layers = assign_layers(&db);
        assert_eq!(layers, vec![0, 1, 2]);
    }

    #[test]
    fn test_layers_cycle_bounded() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        db.add_relationship(rel("B", "A"));
        let layers = assign_layers(&db);
        // Must terminate and produce dense layers
        assert_eq!(layers.len(), 2);
        assert!(layers.iter().all(|&l| l < 2 * 2 + 2));
    }

    #[test]
    fn test_vertical_layout_places_layers_below() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        let a = &result.entities[0];
        let b = &result.entities[1];
        assert!(b.y > a.y + a.height, "B should be below A with a gap");
        assert_eq!(result.edges.len(), 1);
    }

    #[test]
    fn test_bt_reverses_rows() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        db.set_direction(ErDirection::BT);
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        let a = &result.entities[0];
        let b = &result.entities[1];
        assert!(a.y > b.y, "BT should place A below B");
    }

    #[test]
    fn test_lr_layout_places_columns_right() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        db.set_direction(ErDirection::LR);
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        let a = &result.entities[0];
        let b = &result.entities[1];
        assert!(b.x > a.x + a.width, "B should be right of A with a gap");
    }

    #[test]
    fn test_rl_reverses_columns() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        db.set_direction(ErDirection::RL);
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        let a = &result.entities[0];
        let b = &result.entities[1];
        assert!(a.x > b.x, "RL should place A right of B");
    }

    #[test]
    fn test_box_width_accommodates_attributes() {
        let mut db = ErDatabase::new();
        db.add_attributes(
            "CAR",
            vec![Attribute {
                attr_type: "string".into(),
                name: "registrationNumber".into(),
                keys: vec!["PK".into()],
                comment: None,
            }],
        );
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        let car = &result.entities[0];
        assert!(car.width >= "string registrationNumber PK".len() + 4);
        assert_eq!(car.height, 3 + 2); // borders+header + separator + 1 row
    }

    #[test]
    fn test_attr_row_formatting_aligns_columns() {
        let attrs = vec![
            Attribute {
                attr_type: "string".into(),
                name: "x".into(),
                keys: vec![],
                comment: None,
            },
            Attribute {
                attr_type: "int".into(),
                name: "yy".into(),
                keys: vec!["PK".into(), "FK".into()],
                comment: Some("note".into()),
            },
        ];
        let rows = format_attr_rows(&attrs);
        assert_eq!(rows[0], "string x");
        assert_eq!(rows[1], "int    yy PK,FK \"note\"");
    }

    #[test]
    fn test_horizontal_run_label_avoids_corner_cells() {
        // Tightest fitting run (run == text width + 2) with an even-width
        // padded label used to start exactly on the left corner cell.
        let (text, lx, _) = horizontal_run_label("xx", 2, 7, 0);
        let tw = UnicodeWidthStr::width(text.as_str());
        assert!(lx > 2, "label must not cover the corner at x=2 (lx={})", lx);
        assert!(
            lx + tw - 1 < 7,
            "label must not cover the corner at x=7 (lx={}, tw={})",
            lx,
            tw
        );
    }

    #[test]
    fn test_edge_has_cardinality_markers() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        let texts: Vec<&str> = result.edges[0]
            .texts
            .iter()
            .map(|(t, _, _)| t.as_str())
            .collect();
        assert!(texts.contains(&"1"));
        assert!(texts.contains(&"0..N"));
        assert!(texts.iter().any(|t| t.contains("has")));
    }

    #[test]
    fn test_shared_target_edges_routed() {
        let mut db = ErDatabase::new();
        // A and B are both roots (layer 0), C is their shared child (layer 1)
        db.add_relationship(rel("A", "C"));
        db.add_relationship(rel("B", "C"));
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        assert_eq!(result.edges.len(), 2);
        let a = result.entities.iter().find(|e| e.name == "A").unwrap();
        let b = result.entities.iter().find(|e| e.name == "B").unwrap();
        assert_eq!(a.y, b.y, "A and B should share a row");
    }

    #[test]
    fn test_long_edge_uses_channel() {
        let mut db = ErDatabase::new();
        db.add_relationship(rel("A", "B"));
        db.add_relationship(rel("B", "C"));
        db.add_relationship(rel("A", "C")); // spans two layers
        let result = ErLayoutAlgorithm::new().layout(&db).unwrap();
        assert_eq!(result.edges.len(), 3);
        // The long edge polyline has 6 points (side channel route)
        let long = result.edges.iter().find(|e| e.points.len() == 6);
        assert!(long.is_some(), "expected a channel-routed edge");
    }
}
