//! STREAM_RESUME codec.
//!
//! Layout (96): transfer_id (16) | resume_from_byte (u64) |
//! resume_from_chunk (u32) | reserved (4) | anchor_audit_link (32) |
//! anchor_content_hash (32).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamResumePayload {
    pub transfer_id: uuid::Uuid,
    pub resume_from_byte: u64,
    pub resume_from_chunk: u32,
    pub anchor_audit_link: [u8; 32],
    pub anchor_content_hash: [u8; 32],
}

/// Append the STREAM_RESUME to `buf`.
pub fn encode(p: &StreamResumePayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.resume_from_byte.to_le_bytes());
    buf.extend_from_slice(&p.resume_from_chunk.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&p.anchor_audit_link);
    buf.extend_from_slice(&p.anchor_content_hash);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_RESUME.
pub fn decode(buf: &[u8]) -> Result<StreamResumePayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let resume_from_byte = r.u64("resume_from_byte")?;
        let resume_from_chunk = r.u32("resume_from_chunk")?;
        r.reserved("resume_reserved", 4)?;
        Ok(StreamResumePayload {
            transfer_id,
            resume_from_byte,
            resume_from_chunk,
            anchor_audit_link: r.array("anchor_audit_link")?,
            anchor_content_hash: r.array("anchor_content_hash")?,
        })
    })
}
