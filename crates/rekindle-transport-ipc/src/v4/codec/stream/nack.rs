//! STREAM_NACK codec.
//!
//! Layout: reason_code (u32) | rejected_chunk_idx (u32) | detail_len (u32)
//! | reserved (4) | detail (UTF-8).

use crate::v4::codec::{decode_exact, write_failure_code, write_u32_len, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamNackPayload {
    pub reason_code: FailureCode,
    pub rejected_chunk_idx: u32,
    pub detail: String,
}

/// Append the STREAM_NACK to `buf`.
///
/// # Errors
///
/// `TooLong` for a detail beyond `u32::MAX` bytes.
pub fn encode(p: &StreamNackPayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    let detail = p.detail.as_bytes();
    buf.reserve(16 + detail.len());
    write_failure_code(buf, p.reason_code);
    buf.extend_from_slice(&p.rejected_chunk_idx.to_le_bytes());
    write_u32_len(buf, "detail", detail.len())?;
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(detail);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_NACK.
pub fn decode(buf: &[u8]) -> Result<StreamNackPayload, CodecError> {
    decode_exact(buf, |r| {
        let reason_code = r.failure_code("reason_code")?;
        let rejected_chunk_idx = r.u32("rejected_chunk_idx")?;
        let detail_len = r.u32("detail_len")?;
        r.reserved("stream_nack_reserved", 4)?;
        let detail = r.text("detail", u64::from(detail_len))?.to_owned();
        Ok(StreamNackPayload { reason_code, rejected_chunk_idx, detail })
    })
}
