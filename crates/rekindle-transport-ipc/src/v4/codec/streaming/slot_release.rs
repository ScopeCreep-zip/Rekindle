//! SlotRelease encode/decode. Fixed 7 bytes on wire.

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::streaming::SlotRelease;

pub const WIRE_SIZE: usize = 7;

/// Append a SlotRelease to `buf`: `WIRE_SIZE` bytes.
#[inline]
pub fn encode(release: &SlotRelease, buf: &mut Vec<u8>) {
    buf.push(release.arena_id);
    buf.extend_from_slice(&release.slot.to_le_bytes());
    buf.extend_from_slice(&release.generation.to_le_bytes());
}

/// Decode a SlotRelease from `buf`.
///
/// # Errors
///
/// A `CodecError` for a payload that is not exactly one SlotRelease.
#[inline]
pub fn decode(buf: &[u8]) -> Result<SlotRelease, CodecError> {
    decode_exact(buf, |r| {
        Ok(SlotRelease { arena_id: r.u8("arena_id")?, slot: r.u16("slot")?, generation: r.u32("generation")? })
    })
}
