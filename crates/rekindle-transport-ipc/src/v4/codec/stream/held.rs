//! STREAM_HELD codec: what the receiver holds of the transfer it names,
//! and for how long it keeps it. The receiver's answer to a STREAM_CANCEL
//! (the transfer is suspended there) and to a STREAM_RESUME it takes (the
//! transfer is open again, and its sender continues from here).
//!
//! Layout (32): transfer_id (16) | bytes (u64) | chunks (u32) |
//! kept_for_ms (u32).

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::stream::resume::Held;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamHeldPayload {
    pub transfer_id: uuid::Uuid,
    pub held: Held,
}

/// Append the STREAM_HELD to `buf`.
pub fn encode(p: &StreamHeldPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.held.bytes.to_le_bytes());
    buf.extend_from_slice(&p.held.chunks.to_le_bytes());
    buf.extend_from_slice(&p.held.kept_for_ms.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_HELD.
pub fn decode(buf: &[u8]) -> Result<StreamHeldPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let bytes = r.u64("bytes")?;
        let chunks = r.u32("chunks")?;
        let kept_for_ms = r.u32("kept_for_ms")?;
        Ok(StreamHeldPayload { transfer_id, held: Held { chunks, bytes, kept_for_ms } })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_of_what_is_held_round_trips() {
        let stated = StreamHeldPayload {
            transfer_id: uuid::Uuid::from_u128(3),
            held: Held { chunks: 7, bytes: 7 * 4096, kept_for_ms: 300_000 },
        };
        let mut bytes = Vec::new();
        encode(&stated, &mut bytes);
        assert_eq!(bytes.len(), 32);
        assert_eq!(decode(&bytes), Ok(stated));
        assert!(decode(&bytes[..31]).is_err());
    }
}
