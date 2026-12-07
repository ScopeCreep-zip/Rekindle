//! ArenaAck encode/decode. Fixed 1 byte on wire.
//!
//! Sent by the client after receiving ArenaSetup: whether it mapped the
//! arena.

use crate::v4::codec::{decode_exact, CodecError};

pub const WIRE_SIZE: usize = 1;

/// A status byte no ArenaAck has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownArenaAck(pub u8);

wire_enum! {
    /// The client's answer to an ArenaSetup.
    ArenaAckStatus: UnknownArenaAck {
        /// The arena is mapped: stream through it.
        Ok = 0,
        /// The arena could not be mapped: fall back to Tier 1 (inline only).
        Rejected = 1,
    }
}

/// Append the ArenaAck status to `buf`.
pub fn encode(status: ArenaAckStatus, buf: &mut Vec<u8>) {
    buf.push(status as u8);
}

/// Decode an ArenaAck status from `buf`.
///
/// # Errors
///
/// A `CodecError` unless `buf` is exactly one known status byte.
pub fn decode(buf: &[u8]) -> Result<ArenaAckStatus, CodecError> {
    decode_exact(buf, |r| {
        let status = r.u8("arena_ack_status")?;
        ArenaAckStatus::try_from(status)
            .map_err(|UnknownArenaAck(byte)| CodecError::Invalid { field: "arena_ack_status", value: u64::from(byte) })
    })
}
