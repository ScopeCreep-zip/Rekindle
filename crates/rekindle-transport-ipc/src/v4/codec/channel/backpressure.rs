//! CHANNEL_BACKPRESSURE / BACKPRESSURE_CLEAR codec.
//!
//! Layout (16): resource_kind (u8) | severity (u8) | reserved (2) |
//! retry_after_ms (u32) | resource_metric (u64).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackpressurePayload {
    pub resource_kind: u8,
    pub severity: u8,
    pub retry_after_ms: u32,
    pub resource_metric: u64,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one BACKPRESSURE.
pub fn decode(data: &[u8]) -> Result<BackpressurePayload, CodecError> {
    decode_exact(data, |r| {
        let resource_kind = r.u8("resource_kind")?;
        let severity = r.u8("severity")?;
        r.reserved("backpressure_reserved", 2)?;
        Ok(BackpressurePayload {
            resource_kind,
            severity,
            retry_after_ms: r.u32("retry_after_ms")?,
            resource_metric: r.u64("resource_metric")?,
        })
    })
}

/// Append the BACKPRESSURE to `buf`.
pub fn encode(p: &BackpressurePayload, buf: &mut Vec<u8>) {
    buf.push(p.resource_kind);
    buf.push(p.severity);
    buf.extend_from_slice(&[0u8; 2]);
    buf.extend_from_slice(&p.retry_after_ms.to_le_bytes());
    buf.extend_from_slice(&p.resource_metric.to_le_bytes());
}
