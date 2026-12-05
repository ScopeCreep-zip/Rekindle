//! CHANNEL_ERROR codec.
//!
//! Layout: code (u32 failure code) | message_len (u32) | message (UTF-8).

use crate::v4::codec::{decode_exact, write_failure_code, write_u32_len, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorPayload {
    pub code: FailureCode,
    pub message: String,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one ERROR with a known
/// failure code and a UTF-8 message.
pub fn decode(data: &[u8]) -> Result<ErrorPayload, CodecError> {
    decode_exact(data, |r| {
        let code = r.failure_code("code")?;
        let len = r.u32("message_len")?;
        let message = r.text("message", u64::from(len))?.to_owned();
        Ok(ErrorPayload { code, message })
    })
}

/// Append the ERROR to `buf`.
///
/// # Errors
///
/// `TooLong` for a message beyond `u32::MAX` bytes.
pub fn encode(p: &ErrorPayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    let message = p.message.as_bytes();
    buf.reserve(8 + message.len());
    write_failure_code(buf, p.code);
    write_u32_len(buf, "message", message.len())?;
    buf.extend_from_slice(message);
    Ok(())
}
