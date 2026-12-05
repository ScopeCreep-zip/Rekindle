//! ArenaSetup encode/decode. Fixed 10 bytes on wire.
//!
//! Sent by the server after arena memfds are delivered via sidechannel.
//! Confirms slot_size, slot_count, and integrity mode so the client can
//! verify fstat sizes match before mapping.
//!
//! Layout (10): slot_size (u32) | slot_count (u16) | integrity (u8, 0 or 1)
//! | reserved (3).

use crate::v4::codec::{decode_exact, CodecError};

pub const WIRE_SIZE: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaSetupPayload {
    pub slot_size: u32,
    pub slot_count: u16,
    /// 1 = BLAKE3 integrity check on every SharedMemRef. 0 = skip.
    pub integrity: u8,
}

/// Append the ArenaSetup to `buf`.
pub fn encode(setup: &ArenaSetupPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&setup.slot_size.to_le_bytes());
    buf.extend_from_slice(&setup.slot_count.to_le_bytes());
    buf.push(setup.integrity);
    buf.extend_from_slice(&[0u8; 3]);
}

/// Decode an ArenaSetup from `buf`.
///
/// # Errors
///
/// A `CodecError` for a payload that is not exactly one ArenaSetup.
pub fn decode(buf: &[u8]) -> Result<ArenaSetupPayload, CodecError> {
    decode_exact(buf, |r| {
        let slot_size = r.u32("slot_size")?;
        let slot_count = r.u16("slot_count")?;
        let integrity = match r.u8("integrity")? {
            flag @ (0 | 1) => flag,
            other => return Err(CodecError::Invalid { field: "integrity", value: u64::from(other) }),
        };
        r.reserved("arena_setup_reserved", 3)?;
        Ok(ArenaSetupPayload { slot_size, slot_count, integrity })
    })
}
