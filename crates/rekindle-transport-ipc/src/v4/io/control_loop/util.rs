//! Pure utility functions — no state, no side effects beyond logging.
//!
//! All functions take explicit parameters — router, info, state.

use crate::v4::io::read_task::SessionOutcome;
use crate::v4::router::{ConnectionInfo, ConnectionPhase, FrameRouter};
use crate::v4::session::state::SessionState;

/// Map a SessionOutcome to the application-visible ConnectionPhase.
pub(crate) fn outcome_to_phase(outcome: &SessionOutcome) -> ConnectionPhase {
    match outcome {
        // Ended as a close was asked for, answered or not.
        SessionOutcome::Closed { .. } | SessionOutcome::DrainTimeout { .. } => ConnectionPhase::Closed,
        SessionOutcome::HeartbeatTimeout { .. }
        | SessionOutcome::EnvelopeMacFailed { .. }
        | SessionOutcome::HeaderMacFailed { .. }
        | SessionOutcome::AeadVerificationFailed { .. }
        | SessionOutcome::ReplayDetected { .. }
        | SessionOutcome::WireVersionUnsupported { .. }
        | SessionOutcome::LaneUnknown { .. }
        | SessionOutcome::ReservedBitSet { .. }
        | SessionOutcome::SequenceNonMonotonic { .. }
        | SessionOutcome::FrameTooLarge { .. }
        | SessionOutcome::FrameMalformed { .. }
        | SessionOutcome::ChannelError { .. }
        | SessionOutcome::HandlerFatal { .. }
        | SessionOutcome::NonceExhausted
        | SessionOutcome::AuditChainDivergence { .. }
        | SessionOutcome::SubstrateReadFailed { .. }
        | SessionOutcome::SubstrateWriteFailed { .. }
        | SessionOutcome::SendStalled { .. }
        | SessionOutcome::WorkerPanicked { .. }
        | SessionOutcome::ConnectionLost
        | SessionOutcome::RotationTimeout => ConnectionPhase::Dead,
    }
}

/// Map a SessionState to the application-visible ConnectionPhase.
pub(crate) fn state_to_phase(state: SessionState) -> ConnectionPhase {
    match state {
        SessionState::Pending | SessionState::Handshaking => ConnectionPhase::Handshaking,
        SessionState::Established => ConnectionPhase::Established,
        SessionState::Draining => ConnectionPhase::Draining,
        SessionState::Closed => ConnectionPhase::Closed,
    }
}

/// Notify the router of a terminal state transition and return the outcome.
/// Takes explicit router, info, and session_state — no god object.
pub(crate) fn terminate(
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    session_state: SessionState,
    outcome: SessionOutcome,
) -> SessionOutcome {
    let old_phase = state_to_phase(session_state);
    let new_phase = outcome_to_phase(&outcome);
    tracing::info!(
        conn_id = info.conn_id,
        session_id = %info.session_id,
        ?old_phase, ?new_phase, ?outcome,
        "terminate: firing on_connection_state_change",
    );
    // Why first, then that: whoever is told the session is over can
    // already be told how.
    router.on_session_ended(info, &outcome);
    router.on_connection_state_change(info, old_phase, new_phase);
    outcome
}

/// Notify the router of a non-terminal state transition.
pub(crate) fn notify_state_change(
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    old_phase: ConnectionPhase,
    new_phase: ConnectionPhase,
) {
    tracing::info!(
        conn_id = info.conn_id,
        session_id = %info.session_id,
        ?old_phase, ?new_phase,
        "notify_state_change: firing on_connection_state_change",
    );
    router.on_connection_state_change(info, old_phase, new_phase);
}

/// A PING nonce from the system CSPRNG: a PONG must echo one the peer
/// cannot predict.
///
/// # Panics
///
/// When the system CSPRNG is unavailable.
pub(crate) fn rand_nonce() -> u64 {
    let mut bytes = [0u8; 8];
    aws_lc_rs::rand::fill(&mut bytes).expect("the system CSPRNG is available");
    u64::from_le_bytes(bytes)
}
