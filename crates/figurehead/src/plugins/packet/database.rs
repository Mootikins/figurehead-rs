//! Packet diagram data model
//!
//! Stores the resolved, validated field list of a packet diagram. Fields are
//! contiguous bit ranges, mirroring mermaid's packet database semantics.

use super::layout::BITS_PER_ROW;
use anyhow::{bail, Result};

/// Maximum packet size: 10,000 rows, the same value as mermaid's `maxPacketSize`
const MAX_PACKET_BITS: u64 = 10_000 * BITS_PER_ROW;

/// A resolved packet field spanning an inclusive bit range
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketField {
    /// First bit (inclusive)
    pub start: u64,
    /// Last bit (inclusive)
    pub end: u64,
    /// Field label (contents of the quoted string)
    pub label: String,
}

impl PacketField {
    /// Number of bits this field spans
    pub fn bits(&self) -> u64 {
        self.end - self.start + 1
    }
}

/// A raw, unresolved field as written in the markup
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawField {
    /// `start-end: "Label"` or `start: "Label"`
    Range {
        /// First bit
        start: u64,
        /// Last bit; `None` for the single-bit form
        end: Option<u64>,
        /// Field label
        label: String,
    },
    /// `+bits: "Label"` — starts right after the previous field
    Bits {
        /// Bit count
        bits: u64,
        /// Field label
        label: String,
    },
}

/// Parsed and validated packet diagram
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PacketDiagram {
    /// Optional diagram title
    pub title: Option<String>,
    /// Contiguous, resolved fields in bit order
    pub fields: Vec<PacketField>,
}

impl PacketDiagram {
    /// Create an empty diagram
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve and append a raw field, enforcing mermaid's validation rules:
    /// end >= start, non-zero width, and contiguity with the previous field.
    /// Mermaid cuts off a too-large packet. This function rejects it.
    pub fn push_raw(&mut self, raw: RawField, line_no: usize) -> Result<()> {
        let next_start = self.fields.last().map(|f| f.end + 1).unwrap_or(0);
        let (start, end, label) = match raw {
            RawField::Range { start, end, label } => {
                if let Some(end) = end {
                    if end < start {
                        bail!(
                            "Line {}: packet block {} - {} is invalid. End must be greater than start.",
                            line_no,
                            start,
                            end
                        );
                    }
                }
                (start, end.unwrap_or(start), label)
            }
            RawField::Bits { bits, label } => {
                if bits == 0 {
                    bail!(
                        "Line {}: packet block {} is invalid. Cannot have a zero bit field.",
                        line_no,
                        next_start
                    );
                }
                (next_start, next_start.saturating_add(bits - 1), label)
            }
        };
        if start != next_start {
            bail!(
                "Line {}: packet block {} - {} is not contiguous. It should start from {}.",
                line_no,
                start,
                end,
                next_start
            );
        }
        if end >= MAX_PACKET_BITS {
            bail!(
                "Line {}: packet is too large. The maximum size is {} bits.",
                line_no,
                MAX_PACKET_BITS
            );
        }
        self.fields.push(PacketField { start, end, label });
        Ok(())
    }

    /// Last bit index used, if any field exists
    pub fn last_bit(&self) -> Option<u64> {
        self.fields.last().map(|f| f.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_plus_bits_after_range() {
        let mut d = PacketDiagram::new();
        d.push_raw(
            RawField::Range {
                start: 0,
                end: Some(15),
                label: "A".into(),
            },
            1,
        )
        .unwrap();
        d.push_raw(
            RawField::Bits {
                bits: 16,
                label: "B".into(),
            },
            2,
        )
        .unwrap();
        assert_eq!(d.fields[1].start, 16);
        assert_eq!(d.fields[1].end, 31);
    }

    #[test]
    fn rejects_gap() {
        let mut d = PacketDiagram::new();
        d.push_raw(
            RawField::Range {
                start: 0,
                end: Some(7),
                label: "A".into(),
            },
            1,
        )
        .unwrap();
        let err = d
            .push_raw(
                RawField::Range {
                    start: 16,
                    end: Some(31),
                    label: "B".into(),
                },
                2,
            )
            .unwrap_err();
        assert!(err.to_string().contains("contiguous"));
    }

    #[test]
    fn rejects_backwards_range() {
        let mut d = PacketDiagram::new();
        assert!(d
            .push_raw(
                RawField::Range {
                    start: 15,
                    end: Some(0),
                    label: "A".into(),
                },
                1,
            )
            .is_err());
    }

    #[test]
    fn rejects_zero_bits() {
        let mut d = PacketDiagram::new();
        assert!(d
            .push_raw(
                RawField::Bits {
                    bits: 0,
                    label: "A".into(),
                },
                1,
            )
            .is_err());
    }

    #[test]
    fn single_bit_field() {
        let mut d = PacketDiagram::new();
        d.push_raw(
            RawField::Range {
                start: 0,
                end: None,
                label: "F".into(),
            },
            1,
        )
        .unwrap();
        assert_eq!(d.fields[0].bits(), 1);
    }
}
