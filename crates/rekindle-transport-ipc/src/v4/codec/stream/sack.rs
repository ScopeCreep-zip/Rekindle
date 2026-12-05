//! STREAM_SACK codec.
//!
//! Layout: transfer_id (16) | cumulative_through (u32) | bitmap_len (u32) |
//! reserved (8) | sack_bitmap.

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};

/// A STREAM_SACK; `sack_bitmap` borrows from the frame it was decoded
/// from, or from the sender's own bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamSackPayload<'a> {
    pub transfer_id: uuid::Uuid,
    pub cumulative_through: u32,
    pub sack_bitmap: &'a [u8],
}

/// Append the STREAM_SACK to `buf`.
///
/// # Errors
///
/// `TooLong` for a bitmap beyond `u32::MAX` bytes.
pub fn encode(p: &StreamSackPayload<'_>, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(32 + p.sack_bitmap.len());
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.cumulative_through.to_le_bytes());
    write_u32_len(buf, "sack_bitmap", p.sack_bitmap.len())?;
    buf.extend_from_slice(&[0u8; 8]);
    buf.extend_from_slice(p.sack_bitmap);
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_SACK.
pub fn decode(buf: &[u8]) -> Result<StreamSackPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let cumulative_through = r.u32("cumulative_through")?;
        let bitmap_len = r.u32("bitmap_len")?;
        r.reserved("sack_reserved", 8)?;
        Ok(StreamSackPayload {
            transfer_id,
            cumulative_through,
            sack_bitmap: r.sized("sack_bitmap", u64::from(bitmap_len))?,
        })
    })
}
