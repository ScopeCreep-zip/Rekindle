//! STREAM_FAULT codec.
//!
//! Layout: fault_code (u32) | fault_payload (the rest).

use crate::v4::codec::{decode_exact, CodecError};

/// A STREAM_FAULT; `fault_payload` borrows from the frame it was decoded
/// from, or from the sender's own bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFaultPayload<'a> {
    pub fault_code: u32,
    pub fault_payload: &'a [u8],
}

/// Append the STREAM_FAULT to `buf`.
pub fn encode(p: &StreamFaultPayload<'_>, buf: &mut Vec<u8>) {
    buf.reserve(4 + p.fault_payload.len());
    buf.extend_from_slice(&p.fault_code.to_le_bytes());
    buf.extend_from_slice(p.fault_payload);
}

/// # Errors
///
/// `Truncated` for a payload shorter than its fault code.
pub fn decode(buf: &[u8]) -> Result<StreamFaultPayload<'_>, CodecError> {
    decode_exact(buf, |r| Ok(StreamFaultPayload { fault_code: r.u32("fault_code")?, fault_payload: r.rest() }))
}
