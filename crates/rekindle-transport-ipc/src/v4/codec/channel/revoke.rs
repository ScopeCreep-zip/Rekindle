//! CHANNEL_REVOKE codec.
//!
//! Layout (48): artifact_kind (u8) | reserved (3) | reason_code (u32) |
//! artifact_id (32; UUIDs in the first 16, content hashes use all 32) |
//! revoke_generation (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokePayload {
    pub artifact_kind: u8,
    pub reason_code: u32,
    pub artifact_id: [u8; 32],
    pub revoke_generation: u64,
}

impl RevokePayload {
    /// The artifact as a UUID: its first 16 bytes (subscription and
    /// transfer ids).
    #[must_use]
    pub fn artifact_uuid(&self) -> uuid::Uuid {
        let mut id = [0u8; 16];
        id.copy_from_slice(&self.artifact_id[..16]);
        uuid::Uuid::from_bytes(id)
    }
}

/// Append the REVOKE to `buf`.
pub fn encode(payload: &RevokePayload, buf: &mut Vec<u8>) {
    buf.push(payload.artifact_kind);
    buf.extend_from_slice(&[0u8; 3]);
    buf.extend_from_slice(&payload.reason_code.to_le_bytes());
    buf.extend_from_slice(&payload.artifact_id);
    buf.extend_from_slice(&payload.revoke_generation.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REVOKE.
pub fn decode(data: &[u8]) -> Result<RevokePayload, CodecError> {
    decode_exact(data, |r| {
        let artifact_kind = r.u8("artifact_kind")?;
        r.reserved("revoke_reserved", 3)?;
        Ok(RevokePayload {
            artifact_kind,
            reason_code: r.u32("reason_code")?,
            artifact_id: r.array("artifact_id")?,
            revoke_generation: r.u64("revoke_generation")?,
        })
    })
}
