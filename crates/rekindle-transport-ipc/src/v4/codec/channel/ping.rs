//! CHANNEL_PING / PONG codec.
//!
//! Layout (24): ping_nonce (u64) | sender_epoch_ns (u64) |
//! remote_next_seq (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingPayload {
    pub ping_nonce: u64,
    pub sender_epoch_ns: u64,
    /// The sender's progress over the receiver's sequences: it has chained
    /// every one below this (0 before it has chained any). The receiver
    /// keeps the link inputs of its packets below it no longer
    /// (`audit::replay`).
    pub remote_next_seq: u64,
}

/// Append the PING or PONG to `buf`.
pub fn encode(p: &PingPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.ping_nonce.to_le_bytes());
    buf.extend_from_slice(&p.sender_epoch_ns.to_le_bytes());
    buf.extend_from_slice(&p.remote_next_seq.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one PING.
pub fn decode(buf: &[u8]) -> Result<PingPayload, CodecError> {
    decode_exact(buf, |r| {
        Ok(PingPayload {
            ping_nonce: r.u64("ping_nonce")?,
            sender_epoch_ns: r.u64("sender_epoch_ns")?,
            remote_next_seq: r.u64("remote_next_seq")?,
        })
    })
}
