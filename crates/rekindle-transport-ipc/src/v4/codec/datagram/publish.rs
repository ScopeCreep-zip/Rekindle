//! DATAGRAM_PUBLISH codec.
//!
//! Layout: message_id (16) | topic_hash (32) | event_timestamp_ns (u64) |
//! event_seq (u32) | sender_clearance (u8) | reserved (3) | payload (the
//! rest).
//!
//! The payload borrows and runs to the frame's end (see `request`). An
//! event carries no conditions: a subscription's are evaluated where the
//! event is published (`topics::Publisher`), and one they refuse is never
//! sent.

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramPublishPayload<'a> {
    pub message_id: uuid::Uuid,
    pub topic_hash: [u8; 32],
    pub event_seq: u32,
    pub event_timestamp_ns: u64,
    pub sender_clearance: Clearance,
    pub application_payload: &'a [u8],
}

/// The bytes before the payload.
const HEAD_LEN: usize = 64;

/// Append the PUBLISH to `buf`.
pub fn encode(p: &DatagramPublishPayload<'_>, buf: &mut Vec<u8>) {
    buf.reserve(HEAD_LEN + p.application_payload.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.extend_from_slice(&p.topic_hash);
    buf.extend_from_slice(&p.event_timestamp_ns.to_le_bytes());
    buf.extend_from_slice(&p.event_seq.to_le_bytes());
    buf.push(p.sender_clearance as u8);
    buf.extend_from_slice(&[0u8; 3]);
    buf.extend_from_slice(p.application_payload);
}

/// # Errors
///
/// A `CodecError` for a payload shorter than a PUBLISH's head, with an
/// unknown clearance, or with a reserved byte set.
pub fn decode(buf: &[u8]) -> Result<DatagramPublishPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let topic_hash = r.array("topic_hash")?;
        let event_timestamp_ns = r.u64("event_timestamp_ns")?;
        let event_seq = r.u32("event_seq")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        r.reserved("publish_reserved", 3)?;
        Ok(DatagramPublishPayload {
            message_id,
            topic_hash,
            event_seq,
            event_timestamp_ns,
            sender_clearance,
            application_payload: r.rest(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_publish_round_trips_and_its_head_is_checked() {
        let publish = DatagramPublishPayload {
            message_id: uuid::Uuid::from_u128(3),
            topic_hash: [7; 32],
            event_seq: 11,
            event_timestamp_ns: 1 << 40,
            sender_clearance: Clearance::Internal,
            application_payload: b"event",
        };
        let mut bytes = Vec::new();
        encode(&publish, &mut bytes);
        assert_eq!(bytes.len(), HEAD_LEN + 5);
        assert_eq!(decode(&bytes), Ok(publish));
        assert!(matches!(decode(&bytes[..HEAD_LEN - 1]), Err(CodecError::Truncated { .. })));
        bytes[HEAD_LEN - 1] = 1;
        assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "publish_reserved" }));
    }
}
