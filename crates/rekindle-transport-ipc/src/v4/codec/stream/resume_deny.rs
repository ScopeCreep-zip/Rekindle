//! STREAM_RESUME_DENY codec.
//!
//! Layout (24): transfer_id (16) | reason_code (u32) | reserved (4).

use crate::v4::codec::{decode_exact, write_failure_code, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamResumeDenyPayload {
    pub transfer_id: uuid::Uuid,
    pub reason_code: FailureCode,
}

/// Append the RESUME_DENY to `buf`.
pub fn encode(p: &StreamResumeDenyPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    write_failure_code(buf, p.reason_code);
    buf.extend_from_slice(&[0u8; 4]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one RESUME_DENY.
pub fn decode(buf: &[u8]) -> Result<StreamResumeDenyPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let reason_code = r.failure_code("reason_code")?;
        r.reserved("resume_deny_reserved", 4)?;
        Ok(StreamResumeDenyPayload { transfer_id, reason_code })
    })
}
