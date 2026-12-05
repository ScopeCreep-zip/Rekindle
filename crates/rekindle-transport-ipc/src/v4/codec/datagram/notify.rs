//! DATAGRAM_NOTIFY codec.
//!
//! Layout: message_id (16) | sender_clearance (u8) | reserved (3) |
//! payload_len (u32) | payload.
//!
//! The payload borrows (see `request`).

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramNotifyPayload<'a> {
    pub message_id: uuid::Uuid,
    pub sender_clearance: Clearance,
    pub application_payload: &'a [u8],
}

/// Append the NOTIFY to `buf`.
///
/// # Errors
///
/// `TooLong` for a payload beyond `u32::MAX` bytes.
pub fn encode(p: &DatagramNotifyPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(24 + p.application_payload.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.push(p.sender_clearance as u8);
    buf.extend_from_slice(&[0u8; 3]);
    write_u32_len(buf, "application_payload", p.application_payload.len())?;
    buf.extend_from_slice(p.application_payload);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one NOTIFY.
pub fn decode(buf: &[u8]) -> Result<DatagramNotifyPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        r.reserved("notify_reserved", 3)?;
        let payload_len = r.u32("payload_len")?;
        Ok(DatagramNotifyPayload {
            message_id,
            sender_clearance,
            application_payload: r.sized("application_payload", u64::from(payload_len))?,
        })
    })
}
