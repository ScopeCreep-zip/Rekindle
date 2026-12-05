//! STREAM_RESET codec.
//!
//! Layout (8): reason_code (u32) | reserved (4).

use crate::v4::codec::{decode_exact, write_failure_code, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamResetPayload {
    pub reason_code: FailureCode,
}

/// Append the STREAM_RESET to `buf`.
pub fn encode(p: &StreamResetPayload, buf: &mut Vec<u8>) {
    write_failure_code(buf, p.reason_code);
    buf.extend_from_slice(&[0u8; 4]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_RESET.
pub fn decode(buf: &[u8]) -> Result<StreamResetPayload, CodecError> {
    decode_exact(buf, |r| {
        let reason_code = r.failure_code("reason_code")?;
        r.reserved("reset_reserved", 4)?;
        Ok(StreamResetPayload { reason_code })
    })
}
