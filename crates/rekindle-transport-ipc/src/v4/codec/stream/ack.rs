//! STREAM_ACK codec.
//!
//! Layout (64): transfer_id (16) | ack_byte_count (u64) | ack_chunk_count
//! (u32) | reserved (4) | audit_link (32).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamAckPayload {
    pub transfer_id: uuid::Uuid,
    pub ack_byte_count: u64,
    pub ack_chunk_count: u32,
    pub audit_link: [u8; 32],
}

/// Append the STREAM_ACK to `buf`.
pub fn encode(p: &StreamAckPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.ack_byte_count.to_le_bytes());
    buf.extend_from_slice(&p.ack_chunk_count.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&p.audit_link);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_ACK.
pub fn decode(buf: &[u8]) -> Result<StreamAckPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let ack_byte_count = r.u64("ack_byte_count")?;
        let ack_chunk_count = r.u32("ack_chunk_count")?;
        r.reserved("stream_ack_reserved", 4)?;
        Ok(StreamAckPayload { transfer_id, ack_byte_count, ack_chunk_count, audit_link: r.array("audit_link")? })
    })
}
