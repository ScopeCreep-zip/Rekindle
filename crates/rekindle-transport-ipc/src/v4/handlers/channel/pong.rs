//! CHANNEL_PONG handler — two-generation nonce verification.
//!
//! verify_and_apply is called by the Control lane's frame path
//! (`HeartbeatState::handle_pong`), which holds both ControlState and
//! HeartbeatState.

use crate::v4::clock::Instant;
use crate::v4::codec::channel::ping as codec;
use crate::v4::handlers::HandlerError;

/// Result of PONG nonce verification.
pub enum PongOutcome {
    /// The answer to the outstanding PING.
    Accepted,
    /// The answer to the PING before it.
    AcceptedStale,
    /// An answer to no PING outstanding.
    Discarded,
}

/// Verify the nonce of a PONG received at `now` against two-generation
/// state in ControlState. Called by the Control lane's PONG interceptor
/// (lane/control.rs).
pub(crate) fn verify_and_apply(
    now: Instant,
    last_ping_nonce: &mut Option<u64>,
    previous_ping_nonce: &mut Option<u64>,
    heartbeat_miss_count: &mut u32,
    peer_next_seq: &mut u64,
    last_pong_received: &mut Option<Instant>,
    payload: &[u8],
) -> Result<PongOutcome, HandlerError> {
    let pong = codec::decode(payload)?;

    let received_nonce = pong.ping_nonce;

    if *last_ping_nonce == Some(received_nonce) {
        *last_ping_nonce = None;
        *previous_ping_nonce = None;
        *heartbeat_miss_count = 0;
        *peer_next_seq = (*peer_next_seq).max(pong.remote_next_seq);
        *last_pong_received = Some(now);
        return Ok(PongOutcome::Accepted);
    }

    if *previous_ping_nonce == Some(received_nonce) {
        *previous_ping_nonce = None;
        *heartbeat_miss_count = 0;
        *peer_next_seq = (*peer_next_seq).max(pong.remote_next_seq);
        *last_pong_received = Some(now);
        return Ok(PongOutcome::AcceptedStale);
    }

    tracing::warn!(
        received_nonce,
        current = ?last_ping_nonce,
        previous = ?previous_ping_nonce,
        "PONG nonce matches no outstanding PING — discarded"
    );
    Ok(PongOutcome::Discarded)
}
