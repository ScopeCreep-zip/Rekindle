//! DATAGRAM_REQUEST codec.
//!
//! Layout: message_id (16) | reply_timeout_ms (u32) | sender_clearance (u8)
//! | body carrier (u8) | reserved (2) | body (the rest).
//!
//! The body is the request's payload, in the frame or in a transfer the
//! frame names (`super::Body`). In the frame it borrows: a decode points
//! into the frame's plaintext and an encode reads the caller's bytes, so
//! neither copies the application's payload to build this struct. It runs
//! to the frame's end, so it has no length of its own to disagree with the
//! frame's: a frame too large is refused where every frame is, against its
//! lane's bound (`wire::outbound::OutboundSender`).

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::clearance::Clearance;

use super::Body;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramRequestPayload<'a> {
    pub message_id: uuid::Uuid,
    pub reply_timeout_ms: u32,
    pub sender_clearance: Clearance,
    /// The application's payload, or the transfer it is in.
    pub body: Body<'a>,
}

/// The bytes before the body.
const HEAD_LEN: usize = 24;

/// Append the REQUEST to `buf`.
pub fn encode(p: &DatagramRequestPayload<'_>, buf: &mut Vec<u8>) {
    buf.reserve(HEAD_LEN + p.body.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.extend_from_slice(&p.reply_timeout_ms.to_le_bytes());
    buf.push(p.sender_clearance as u8);
    buf.push(p.body.carrier());
    buf.extend_from_slice(&[0u8; 2]);
    p.body.write(buf);
}

/// # Errors
///
/// A `CodecError` for a payload shorter than a REQUEST's head, with an
/// unknown clearance or body carrier, with a reserved byte set, or whose
/// body is a transfer's id and is not exactly one.
pub fn decode(buf: &[u8]) -> Result<DatagramRequestPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let reply_timeout_ms = r.u32("reply_timeout_ms")?;
        let sender_clearance = r.clearance("sender_clearance")?;
        let carrier = r.u8("body_carrier")?;
        r.reserved("request_reserved", 2)?;
        Ok(DatagramRequestPayload { message_id, reply_timeout_ms, sender_clearance, body: Body::read(carrier, r)? })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_with_any_body_and_its_head_is_checked() {
        for body in [Body::Inline(b""), Body::Inline(b"ask"), Body::Transfer(uuid::Uuid::from_u128(11))] {
            let request = DatagramRequestPayload {
                message_id: uuid::Uuid::from_u128(7),
                reply_timeout_ms: 250,
                sender_clearance: Clearance::Internal,
                body,
            };
            let mut bytes = Vec::new();
            encode(&request, &mut bytes);
            assert_eq!(bytes.len(), HEAD_LEN + body.len());
            assert_eq!(decode(&bytes), Ok(request));
        }
        assert!(matches!(decode(&[0; HEAD_LEN - 1]), Err(CodecError::Truncated { .. })));
        let mut reserved = vec![0; HEAD_LEN];
        reserved[22] = 1;
        assert_eq!(decode(&reserved), Err(CodecError::ReservedNonZero { field: "request_reserved" }));
    }
}
