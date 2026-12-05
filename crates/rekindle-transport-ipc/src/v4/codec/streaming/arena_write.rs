//! SharedMemRef encode/decode.
//!
//! Variable-length wire format:
//! - 15 bytes when integrity=0 (production fast path)
//! - 47 bytes when integrity=1 (debug/validation, includes BLAKE3 digest)
//!
//! The integrity flag is negotiated per-connection in ArenaSetup and known
//! to both sides at codec time — no per-message ambiguity.

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::streaming::SharedMemRef;

/// Wire size without BLAKE3 digest.
pub const WIRE_SIZE_NO_DIGEST: usize = 15;
/// Wire size with BLAKE3 digest.
pub const WIRE_SIZE_WITH_DIGEST: usize = 47;

/// Returns the wire size for the current integrity mode.
pub const fn wire_size(integrity: bool) -> usize {
    if integrity {
        WIRE_SIZE_WITH_DIGEST
    } else {
        WIRE_SIZE_NO_DIGEST
    }
}

/// Append a SharedMemRef to `buf`: `wire_size(integrity)` bytes.
#[inline]
pub fn encode(shmref: &SharedMemRef, buf: &mut Vec<u8>, integrity: bool) {
    buf.push(shmref.arena_id);
    buf.extend_from_slice(&shmref.slot.to_le_bytes());
    buf.extend_from_slice(&shmref.generation.to_le_bytes());
    buf.extend_from_slice(&shmref.offset.to_le_bytes());
    buf.extend_from_slice(&shmref.length.to_le_bytes());
    if integrity {
        buf.extend_from_slice(&shmref.digest.unwrap_or([0u8; 32]));
    }
}

/// Decode a SharedMemRef from `buf`.
///
/// `integrity` must match the connection's negotiated setting.
///
/// # Errors
///
/// A `CodecError` unless `buf` is exactly `wire_size(integrity)` bytes.
#[inline]
pub fn decode(buf: &[u8], integrity: bool) -> Result<SharedMemRef, CodecError> {
    decode_exact(buf, |r| {
        Ok(SharedMemRef {
            arena_id: r.u8("arena_id")?,
            slot: r.u16("slot")?,
            generation: r.u32("generation")?,
            offset: r.u32("offset")?,
            length: r.u32("length")?,
            digest: if integrity { Some(r.array("digest")?) } else { None },
        })
    })
}
