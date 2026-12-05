//! CHANNEL_HELLO codec.
//!
//! Layout (104): session_id_proposal (16) | dialler_peer_id (32) |
//! capabilities (u64) | proposed_clearance (u8) | wire_version (u8) |
//! reserved (6) | dialler_epoch_ns (u64) | dialler_handshake_hash (32).

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloPayload {
    pub session_id_proposal: uuid::Uuid,
    pub dialler_peer_id: [u8; 32],
    pub capabilities: CapabilityBits,
    pub proposed_clearance: Clearance,
    /// The dialler's `wire::constants::WIRE_VERSION`.
    pub wire_version: u8,
    pub dialler_epoch_ns: u64,
    pub dialler_handshake_hash: [u8; 32],
}

/// Append the HELLO to `buf`.
pub fn encode(p: &HelloPayload, buf: &mut Vec<u8>) {
    buf.reserve(104);
    buf.extend_from_slice(p.session_id_proposal.as_bytes());
    buf.extend_from_slice(&p.dialler_peer_id);
    buf.extend_from_slice(&p.capabilities.bits().to_le_bytes());
    buf.push(p.proposed_clearance as u8);
    buf.push(p.wire_version);
    buf.extend_from_slice(&[0u8; 6]);
    buf.extend_from_slice(&p.dialler_epoch_ns.to_le_bytes());
    buf.extend_from_slice(&p.dialler_handshake_hash);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one HELLO.
pub fn decode(buf: &[u8]) -> Result<HelloPayload, CodecError> {
    decode_exact(buf, |r| {
        let session_id_proposal = r.uuid("session_id_proposal")?;
        let dialler_peer_id = r.array("dialler_peer_id")?;
        let capabilities = CapabilityBits::from_bits_retain(r.u64("capabilities")?);
        let proposed_clearance = r.clearance("proposed_clearance")?;
        let wire_version = r.u8("wire_version")?;
        r.reserved("hello_reserved", 6)?;
        Ok(HelloPayload {
            session_id_proposal,
            dialler_peer_id,
            capabilities,
            proposed_clearance,
            wire_version,
            dialler_epoch_ns: r.u64("dialler_epoch_ns")?,
            dialler_handshake_hash: r.array("dialler_handshake_hash")?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> HelloPayload {
        HelloPayload {
            session_id_proposal: uuid::Uuid::from_bytes([1; 16]),
            dialler_peer_id: [2; 32],
            capabilities: CapabilityBits::MANDATORY_V1,
            proposed_clearance: Clearance::Internal,
            wire_version: 1,
            dialler_epoch_ns: 3,
            dialler_handshake_hash: [4; 32],
        }
    }

    fn encoded() -> Vec<u8> {
        let mut buf = Vec::new();
        encode(&hello(), &mut buf);
        buf
    }

    #[test]
    fn a_hello_round_trips() {
        assert_eq!(decode(&encoded()), Ok(hello()));
    }

    #[test]
    fn a_hello_of_another_length_or_with_a_reserved_byte_set_is_refused() {
        let mut bytes = encoded();
        assert!(matches!(decode(&bytes[..103]), Err(CodecError::Truncated { .. })));
        bytes.push(0);
        assert_eq!(decode(&bytes), Err(CodecError::Trailing { remaining: 1 }));
        bytes.pop();
        bytes[63] = 1;
        assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "hello_reserved" }));
    }
}
