//! CHANNEL_SUBSCRIBE / SUBSCRIBE_ACK codec.
//!
//! SUBSCRIBE: subscription_id (16) | topic_count (u32) | conditions_len
//! (u32) | topic_count × [topic_hash (32) | topic_len (u16) | topic] |
//! conditions.
//!
//! SUBSCRIBE_ACK: subscription_id (16) | accepted_count (u32) | reserved (4)
//! | accepted_count × topic_hash (32).

use crate::v4::codec::{decode_exact, write_u16_len, write_u32_len, CodecError};

/// A SUBSCRIBE; its topic strings and conditions borrow from the frame it
/// was decoded from, or from the sender's own bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribePayload<'a> {
    pub subscription_id: uuid::Uuid,
    pub topics: Vec<TopicEntry<'a>>,
    pub conditions: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopicEntry<'a> {
    pub topic_hash: [u8; 32],
    pub topic_string: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeAckPayload {
    pub subscription_id: uuid::Uuid,
    pub accepted_hashes: Vec<[u8; 32]>,
}

/// The smallest encoded topic entry: its hash and an empty topic.
const MIN_TOPIC_LEN: usize = 34;

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one SUBSCRIBE.
pub fn decode(data: &[u8]) -> Result<SubscribePayload<'_>, CodecError> {
    decode_exact(data, |r| {
        let subscription_id = r.uuid("subscription_id")?;
        let topic_count = r.u32("topic_count")?;
        let conditions_len = r.u32("conditions_len")?;
        let topics = r.repeated("topics", u64::from(topic_count), MIN_TOPIC_LEN, |r| {
            let topic_hash = r.array("topic_hash")?;
            let len = r.u16("topic_len")?;
            Ok(TopicEntry { topic_hash, topic_string: r.sized("topic", u64::from(len))? })
        })?;
        let conditions = r.sized("conditions", u64::from(conditions_len))?;
        Ok(SubscribePayload { subscription_id, topics, conditions })
    })
}

/// Append the SUBSCRIBE to `buf`.
///
/// # Errors
///
/// `TooLong` when a count, a topic or the conditions exceed their prefix.
pub fn encode(p: &SubscribePayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.extend_from_slice(p.subscription_id.as_bytes());
    write_u32_len(buf, "topics", p.topics.len())?;
    write_u32_len(buf, "conditions", p.conditions.len())?;
    for topic in &p.topics {
        buf.extend_from_slice(&topic.topic_hash);
        write_u16_len(buf, "topic", topic.topic_string.len())?;
        buf.extend_from_slice(topic.topic_string);
    }
    buf.extend_from_slice(p.conditions);
    Ok(())
}

/// Append the SUBSCRIBE_ACK to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u32::MAX` accepted hashes.
pub fn encode_ack(p: &SubscribeAckPayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(24 + p.accepted_hashes.len() * 32);
    buf.extend_from_slice(p.subscription_id.as_bytes());
    write_u32_len(buf, "accepted_hashes", p.accepted_hashes.len())?;
    buf.extend_from_slice(&[0u8; 4]);
    for hash in &p.accepted_hashes {
        buf.extend_from_slice(hash);
    }
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one SUBSCRIBE_ACK.
pub fn decode_ack(data: &[u8]) -> Result<SubscribeAckPayload, CodecError> {
    decode_exact(data, |r| {
        let subscription_id = r.uuid("subscription_id")?;
        let count = r.u32("accepted_count")?;
        r.reserved("subscribe_ack_reserved", 4)?;
        let accepted_hashes = r.repeated("accepted_hashes", u64::from(count), 32, |r| r.array("accepted_hash"))?;
        Ok(SubscribeAckPayload { subscription_id, accepted_hashes })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subscribe() -> SubscribePayload<'static> {
        SubscribePayload {
            subscription_id: uuid::Uuid::from_bytes([1; 16]),
            topics: vec![TopicEntry { topic_hash: [2; 32], topic_string: b"events" }],
            conditions: &[3, 4],
        }
    }

    fn encoded(subscribe: &SubscribePayload<'_>) -> Result<Vec<u8>, CodecError> {
        let mut buf = Vec::new();
        encode(subscribe, &mut buf).map(|()| buf)
    }

    #[test]
    fn a_subscribe_and_its_ack_round_trip() {
        assert_eq!(decode(&encoded(&subscribe()).unwrap()), Ok(subscribe()));
        let ack = SubscribeAckPayload { subscription_id: uuid::Uuid::from_bytes([1; 16]), accepted_hashes: vec![[2; 32]] };
        let mut bytes = Vec::new();
        encode_ack(&ack, &mut bytes).unwrap();
        assert_eq!(decode_ack(&bytes), Ok(ack));
    }

    #[test]
    fn truncated_conditions_are_refused_not_dropped() {
        let bytes = encoded(&subscribe()).unwrap();
        assert!(matches!(
            decode(&bytes[..bytes.len() - 1]),
            Err(CodecError::Truncated { field: "conditions", .. })
        ));
    }

    #[test]
    fn a_topic_too_long_for_its_prefix_is_refused() {
        let topic = vec![b'x'; usize::from(u16::MAX) + 1];
        let mut long = subscribe();
        long.topics[0].topic_string = &topic;
        assert!(matches!(encoded(&long), Err(CodecError::TooLong { field: "topic", .. })));
    }
}
