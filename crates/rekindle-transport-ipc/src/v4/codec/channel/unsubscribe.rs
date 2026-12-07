//! CHANNEL_UNSUBSCRIBE / UNSUBSCRIBE_ACK codec.
//!
//! UNSUBSCRIBE: subscription_id (16) | topic_count (u32) | reserved (4) |
//! topic_count × topic_hash (32). UNSUBSCRIBE_ACK: subscription_id (16).
//!
//! An UNSUBSCRIBE naming topics ends the subscription's interest in
//! those; one naming none ends the subscription.

use crate::v4::codec::{decode_exact, write_u32_len, CodecError, HashList};

/// An UNSUBSCRIBE; its hashes borrow (`HashList`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsubscribePayload<'a> {
    pub subscription_id: uuid::Uuid,
    pub topic_hashes: HashList<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsubscribeAckPayload {
    pub subscription_id: uuid::Uuid,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one UNSUBSCRIBE.
pub fn decode(data: &[u8]) -> Result<UnsubscribePayload<'_>, CodecError> {
    decode_exact(data, |r| {
        let subscription_id = r.uuid("subscription_id")?;
        let count = r.u32("topic_count")?;
        r.reserved("unsubscribe_reserved", 4)?;
        let topic_hashes = r.hashes("topic_hashes", count)?;
        Ok(UnsubscribePayload { subscription_id, topic_hashes })
    })
}

/// Append the UNSUBSCRIBE to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u32::MAX` topic hashes.
pub fn encode(p: &UnsubscribePayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    let hashes = p.topic_hashes.as_bytes();
    buf.reserve(24 + hashes.len());
    buf.extend_from_slice(p.subscription_id.as_bytes());
    write_u32_len(buf, "topic_hashes", p.topic_hashes.len())?;
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(hashes);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsubscribe_round_trips_with_and_without_topics() {
        let topics = [[4; 32], [6; 32]];
        for topic_hashes in [HashList::of(&topics), HashList::default()] {
            let unsubscribe = UnsubscribePayload { subscription_id: uuid::Uuid::from_bytes([1; 16]), topic_hashes };
            let mut bytes = Vec::new();
            encode(&unsubscribe, &mut bytes).unwrap();
            assert_eq!(decode(&bytes), Ok(unsubscribe));
        }
    }
}
