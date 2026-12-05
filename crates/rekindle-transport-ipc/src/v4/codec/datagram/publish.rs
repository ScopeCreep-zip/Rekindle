//! DATAGRAM_PUBLISH codec.
//!
//! Layout: message_id (16) | topic_hash (32) | event_seq (u32) |
//! payload_len (u32) | event_timestamp_ns (u64) | sender_clearance (u8) |
//! reserved (3) | conditions_len (u32) | payload | conditions.
//!
//! The payload borrows (see `request`).

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramPublishPayload<'a> {
    pub message_id: uuid::Uuid,
    pub topic_hash: [u8; 32],
    pub event_seq: u32,
    pub event_timestamp_ns: u64,
    pub sender_clearance: Clearance,
    pub application_payload: &'a [u8],
    pub conditions: &'a [u8],
}

/// Append the PUBLISH to `buf`.
///
/// # Errors
///
/// `TooLong` for a payload or conditions beyond `u32::MAX` bytes.
pub fn encode(p: &DatagramPublishPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(72 + p.application_payload.len() + p.conditions.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.extend_from_slice(&p.topic_hash);
    buf.extend_from_slice(&p.event_seq.to_le_bytes());
    write_u32_len(buf, "application_payload", p.application_payload.len())?;
    buf.extend_from_slice(&p.event_timestamp_ns.to_le_bytes());
    buf.push(p.sender_clearance as u8);
    buf.extend_from_slice(&[0u8; 3]);
    write_u32_len(buf, "conditions", p.conditions.len())?;
    buf.extend_from_slice(p.application_payload);
    buf.extend_from_slice(p.conditions);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one PUBLISH.
pub fn decode(buf: &[u8]) -> Result<DatagramPublishPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let topic_hash = r.array("topic_hash")?;
        let event_seq = r.u32("event_seq")?;
        let payload_len = r.u32("payload_len")?;
        let event_timestamp_ns = r.u64("event_timestamp_ns")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        r.reserved("publish_reserved", 3)?;
        let conditions_len = r.u32("conditions_len")?;
        Ok(DatagramPublishPayload {
            message_id,
            topic_hash,
            event_seq,
            event_timestamp_ns,
            sender_clearance,
            application_payload: r.sized("application_payload", u64::from(payload_len))?,
            conditions: r.sized("conditions", u64::from(conditions_len))?,
        })
    })
}
