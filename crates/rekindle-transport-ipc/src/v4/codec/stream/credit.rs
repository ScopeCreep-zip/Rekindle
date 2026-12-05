//! STREAM_CREDIT codec.
//!
//! Layout (16): bytes (u32) | chunks (u32) | generation (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCreditPayload {
    pub bytes: u32,
    pub chunks: u32,
    pub generation: u64,
}

/// Append the STREAM_CREDIT to `buf`.
pub fn encode(p: &StreamCreditPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.bytes.to_le_bytes());
    buf.extend_from_slice(&p.chunks.to_le_bytes());
    buf.extend_from_slice(&p.generation.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_CREDIT.
pub fn decode(buf: &[u8]) -> Result<StreamCreditPayload, CodecError> {
    decode_exact(buf, |r| {
        Ok(StreamCreditPayload { bytes: r.u32("bytes")?, chunks: r.u32("chunks")?, generation: r.u64("generation")? })
    })
}
