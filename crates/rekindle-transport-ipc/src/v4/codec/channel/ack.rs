//! CHANNEL_ACK codec — batched MessageId acknowledgement.
//!
//! Layout: count (u16) | reserved (6) | batch_window_start_ns (u64) |
//! count × MessageId (16 each).

use crate::v4::codec::{decode_exact, write_u16_len, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckPayload {
    pub message_ids: Vec<uuid::Uuid>,
    pub batch_window_start_ns: u64,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one ACK.
pub fn decode(data: &[u8]) -> Result<AckPayload, CodecError> {
    decode_exact(data, |r| {
        let count = r.u16("message_id_count")?;
        r.reserved("ack_reserved", 6)?;
        let batch_window_start_ns = r.u64("batch_window_start_ns")?;
        let message_ids = r.repeated("message_ids", u64::from(count), 16, |r| r.uuid("message_id"))?;
        Ok(AckPayload { message_ids, batch_window_start_ns })
    })
}

/// Append an ACK of `message_ids` to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u16::MAX` ids.
fn write(message_ids: &[uuid::Uuid], batch_window_start_ns: u64, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(16 + message_ids.len() * 16);
    write_u16_len(buf, "message_ids", message_ids.len())?;
    buf.extend_from_slice(&[0u8; 6]);
    buf.extend_from_slice(&batch_window_start_ns.to_le_bytes());
    for id in message_ids {
        buf.extend_from_slice(id.as_bytes());
    }
    Ok(())
}

/// Append the ACK to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u16::MAX` ids.
pub fn encode(p: &AckPayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    write(&p.message_ids, p.batch_window_start_ns, buf)
}

/// Append an ACK of one MessageId to `buf`.
pub fn encode_single(message_id: uuid::Uuid, buf: &mut Vec<u8>) {
    write(&[message_id], 0, buf).expect("one id fits a u16 count");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ack_of_one_id_is_an_ack_of_a_batch_of_one() {
        let id = uuid::Uuid::from_bytes([3; 16]);
        let (mut single, mut batch) = (Vec::new(), Vec::new());
        encode_single(id, &mut single);
        encode(&AckPayload { message_ids: vec![id], batch_window_start_ns: 0 }, &mut batch).unwrap();
        assert_eq!(single, batch);
    }

    #[test]
    fn an_ack_round_trips_and_a_count_beyond_the_payload_is_refused() {
        let ack = AckPayload { message_ids: vec![uuid::Uuid::from_bytes([7; 16])], batch_window_start_ns: 9 };
        let mut bytes = Vec::new();
        encode(&ack, &mut bytes).unwrap();
        assert_eq!(decode(&bytes), Ok(ack));
        let mut forged = bytes.clone();
        forged[0..2].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(matches!(decode(&forged), Err(CodecError::Truncated { field: "message_ids", .. })));
        let mut trailing = bytes;
        trailing.push(0);
        assert_eq!(decode(&trailing), Err(CodecError::Trailing { remaining: 1 }));
    }
}
