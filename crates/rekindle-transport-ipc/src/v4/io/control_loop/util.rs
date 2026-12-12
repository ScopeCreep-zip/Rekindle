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

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use parking_lot::Mutex;

    use super::*;
    use crate::v4::router::{Delivery, Request};
    use crate::v4::stream::flow_control::HeldBuf;
    use crate::v4::stream::resume::Held;
    use crate::v4::streaming::dmabuf::DmaBufRef;
    use crate::v4::streaming::{SharedMemRef, SlotData};
    use crate::v4::wire::clearance::Clearance;
    use crate::v4::wire::failure::FailureCode;

    /// What a router is told as a session ends, in the order it is told.
    #[derive(Debug, PartialEq, Eq)]
    enum Told {
        Ended(ConnectionPhase),
        Phase(ConnectionPhase, ConnectionPhase),
    }

    /// A router that keeps the order of the two things `terminate` tells
    /// it, and is told nothing else.
    #[derive(Default)]
    struct InOrder(Mutex<Vec<Told>>);

    const NOT_TOLD: &str = "a session's end tells a router its outcome and its terminal phase";

    impl FrameRouter for InOrder {
        fn on_session_ended(&self, _: &ConnectionInfo, outcome: &SessionOutcome) {
            self.0.lock().push(Told::Ended(outcome_to_phase(outcome)));
        }

        fn on_connection_state_change(&self, _: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
            self.0.lock().push(Told::Phase(old_phase, new_phase));
        }

        fn on_request(&self, _: &ConnectionInfo, _: Request) -> Delivery {
            unreachable!("{NOT_TOLD}")
        }

        fn on_notify(&self, _: &ConnectionInfo, _: uuid::Uuid, _: Clearance, _: Bytes) -> Delivery {
            unreachable!("{NOT_TOLD}")
        }

        fn on_publish(&self, _: &ConnectionInfo, _: &[u8; 32], _: u32, _: Clearance, _: Bytes) -> Delivery {
            unreachable!("{NOT_TOLD}")
        }

        fn on_subscribed(&self, _: &ConnectionInfo, _: uuid::Uuid, _: &mut dyn Iterator<Item = [u8; 32]>) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_subscription_refused(&self, _: &ConnectionInfo, _: uuid::Uuid, _: FailureCode) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_unsubscribed(&self, _: &ConnectionInfo, _: uuid::Uuid) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_reply(&self, _: &ConnectionInfo, _: uuid::Uuid, _: uuid::Uuid, _: u32, _: Bytes) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_reject(&self, _: &ConnectionInfo, _: uuid::Uuid, _: FailureCode, _: &str) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_complete(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: u64, _: u32) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_failed(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: &str) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_suspended(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: Held) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_resume(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: Held) -> Delivery {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_held(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: Held) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_acknowledged(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: u64, _: u32) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_refused(&self, _: &ConnectionInfo, _: u8, _: Option<uuid::Uuid>, _: FailureCode, _: u32, _: &str) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_reference(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: &[u8; 32], _: u64) -> Delivery {
            unreachable!("{NOT_TOLD}")
        }

        fn on_content_revoked(&self, _: &ConnectionInfo, _: &[u8; 32]) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_bulk_chunk(&self, _: &ConnectionInfo, _: u8, _: uuid::Uuid, _: u32, _: HeldBuf) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_ack(&self, _: &ConnectionInfo, _: &mut dyn Iterator<Item = uuid::Uuid>) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_arena_write(&self, _: &ConnectionInfo, _: &SharedMemRef, _: SlotData<'_>) {
            unreachable!("{NOT_TOLD}")
        }

        fn on_dmabuf_ref(&self, _: &ConnectionInfo, _: &DmaBufRef, _: std::os::unix::io::OwnedFd, _: Option<std::os::unix::io::OwnedFd>) {
            unreachable!("{NOT_TOLD}")
        }
    }

    fn info() -> ConnectionInfo {
        ConnectionInfo {
            conn_id: 1,
            session_id: uuid::Uuid::from_u128(1),
            peer_id: [0xBB; 32],
            principal: None,
            peer_credentials: crate::v4::socket::PeerCredentials { pid: Some(100), uid: 1000 },
            clearance: Clearance::Internal,
            capabilities: crate::v4::wire::capability::CapabilityBits::MANDATORY_V1,
        }
    }

    /// A router is told how its session ended before it is told the
    /// terminal phase, once each, and the terminal phase is the last thing
    /// it is told: whoever waits on that phase finds the end recorded.
    #[test]
    fn a_router_is_told_the_end_and_then_the_terminal_phase() {
        let router = InOrder::default();
        let closed = terminate(&router, &info(), SessionState::Draining, SessionOutcome::Closed { peer_initiated: true });
        assert!(matches!(closed, SessionOutcome::Closed { peer_initiated: true }));
        assert_eq!(
            *router.0.lock(),
            [Told::Ended(ConnectionPhase::Closed), Told::Phase(ConnectionPhase::Draining, ConnectionPhase::Closed)]
        );

        let router = InOrder::default();
        terminate(&router, &info(), SessionState::Established, SessionOutcome::ConnectionLost);
        assert_eq!(
            *router.0.lock(),
            [Told::Ended(ConnectionPhase::Dead), Told::Phase(ConnectionPhase::Established, ConnectionPhase::Dead)]
        );
    }
}
