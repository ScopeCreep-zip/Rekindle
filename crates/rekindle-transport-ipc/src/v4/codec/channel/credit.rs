//! CHANNEL_CREDIT codec.
//!
//! Layout (24): scope (u8) | lane_or_stream_id (u8) | reserved (2) |
//! credit_bytes (u32) | credit_frames (u32) | reserved (4) |
//! credit_generation (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditPayload {
    pub scope: u8,
    pub lane_or_stream_id: u8,
    pub credit_bytes: u32,
    pub credit_frames: u32,
    pub credit_generation: u64,
}

/// Append the CREDIT to `buf`.
pub fn encode(p: &CreditPayload, buf: &mut Vec<u8>) {
    buf.push(p.scope);
    buf.push(p.lane_or_stream_id);
    buf.extend_from_slice(&[0u8; 2]);
    buf.extend_from_slice(&p.credit_bytes.to_le_bytes());
    buf.extend_from_slice(&p.credit_frames.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&p.credit_generation.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one CREDIT.
pub fn decode(buf: &[u8]) -> Result<CreditPayload, CodecError> {
    decode_exact(buf, |r| {
        let scope = r.u8("scope")?;
        let lane_or_stream_id = r.u8("lane_or_stream_id")?;
        r.reserved("credit_reserved", 2)?;
        let credit_bytes = r.u32("credit_bytes")?;
        let credit_frames = r.u32("credit_frames")?;
        r.reserved("credit_reserved", 4)?;
        Ok(CreditPayload {
            scope,
            lane_or_stream_id,
            credit_bytes,
            credit_frames,
            credit_generation: r.u64("credit_generation")?,
        })
    })
}
