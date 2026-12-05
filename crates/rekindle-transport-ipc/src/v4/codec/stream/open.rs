//! STREAM_OPEN codec.
//!
//! Layout: transfer_id (16) | expected_total_bytes (u64) |
//! expected_chunk_count (u32) | chunk_size (u32) | content_hash (32) |
//! lineage_kind (u8) | dedup_hint (u8) | clearance_required (u8) | reserved
//! (1) | conditions_len (u32) | conditions.

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};
use crate::v4::wire::clearance::Clearance;

/// A STREAM_OPEN; `conditions` borrows from the frame it was decoded from,
/// or from the sender's own bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamOpenPayload<'a> {
    pub transfer_id: uuid::Uuid,
    pub expected_total_bytes: u64,
    pub expected_chunk_count: u32,
    pub chunk_size: u32,
    pub content_hash: [u8; 32],
    pub lineage_kind: u8,
    pub dedup_hint: u8,
    pub clearance_required: Clearance,
    pub conditions: &'a [u8],
}

/// Append the STREAM_OPEN to `buf`.
///
/// # Errors
///
/// `TooLong` for conditions beyond `u32::MAX` bytes.
pub fn encode(p: &StreamOpenPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(72 + p.conditions.len());
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.expected_total_bytes.to_le_bytes());
    buf.extend_from_slice(&p.expected_chunk_count.to_le_bytes());
    buf.extend_from_slice(&p.chunk_size.to_le_bytes());
    buf.extend_from_slice(&p.content_hash);
    buf.push(p.lineage_kind);
    buf.push(p.dedup_hint);
    buf.push(p.clearance_required as u8);
    buf.push(0);
    write_u32_len(buf, "conditions", p.conditions.len())?;
    buf.extend_from_slice(p.conditions);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_OPEN.
pub fn decode(buf: &[u8]) -> Result<StreamOpenPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let expected_total_bytes = r.u64("expected_total_bytes")?;
        let expected_chunk_count = r.u32("expected_chunk_count")?;
        let chunk_size = r.u32("chunk_size")?;
        let content_hash = r.array("content_hash")?;
        let lineage_kind = r.u8("lineage_kind")?;
        let dedup_hint = r.u8("dedup_hint")?;
        let clearance_required = r.clearance("clearance_required")?;
        r.reserved("open_reserved", 1)?;
        let conditions_len = r.u32("conditions_len")?;
        Ok(StreamOpenPayload {
            transfer_id,
            expected_total_bytes,
            expected_chunk_count,
            chunk_size,
            content_hash,
            lineage_kind,
            dedup_hint,
            clearance_required,
            conditions: r.sized("conditions", u64::from(conditions_len))?,
        })
    })
}
