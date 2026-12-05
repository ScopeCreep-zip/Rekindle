//! CHANNEL_ROTATE_INIT and CHANNEL_ROTATE_COMMIT codec.
//!
//! Both carry one end's share of a key rotation, in one layout (56):
//! rotation_id (16) | generation (u64) | public (32).

use crate::v4::codec::{decode_exact, CodecError};

/// One end's share of a key rotation: ROTATE_INIT carries the initiator's,
/// ROTATE_COMMIT the responder's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RotationShare {
    /// The rotation, named by its initiator.
    pub rotation_id: uuid::Uuid,
    /// The key generation the rotation produces.
    pub generation: u64,
    /// The sender's ephemeral X25519 public key.
    pub public: [u8; 32],
}

/// Append the share to `buf`.
pub fn encode(share: &RotationShare, buf: &mut Vec<u8>) {
    buf.extend_from_slice(share.rotation_id.as_bytes());
    buf.extend_from_slice(&share.generation.to_le_bytes());
    buf.extend_from_slice(&share.public);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one share.
pub fn decode(buf: &[u8]) -> Result<RotationShare, CodecError> {
    decode_exact(buf, |r| {
        Ok(RotationShare { rotation_id: r.uuid("rotation_id")?, generation: r.u64("generation")?, public: r.array("public")? })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_round_trips_and_nothing_else_decodes() {
        let share = RotationShare { rotation_id: uuid::Uuid::from_u128(7), generation: 3, public: [0xAB; 32] };
        let mut buf = Vec::new();
        encode(&share, &mut buf);
        assert_eq!(buf.len(), 56);
        assert_eq!(decode(&buf).unwrap(), share);
        assert!(decode(&buf[..55]).is_err());
        buf.push(0);
        assert!(decode(&buf).is_err());
    }
}
