//! DATAGRAM_NOTIFY codec.
//!
//! Layout: message_id (16) | sender_clearance (u8) | body carrier (u8) |
//! reserved (2) | body (the rest).
//!
//! The body is the notification's payload, in the frame or in a transfer
//! the frame names (`super::Body`; see `request`).

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::clearance::Clearance;

use super::Body;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramNotifyPayload<'a> {
    pub message_id: uuid::Uuid,
    pub sender_clearance: Clearance,
    /// The application's payload, or the transfer it is in.
    pub body: Body<'a>,
}

/// The bytes before the body.
const HEAD_LEN: usize = 20;

/// Append the NOTIFY to `buf`.
pub fn encode(p: &DatagramNotifyPayload<'_>, buf: &mut Vec<u8>) {
    buf.reserve(HEAD_LEN + p.body.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.push(p.sender_clearance as u8);
    buf.push(p.body.carrier());
    buf.extend_from_slice(&[0u8; 2]);
    p.body.write(buf);
}

/// # Errors
///
/// A `CodecError` for a payload shorter than a NOTIFY's head, with an
/// unknown clearance or body carrier, with a reserved byte set, or whose
/// body is a transfer's id and is not exactly one.
pub fn decode(buf: &[u8]) -> Result<DatagramNotifyPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        let carrier = r.u8("body_carrier")?;
        r.reserved("notify_reserved", 2)?;
        Ok(DatagramNotifyPayload { message_id, sender_clearance, body: Body::read(carrier, r)? })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notify_round_trips_and_its_head_is_checked() {
        for body in [Body::Inline(b"tell"), Body::Transfer(uuid::Uuid::from_u128(11))] {
            let notify = DatagramNotifyPayload { message_id: uuid::Uuid::from_u128(9), sender_clearance: Clearance::Public, body };
            let mut bytes = Vec::new();
            encode(&notify, &mut bytes);
            assert_eq!(decode(&bytes), Ok(notify));
            assert!(matches!(decode(&bytes[..HEAD_LEN - 1]), Err(CodecError::Truncated { .. })));
            bytes[16] = 0x7F;
            assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "sender_clearance", value: 0x7F }));
        }
    }
}
