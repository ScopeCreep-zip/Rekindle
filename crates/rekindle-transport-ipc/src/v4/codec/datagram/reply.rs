//! DATAGRAM_REPLY codec.
//!
//! Layout: message_id (16) | correlation_id (16) | status_phase (u32) |
//! payload_len (u32) | reason_len (u16) | message_len (u16) |
//! conditions_len (u32) | payload | status_reason (UTF-8) | status_message
//! (UTF-8) | conditions.
//!
//! The payload and texts borrow (see `request`).

use crate::v4::codec::{decode_exact, write_u16_len, write_u32_len, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramReplyPayload<'a> {
    pub message_id: uuid::Uuid,
    pub correlation_id: uuid::Uuid,
    pub status_phase: u32,
    pub application_payload: &'a [u8],
    pub status_reason: &'a str,
    pub status_message: &'a str,
    pub conditions: &'a [u8],
}

/// Append the REPLY to `buf`.
///
/// # Errors
///
/// `TooLong` when a field exceeds its length prefix.
pub fn encode(p: &DatagramReplyPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    let reason = p.status_reason.as_bytes();
    let message = p.status_message.as_bytes();
    buf.reserve(48 + p.application_payload.len() + reason.len() + message.len() + p.conditions.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.extend_from_slice(p.correlation_id.as_bytes());
    buf.extend_from_slice(&p.status_phase.to_le_bytes());
    write_u32_len(buf, "application_payload", p.application_payload.len())?;
    write_u16_len(buf, "status_reason", reason.len())?;
    write_u16_len(buf, "status_message", message.len())?;
    write_u32_len(buf, "conditions", p.conditions.len())?;
    buf.extend_from_slice(p.application_payload);
    buf.extend_from_slice(reason);
    buf.extend_from_slice(message);
    buf.extend_from_slice(p.conditions);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REPLY.
pub fn decode(buf: &[u8]) -> Result<DatagramReplyPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let correlation_id = r.uuid("correlation_id")?;
        let status_phase = r.u32("status_phase")?;
        let payload_len = r.u32("payload_len")?;
        let reason_len = r.u16("reason_len")?;
        let message_len = r.u16("message_len")?;
        let conditions_len = r.u32("conditions_len")?;
        Ok(DatagramReplyPayload {
            message_id,
            correlation_id,
            status_phase,
            application_payload: r.sized("application_payload", u64::from(payload_len))?,
            status_reason: r.text("status_reason", u64::from(reason_len))?,
            status_message: r.text("status_message", u64::from(message_len))?,
            conditions: r.sized("conditions", u64::from(conditions_len))?,
        })
    })
}
