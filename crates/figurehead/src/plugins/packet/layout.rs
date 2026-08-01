//! Packet diagram layout
//!
//! Splits the contiguous field list into 32-bit rows, wrapping fields across
//! row boundaries exactly like mermaid's packet renderer.

use super::database::{PacketDiagram, PacketField};
use tracing::{debug, span, Level};

/// Bits rendered per row (mermaid default `bitsPerRow`)
pub const BITS_PER_ROW: u64 = 32;

/// A field segment confined to a single row
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowSegment {
    /// First bit of the segment, relative to the row start (0-based)
    pub start: u64,
    /// Last bit of the segment, relative to the row start (inclusive)
    pub end: u64,
    /// Field label (repeated on every row the field spans)
    pub label: String,
}

/// One 32-bit (or shorter, if final) row of the packet
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketRow {
    /// Absolute bit index of the first bit in this row
    pub start_bit: u64,
    /// Number of bits actually occupied in this row
    pub bits: u64,
    /// Segments tiling this row left to right
    pub segments: Vec<RowSegment>,
}

impl PacketRow {
    /// Byte offset of the first bit in this row
    pub fn byte_offset(&self) -> u64 {
        self.start_bit / 8
    }
}

/// Split fields into rows of [`BITS_PER_ROW`] bits
pub fn layout(diagram: &PacketDiagram) -> Vec<PacketRow> {
    let layout_span = span!(
        Level::INFO,
        "layout_packet",
        field_count = diagram.fields.len()
    );
    let _enter = layout_span.enter();

    let mut rows: Vec<PacketRow> = Vec::new();
    for field in &diagram.fields {
        for (row_idx, seg_start, seg_end) in split_field(field) {
            while rows.len() <= row_idx as usize {
                rows.push(PacketRow {
                    start_bit: rows.len() as u64 * BITS_PER_ROW,
                    bits: 0,
                    segments: Vec::new(),
                });
            }
            let row = &mut rows[row_idx as usize];
            let local_start = seg_start - row.start_bit;
            let local_end = seg_end - row.start_bit;
            row.bits = row.bits.max(local_end + 1);
            row.segments.push(RowSegment {
                start: local_start,
                end: local_end,
                label: field.label.clone(),
            });
        }
    }

    debug!(row_count = rows.len(), "Packet layout completed");
    rows
}

/// Split a field into `(row_index, abs_start, abs_end)` chunks per row
fn split_field(field: &PacketField) -> Vec<(u64, u64, u64)> {
    let mut chunks = Vec::new();
    let mut start = field.start;
    while start <= field.end {
        let row = start / BITS_PER_ROW;
        let row_last = (row + 1) * BITS_PER_ROW - 1;
        let end = field.end.min(row_last);
        chunks.push((row, start, end));
        start = end + 1;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::packet::database::PacketField;

    fn field(start: u64, end: u64, label: &str) -> PacketField {
        PacketField {
            start,
            end,
            label: label.to_string(),
        }
    }

    #[test]
    fn single_row_layout() {
        let d = PacketDiagram {
            title: None,
            fields: vec![field(0, 15, "A"), field(16, 31, "B")],
        };
        let rows = layout(&d);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].bits, 32);
        assert_eq!(rows[0].segments.len(), 2);
        assert_eq!(rows[0].segments[1].start, 16);
    }

    #[test]
    fn field_wraps_across_rows() {
        let d = PacketDiagram {
            title: None,
            fields: vec![field(0, 47, "Long")],
        };
        let rows = layout(&d);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].segments[0].end, 31);
        assert_eq!(rows[1].segments[0].start, 0);
        assert_eq!(rows[1].segments[0].end, 15);
        assert_eq!(rows[1].bits, 16);
    }

    #[test]
    fn partial_last_row() {
        let d = PacketDiagram {
            title: None,
            fields: vec![field(0, 3, "Nibble")],
        };
        let rows = layout(&d);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].bits, 4);
    }

    #[test]
    fn byte_offsets() {
        let d = PacketDiagram {
            title: None,
            fields: vec![field(0, 63, "X")],
        };
        let rows = layout(&d);
        assert_eq!(rows[0].byte_offset(), 0);
        assert_eq!(rows[1].byte_offset(), 4);
    }
}
