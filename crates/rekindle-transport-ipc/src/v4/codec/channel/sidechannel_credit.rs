//! CHANNEL_SIDECHANNEL_CREDIT codec.
//!
//! Layout (16): credit_fds (u16) | reserved (2) | credit_generation (u32) |
//! sidechannel_consumed (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidechannelCreditPayload {
    pub credit_fds: u16,
    pub credit_generation: u32,
    pub sidechannel_consumed: u64,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one SIDECHANNEL_CREDIT.
pub fn decode(data: &[u8]) -> Result<SidechannelCreditPayload, CodecError> {
    decode_exact(data, |r| {
        let credit_fds = r.u16("credit_fds")?;
        r.reserved("sidechannel_credit_reserved", 2)?;
        Ok(SidechannelCreditPayload {
            credit_fds,
            credit_generation: r.u32("credit_generation")?,
            sidechannel_consumed: r.u64("sidechannel_consumed")?,
        })
    })
}

/// Append the SIDECHANNEL_CREDIT to `buf`.
pub fn encode(p: &SidechannelCreditPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.credit_fds.to_le_bytes());
    buf.extend_from_slice(&[0u8; 2]);
    buf.extend_from_slice(&p.credit_generation.to_le_bytes());
    buf.extend_from_slice(&p.sidechannel_consumed.to_le_bytes());
}
