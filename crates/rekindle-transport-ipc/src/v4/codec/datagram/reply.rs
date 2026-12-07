//! DATAGRAM_REPLY codec.
//!
//! Layout: message_id (16) | delivery (u64) | status_phase (u32) |
//! body carrier (u8) | reserved (3) | body (the rest).
//!
//! The body is the answer's payload, in the frame or in a transfer the
//! frame names (`super::Body`; see `request`). A reply is the
//! application's answer to a request it took: its status and its payload
//! are the application's own. A request the application does not answer is
//! refused with DATAGRAM_REJECT, which carries the reason and its text
//! (`reject`): a reply restates neither.
//!
//! The request answered is named by its delivery number
//! (`handlers::channel::deliveries`): its place among the deliveries its
//! asker sent, which both ends count and neither chooses. The asker holds
//! the number against what it sent, so an answer to a request it never
//! made is known as one.

use crate::v4::codec::{decode_exact, CodecError};

use super::Body;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramReplyPayload<'a> {
    pub message_id: uuid::Uuid,
    /// The delivery number of the request answered.
    pub delivery: u64,
    /// The application's status of its answer, which the transport gives
    /// no meaning.
    pub status_phase: u32,
    /// The application's payload, or the transfer it is in.
    pub body: Body<'a>,
}

/// The bytes before the body.
const HEAD_LEN: usize = 32;

/// Append the REPLY to `buf`.
pub fn encode(p: &DatagramReplyPayload<'_>, buf: &mut Vec<u8>) {
    buf.reserve(HEAD_LEN + p.body.len());
    buf.extend_from_slice(p.message_id.as_bytes());
    buf.extend_from_slice(&p.delivery.to_le_bytes());
    buf.extend_from_slice(&p.status_phase.to_le_bytes());
    buf.push(p.body.carrier());
    buf.extend_from_slice(&[0u8; 3]);
    p.body.write(buf);
}

/// # Errors
///
/// A `CodecError` for a payload shorter than a REPLY's head, with an
/// unknown body carrier, with a reserved byte set, or whose body is a
/// transfer's id and is not exactly one.
pub fn decode(buf: &[u8]) -> Result<DatagramReplyPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let message_id = r.uuid("message_id")?;
        let delivery = r.u64("delivery")?;
        let status_phase = r.u32("status_phase")?;
        let carrier = r.u8("body_carrier")?;
        r.reserved("reply_reserved", 3)?;
        Ok(DatagramReplyPayload { message_id, delivery, status_phase, body: Body::read(carrier, r)? })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_round_trips_and_its_head_is_checked() {
        for body in [Body::Inline(b"answer"), Body::Transfer(uuid::Uuid::from_u128(11))] {
            let reply = DatagramReplyPayload { message_id: uuid::Uuid::from_u128(7), delivery: 9, status_phase: 3, body };
            let mut bytes = Vec::new();
            encode(&reply, &mut bytes);
            assert_eq!(bytes.len(), HEAD_LEN + body.len());
            assert_eq!(decode(&bytes), Ok(reply));
            assert!(matches!(decode(&bytes[..HEAD_LEN - 1]), Err(CodecError::Truncated { .. })));
            bytes[HEAD_LEN - 1] = 1;
            assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "reply_reserved" }));
        }
    }
}
