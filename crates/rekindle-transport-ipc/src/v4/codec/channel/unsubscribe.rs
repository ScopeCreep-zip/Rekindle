//! CHANNEL_UNSUBSCRIBE / UNSUBSCRIBE_ACK codec.
//!
//! UNSUBSCRIBE: subscription_id (16) | topic_count (u32) | reserved (4) |
//! topic_count × topic_hash (32). UNSUBSCRIBE_ACK: subscription_id (16).

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsubscribePayload {
    pub subscription_id: uuid::Uuid,
    pub topic_hashes: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsubscribeAckPayload {
    pub subscription_id: uuid::Uuid,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one UNSUBSCRIBE.
pub fn decode(data: &[u8]) -> Result<UnsubscribePayload, CodecError> {
    decode_exact(data, |r| {
        let subscription_id = r.uuid("subscription_id")?;
        let count = r.u32("topic_count")?;
        r.reserved("unsubscribe_reserved", 4)?;
        let topic_hashes = r.repeated("topic_hashes", u64::from(count), 32, |r| r.array("topic_hash"))?;
        Ok(UnsubscribePayload { subscription_id, topic_hashes })
    })
}

/// Append the UNSUBSCRIBE to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u32::MAX` topic hashes.
pub fn encode(p: &UnsubscribePayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(24 + p.topic_hashes.len() * 32);
    buf.extend_from_slice(p.subscription_id.as_bytes());
    write_u32_len(buf, "topic_hashes", p.topic_hashes.len())?;
    buf.extend_from_slice(&[0u8; 4]);
    for hash in &p.topic_hashes {
        buf.extend_from_slice(hash);
    }
    Ok(())
}

/// Append the UNSUBSCRIBE_ACK to `buf`.
pub fn encode_ack(p: &UnsubscribeAckPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.subscription_id.as_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly 16 bytes.
pub fn decode_ack(data: &[u8]) -> Result<UnsubscribeAckPayload, CodecError> {
    decode_exact(data, |r| Ok(UnsubscribeAckPayload { subscription_id: r.uuid("subscription_id")? }))
}
