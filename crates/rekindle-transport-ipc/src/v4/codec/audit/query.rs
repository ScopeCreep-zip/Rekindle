//! AUDIT_QUERY codec.
//!
//! Layout (32): query_id (16) | query_session_seq (u64) | reserved (8).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditQueryPayload {
    pub query_id: uuid::Uuid,
    pub query_session_seq: u64,
}

/// Append the QUERY to `buf`.
pub fn encode(p: &AuditQueryPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.query_id.as_bytes());
    buf.extend_from_slice(&p.query_session_seq.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one QUERY.
pub fn decode(buf: &[u8]) -> Result<AuditQueryPayload, CodecError> {
    decode_exact(buf, |r| {
        let query_id = r.uuid("query_id")?;
        let query_session_seq = r.u64("query_session_seq")?;
        r.reserved("query_reserved", 8)?;
        Ok(AuditQueryPayload { query_id, query_session_seq })
    })
}
