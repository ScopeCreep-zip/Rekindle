//! STREAM_CREDIT codec: the receiver of a transfer grants its sender a
//! higher limit (`stream::flow_control`).
//!
//! Layout (20): transfer_id (16) | chunk_limit (u32).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamCreditPayload {
    /// The transfer granted to: a stream number is reused, and a grant
    /// for an earlier transfer on it is not this one's.
    pub transfer_id: uuid::Uuid,
    /// How many of the transfer's chunks, counted from its OPEN or
    /// RESUME, its sender may send.
    pub chunk_limit: u32,
}

/// Append the STREAM_CREDIT to `buf`.
pub fn encode(p: &StreamCreditPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.chunk_limit.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_CREDIT.
pub fn decode(buf: &[u8]) -> Result<StreamCreditPayload, CodecError> {
    decode_exact(buf, |r| Ok(StreamCreditPayload { transfer_id: r.uuid("transfer_id")?, chunk_limit: r.u32("chunk_limit")? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_round_trips_and_is_exactly_its_layout() {
        let credit = StreamCreditPayload { transfer_id: uuid::Uuid::from_u128(7), chunk_limit: 0x0102_0304 };
        let mut buf = Vec::new();
        encode(&credit, &mut buf);
        assert_eq!(buf.len(), 20);
        assert_eq!(buf[16..], [4, 3, 2, 1]);
        assert_eq!(decode(&buf), Ok(credit));
        assert!(decode(&buf[..19]).is_err());
        buf.push(0);
        assert!(decode(&buf).is_err(), "nothing follows a grant");
    }
}
