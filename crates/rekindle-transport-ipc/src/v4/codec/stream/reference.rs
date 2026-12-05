//! STREAM_REFERENCE codec.
//!
//! Layout (104): transfer_id (16) | content_hash (32) |
//! expected_total_bytes (u64) | expected_chunk_count (u32) | reference_kind
//! (u8) | sender_clearance (u8) | reserved (2) | prefix_byte_count (u64) |
//! prefix_content_hash (32).

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamReferencePayload {
    pub transfer_id: uuid::Uuid,
    pub content_hash: [u8; 32],
    pub expected_total_bytes: u64,
    pub expected_chunk_count: u32,
    pub reference_kind: u8,
    pub sender_clearance: Clearance,
    pub prefix_byte_count: u64,
    pub prefix_content_hash: [u8; 32],
}

/// Append the STREAM_REFERENCE to `buf`.
pub fn encode(p: &StreamReferencePayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.content_hash);
    buf.extend_from_slice(&p.expected_total_bytes.to_le_bytes());
    buf.extend_from_slice(&p.expected_chunk_count.to_le_bytes());
    buf.push(p.reference_kind);
    buf.push(p.sender_clearance as u8);
    buf.extend_from_slice(&[0u8; 2]);
    buf.extend_from_slice(&p.prefix_byte_count.to_le_bytes());
    buf.extend_from_slice(&p.prefix_content_hash);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_REFERENCE.
pub fn decode(buf: &[u8]) -> Result<StreamReferencePayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let content_hash = r.array("content_hash")?;
        let expected_total_bytes = r.u64("expected_total_bytes")?;
        let expected_chunk_count = r.u32("expected_chunk_count")?;
        let reference_kind = r.u8("reference_kind")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        r.reserved("reference_reserved", 2)?;
        Ok(StreamReferencePayload {
            transfer_id,
            content_hash,
            expected_total_bytes,
            expected_chunk_count,
            reference_kind,
            sender_clearance,
            prefix_byte_count: r.u64("prefix_byte_count")?,
            prefix_content_hash: r.array("prefix_content_hash")?,
        })
    })
}
