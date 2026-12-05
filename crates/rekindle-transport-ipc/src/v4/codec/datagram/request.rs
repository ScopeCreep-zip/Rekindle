//! DATAGRAM_REQUEST codec.
//!
//! Layout: message_id (16) | reply_timeout_ms (u32) | sender_clearance (u8)
//! | reserved (3) | payload_len (u32) | conditions_len (u32) | payload |
//! conditions.
//!
//! The payload borrows: a decode points into the frame's plaintext and an
//! encode reads the caller's bytes, so neither copies the application's
//! payload to build this struct.

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramRequestPayload<'a> {
    pub message_id: uuid::Uuid,
    pub reply_timeout_ms: u32,
    pub sender_clearance: Clearance,
    pub application_payload: &'a [u8],
    pub conditions: &'a [u8],
}

/// Append the REQUEST to `buf`.
///
/// # Errors
///
/// `TooLong` for a payload or conditions beyond `u32::MAX` bytes.
pub fn encode(p: &DatagramRequestPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(32 + p.application_payload.len() + p.conditions.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.extend_from_slice(&p.reply_timeout_ms.to_le_bytes());
    buf.push(p.sender_clearance as u8);
    buf.extend_from_slice(&[0u8; 3]);
    write_u32_len(buf, "application_payload", p.application_payload.len())?;
    write_u32_len(buf, "conditions", p.conditions.len())?;
    buf.extend_from_slice(p.application_payload);
    buf.extend_from_slice(p.conditions);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REQUEST.
pub fn decode(buf: &[u8]) -> Result<DatagramRequestPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let reply_timeout_ms = r.u32("reply_timeout_ms")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        r.reserved("request_reserved", 3)?;
        let payload_len = r.u32("payload_len")?;
        let conditions_len = r.u32("conditions_len")?;
        Ok(DatagramRequestPayload {
            message_id,
            reply_timeout_ms,
            sender_clearance,
            application_payload: r.sized("application_payload", u64::from(payload_len))?,
            conditions: r.sized("conditions", u64::from(conditions_len))?,
        })
    })
}
