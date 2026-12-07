//! STREAM_ACK codec.
//!
//! Layout (72): transfer_id (16) | ack_byte_count (u64) | ack_chunk_count
//! (u32) | reserved (4) | audit_next_seq (u64) | audit_link (32).
//!
//! The acknowledgement states its sender's inbound audit chain at one
//! position: the transfer's sender holds the same link in its outbound
//! chain there, and compares.

use crate::v4::audit::chain::Statement;
use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamAckPayload {
    pub transfer_id: uuid::Uuid,
    pub ack_byte_count: u64,
    pub ack_chunk_count: u32,
    /// The acknowledging end's inbound chain.
    pub audit: Statement,
}

/// Append the STREAM_ACK to `buf`.
pub fn encode(p: &StreamAckPayload, buf: &mut Vec<u8>) {
    buf.reserve(32 + Statement::LEN);
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.ack_byte_count.to_le_bytes());
    buf.extend_from_slice(&p.ack_chunk_count.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    p.audit.write(buf);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_ACK.
pub fn decode(buf: &[u8]) -> Result<StreamAckPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let ack_byte_count = r.u64("ack_byte_count")?;
        let ack_chunk_count = r.u32("ack_chunk_count")?;
        r.reserved("stream_ack_reserved", 4)?;
        Ok(StreamAckPayload { transfer_id, ack_byte_count, ack_chunk_count, audit: Statement::read(r)? })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ack_round_trips_with_what_it_states_of_the_chain() {
        let ack = StreamAckPayload {
            transfer_id: uuid::Uuid::from_u128(5),
            ack_byte_count: 1 << 30,
            ack_chunk_count: 64,
            audit: Statement { next_seq: 70, link: [8; 32] },
        };
        let mut bytes = Vec::new();
        encode(&ack, &mut bytes);
        assert_eq!((bytes.len(), decode(&bytes)), (72, Ok(ack)));
    }
}
