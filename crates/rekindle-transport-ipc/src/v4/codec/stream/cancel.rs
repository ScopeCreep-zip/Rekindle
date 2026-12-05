//! STREAM_CANCEL and STREAM_CANCEL_ACK codec: both carry how far the
//! stream got; the frame kind tells them apart.
//!
//! Layout (32): transfer_id (16) | bytes_through (u64) | chunks_through
//! (u32) | reserved (4).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCancelPayload {
    pub transfer_id: uuid::Uuid,
    pub bytes_through: u64,
    pub chunks_through: u32,
}

/// Append the CANCEL or CANCEL_ACK to `buf`.
pub fn encode(p: &StreamCancelPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.bytes_through.to_le_bytes());
    buf.extend_from_slice(&p.chunks_through.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one CANCEL or
/// CANCEL_ACK.
pub fn decode(buf: &[u8]) -> Result<StreamCancelPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let bytes_through = r.u64("bytes_through")?;
        let chunks_through = r.u32("chunks_through")?;
        r.reserved("cancel_reserved", 4)?;
        Ok(StreamCancelPayload { transfer_id, bytes_through, chunks_through })
    })
}
