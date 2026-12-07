//! STREAM_RESUME codec: the sender continues the transfer it names, and
//! restates what that transfer's STREAM_OPEN announced of it. It states no
//! position: where the transfer continues from is the receiver's to say
//! (STREAM_HELD).
//!
//! Layout (64): transfer_id (16) | total_bytes (u64) | chunk_size (u32) |
//! reserved (4) | content_hash (32).

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::stream::inbound::Announced;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamResumePayload {
    pub transfer_id: uuid::Uuid,
    /// What the transfer's OPEN announced: the receiver continues only a
    /// transfer it holds under the same statement.
    pub announced: Announced,
}

/// Append the STREAM_RESUME to `buf`.
pub fn encode(p: &StreamResumePayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.announced.total_bytes().to_le_bytes());
    buf.extend_from_slice(&p.announced.chunk_size().to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(p.announced.content_hash());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_RESUME, or
/// one restating a transfer no OPEN announces (`total_bytes`).
pub fn decode(buf: &[u8]) -> Result<StreamResumePayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let total_bytes = r.u64("total_bytes")?;
        let chunk_size = r.u32("chunk_size")?;
        r.reserved("resume_reserved", 4)?;
        let content_hash = r.array("content_hash")?;
        let announced = Announced::new(total_bytes, chunk_size, content_hash)
            .ok_or(CodecError::Invalid { field: "total_bytes", value: total_bytes })?;
        Ok(StreamResumePayload { transfer_id, announced })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resume_round_trips_and_restates_only_what_an_open_announces() {
        let resume = StreamResumePayload {
            transfer_id: uuid::Uuid::from_u128(5),
            announced: Announced::new(33, 16, [4; 32]).expect("three chunks"),
        };
        let mut bytes = Vec::new();
        encode(&resume, &mut bytes);
        assert_eq!(bytes.len(), 64);
        assert_eq!(decode(&bytes), Ok(resume));

        // Bytes with no chunk size: no OPEN announces it.
        bytes[24..28].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "total_bytes", value: 33 }));
    }
}
