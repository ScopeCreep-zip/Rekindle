//! AUDIT_GAP codec.
//!
//! Layout: gap_id (16) | gap_start_seq (u64) | gap_end_seq (u64) |
//! gap_detected_ns (u64) | bitmap_len (u32) | missing_count (u32, the
//! bitmap's set bits) | expected_chain_link (32) | missing_bitmap.

use crate::v4::audit::gap::MissingBitmap;
use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditGapPayload {
    pub gap_id: uuid::Uuid,
    pub gap_detected_ns: u64,
    pub expected_chain_link: [u8; 32],
    /// The gap's range and the sequences missing in it.
    pub missing: MissingBitmap,
}

/// Append the GAP to `buf`. Every gap a [`MissingBitmap`] holds fits the
/// layout.
pub fn encode(p: &AuditGapPayload, buf: &mut Vec<u8>) {
    let bitmap = p.missing.as_bytes();
    buf.reserve(80 + bitmap.len());
    buf.extend_from_slice(p.gap_id.as_bytes());
    buf.extend_from_slice(&p.missing.start().to_le_bytes());
    buf.extend_from_slice(&p.missing.end().to_le_bytes());
    buf.extend_from_slice(&p.gap_detected_ns.to_le_bytes());
    buf.extend_from_slice(&p.missing.byte_len().to_le_bytes());
    buf.extend_from_slice(&p.missing.missing_count().to_le_bytes());
    buf.extend_from_slice(&p.expected_chain_link);
    buf.extend_from_slice(bitmap);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one GAP: a bitmap
/// that is not a gap's (`MissingBitmap::from_bytes`), or a missing count
/// other than its set bits.
pub fn decode(buf: &[u8]) -> Result<AuditGapPayload, CodecError> {
    decode_exact(buf, |r| {
        let gap_id = r.uuid("gap_id")?;
        let start = r.u64("gap_start_seq")?;
        let end = r.u64("gap_end_seq")?;
        let gap_detected_ns = r.u64("gap_detected_ns")?;
        let bitmap_len = r.u32("bitmap_len")?;
        let declared = r.u32("missing_count")?;
        let expected_chain_link = r.array("expected_chain_link")?;
        let bits = r.sized("missing_bitmap", u64::from(bitmap_len))?;
        let missing = MissingBitmap::from_bytes(start, end, bits)
            .map_err(|_| CodecError::Invalid { field: "missing_bitmap", value: u64::from(bitmap_len) })?;
        if declared != missing.missing_count() {
            return Err(CodecError::Invalid { field: "missing_count", value: u64::from(declared) });
        }
        Ok(AuditGapPayload { gap_id, gap_detected_ns, expected_chain_link, missing })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_round_trips_and_a_wrong_missing_count_is_refused() {
        let gap = AuditGapPayload {
            gap_id: uuid::Uuid::from_bytes([1; 16]),
            gap_detected_ns: 3,
            expected_chain_link: [4; 32],
            missing: MissingBitmap::all_missing(10, 17).unwrap(),
        };
        let mut bytes = Vec::new();
        encode(&gap, &mut bytes);
        assert_eq!(decode(&bytes), Ok(gap));
        bytes[44] = 9;
        assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "missing_count", value: 9 }));
    }
}
