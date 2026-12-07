//! STREAM_REFERENCE codec.
//!
//! Layout (64): transfer_id (16) | content_hash (32) | total_bytes (u64) |
//! sender_clearance (u8) | reserved (7).
//!
//! A reference offers a transfer by naming its content: the receiving
//! application answers whether it already holds content of that address
//! and size. The address is the applications' own: the transport carries
//! it and gives it no meaning.

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamReferencePayload {
    pub transfer_id: uuid::Uuid,
    pub content_hash: [u8; 32],
    pub total_bytes: u64,
    pub sender_clearance: Clearance,
}

/// Append the STREAM_REFERENCE to `buf`.
pub fn encode(p: &StreamReferencePayload, buf: &mut Vec<u8>) {
    buf.reserve(64);
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.content_hash);
    buf.extend_from_slice(&p.total_bytes.to_le_bytes());
    buf.push(p.sender_clearance as u8);
    buf.extend_from_slice(&[0u8; 7]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_REFERENCE.
pub fn decode(buf: &[u8]) -> Result<StreamReferencePayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let content_hash = r.array("content_hash")?;
        let total_bytes = r.u64("total_bytes")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        r.reserved("reference_reserved", 7)?;
        Ok(StreamReferencePayload { transfer_id, content_hash, total_bytes, sender_clearance })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_round_trips() {
        let reference = StreamReferencePayload {
            transfer_id: uuid::Uuid::from_u128(4),
            content_hash: [9; 32],
            total_bytes: 1 << 33,
            sender_clearance: Clearance::Internal,
        };
        let mut bytes = Vec::new();
        encode(&reference, &mut bytes);
        assert_eq!((bytes.len(), decode(&bytes)), (64, Ok(reference)));
        bytes[57] = 1;
        assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "reference_reserved" }));
    }
}
