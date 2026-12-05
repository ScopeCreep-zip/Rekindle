//! DATAGRAM_REJECT codec.
//!
//! Layout: reason_code (u32) | detail_len (u32) | rejected_message_id (16) |
//! detail (UTF-8).

use crate::v4::codec::{decode_exact, write_failure_code, write_u32_len, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatagramRejectPayload {
    pub reason_code: FailureCode,
    pub rejected_message_id: uuid::Uuid,
    pub detail: String,
}

/// Append the REJECT to `buf`.
///
/// # Errors
///
/// `TooLong` for a detail beyond `u32::MAX` bytes.
pub fn encode(p: &DatagramRejectPayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    let detail = p.detail.as_bytes();
    buf.reserve(24 + detail.len());
    write_failure_code(buf, p.reason_code);
    write_u32_len(buf, "detail", detail.len())?;
    buf.extend_from_slice(p.rejected_message_id.as_bytes());
    buf.extend_from_slice(detail);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REJECT.
pub fn decode(buf: &[u8]) -> Result<DatagramRejectPayload, CodecError> {
    decode_exact(buf, |r| {
        let reason_code = r.failure_code("reason_code")?;
        let detail_len = r.u32("detail_len")?;
        let rejected_message_id = r.uuid("rejected_message_id")?;
        let detail = r.text("detail", u64::from(detail_len))?.to_owned();
        Ok(DatagramRejectPayload { reason_code, rejected_message_id, detail })
    })
}
