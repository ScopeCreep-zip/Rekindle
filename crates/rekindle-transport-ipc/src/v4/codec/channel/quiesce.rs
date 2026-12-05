//! CHANNEL_QUIESCE / QUIESCE_ACK / RESUME / RESUME_ACK codec.
//!
//! Layout (16): duration_ms (u64) | reason (u32: zero for none, else a
//! failure code) | reserved (4).

use crate::v4::codec::{decode_exact, write_reason, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuiescePayload {
    pub duration_ms: u64,
    /// Why the sender quiesces, when a failure prompts it.
    pub reason: Option<FailureCode>,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one QUIESCE, or whose
/// reason is no failure code.
pub fn decode(data: &[u8]) -> Result<QuiescePayload, CodecError> {
    decode_exact(data, |r| {
        let duration_ms = r.u64("duration_ms")?;
        let reason = r.reason("reason")?;
        r.reserved("quiesce_reserved", 4)?;
        Ok(QuiescePayload { duration_ms, reason })
    })
}

/// Append the QUIESCE (or its ACK, RESUME, RESUME_ACK) to `buf`.
pub fn encode(p: &QuiescePayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.duration_ms.to_le_bytes());
    write_reason(buf, p.reason);
    buf.extend_from_slice(&[0u8; 4]);
}
