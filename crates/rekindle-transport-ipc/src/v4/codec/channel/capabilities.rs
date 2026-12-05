//! CHANNEL_CAPABILITIES_QUERY / CAPABILITIES_REPLY codec.
//!
//! Layout (8): capabilities (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitiesPayload {
    pub capabilities: u64,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly 8 bytes.
pub fn decode(data: &[u8]) -> Result<CapabilitiesPayload, CodecError> {
    decode_exact(data, |r| Ok(CapabilitiesPayload { capabilities: r.u64("capabilities")? }))
}

/// Append the capabilities to `buf`.
pub fn encode(p: &CapabilitiesPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.capabilities.to_le_bytes());
}
