//! CHANNEL_HELLO_ACK codec.
//!
//! Layout (104): session_id (16) | listener_peer_id (32) | capabilities
//! (u64) | agreed_clearance (u8) | agreed_aead (u8) | wire_version (u8) |
//! reserved (5) | listener_epoch_ns (u64) | listener_handshake_hash (32).

use crate::v4::codec::aead::{wire_code, AeadAlgorithm};
use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloAckPayload {
    pub session_id: uuid::Uuid,
    pub listener_peer_id: [u8; 32],
    pub capabilities: CapabilityBits,
    pub agreed_clearance: Clearance,
    pub agreed_aead: AeadAlgorithm,
    /// The listener's `wire::constants::WIRE_VERSION`.
    pub wire_version: u8,
    pub listener_epoch_ns: u64,
    pub listener_handshake_hash: [u8; 32],
}

/// Append the HELLO_ACK to `buf`.
pub fn encode(p: &HelloAckPayload, buf: &mut Vec<u8>) {
    buf.reserve(104);
    buf.extend_from_slice(p.session_id.as_bytes());
    buf.extend_from_slice(&p.listener_peer_id);
    buf.extend_from_slice(&p.capabilities.bits().to_le_bytes());
    buf.push(p.agreed_clearance as u8);
    buf.push(wire_code(p.agreed_aead));
    buf.push(p.wire_version);
    buf.extend_from_slice(&[0u8; 5]);
    buf.extend_from_slice(&p.listener_epoch_ns.to_le_bytes());
    buf.extend_from_slice(&p.listener_handshake_hash);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one HELLO_ACK.
pub fn decode(buf: &[u8]) -> Result<HelloAckPayload, CodecError> {
    decode_exact(buf, |r| {
        let session_id = r.uuid("session_id")?;
        let listener_peer_id = r.array("listener_peer_id")?;
        let capabilities = CapabilityBits::from_bits_retain(r.u64("capabilities")?);
        let agreed_clearance = r.clearance("agreed_clearance")?;
        let agreed_aead = r.aead("agreed_aead")?;
        let wire_version = r.u8("wire_version")?;
        r.reserved("hello_ack_reserved", 5)?;
        Ok(HelloAckPayload {
            session_id,
            listener_peer_id,
            capabilities,
            agreed_clearance,
            agreed_aead,
            wire_version,
            listener_epoch_ns: r.u64("listener_epoch_ns")?,
            listener_handshake_hash: r.array("listener_handshake_hash")?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ack_round_trips_and_refuses_a_reserved_byte_and_an_unknown_aead() {
        let ack = HelloAckPayload {
            session_id: uuid::Uuid::from_bytes([1; 16]),
            listener_peer_id: [2; 32],
            capabilities: CapabilityBits::MANDATORY_V1,
            agreed_clearance: Clearance::Internal,
            agreed_aead: AeadAlgorithm::Aegis128L,
            wire_version: 1,
            listener_epoch_ns: 4,
            listener_handshake_hash: [5; 32],
        };
        let mut bytes = Vec::new();
        encode(&ack, &mut bytes);
        assert_eq!(decode(&bytes), Ok(ack));
        bytes[59] = 1;
        assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "hello_ack_reserved" }));
        // Byte 57 names the AEAD; 0x02 names none.
        bytes[59] = 0;
        bytes[57] = 2;
        assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "agreed_aead", value: 2 }));
    }
}
