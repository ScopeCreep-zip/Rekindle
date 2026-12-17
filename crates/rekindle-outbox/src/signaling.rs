//! The durable retry interval and application bytes of a signaling row.

use std::time::Duration;

/// Store an immutable retry interval beside the transaction body.
#[must_use]
pub fn pack_signaling(t1: Duration, body: &[u8]) -> Vec<u8> {
    let ms = u32::try_from(t1.as_millis()).unwrap_or(u32::MAX);
    let mut bytes = ms.to_be_bytes().to_vec();
    bytes.extend_from_slice(body);
    bytes
}

/// Read the retry interval and the transaction body.
#[must_use]
pub fn unpack_signaling(bytes: &[u8]) -> Option<(Duration, &[u8])> {
    let (ms, body) = bytes.split_first_chunk::<4>()?;
    let ms = u32::from_be_bytes(*ms);
    (ms > 0 && !body.is_empty()).then(|| (Duration::from_millis(u64::from(ms)), body))
}
