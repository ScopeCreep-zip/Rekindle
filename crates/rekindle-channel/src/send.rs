//! The slowmode decision, and the body codec every host shares
//! (`rekindle_secrets::channel_body`, AES-256-GCM bound to the body's
//! position).

use crate::error::ChannelError;

pub use rekindle_secrets::channel_body::{
    decrypt_channel_body, encrypt_channel_body, BodyPosition,
};

/// Architecture §28.7 — slowmode gate. Returns `Ok(())` when the send
/// is allowed; returns `Err(SlowmodeActive)` with milliseconds-to-wait
/// when not. Bypass is the caller's responsibility (pass `Ok(())` from
/// the bypass branch without invoking this helper).
pub fn slowmode_check(
    slowmode_seconds: Option<u32>,
    last_send_ms: u64,
    now_ms: u64,
) -> Result<(), ChannelError> {
    let Some(secs) = slowmode_seconds.filter(|&s| s > 0) else {
        return Ok(());
    };
    let elapsed_ms = now_ms.saturating_sub(last_send_ms);
    let required_ms = u64::from(secs).saturating_mul(1000);
    if elapsed_ms < required_ms {
        return Err(ChannelError::SlowmodeActive {
            wait_ms: required_ms - elapsed_ms,
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
