//! Session state machine — every valid transition is explicit.

use crate::v4::wire::frame_kind::{AuditKind, ChannelKind, FrameType, StreamKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Pending,
    Handshaking,
    Established,
    Quiesced,
    Draining,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    SubstrateConnected,
    HelloAckValid,
    GoodbyeSent,
    GoodbyeReceived,
    QuiesceAcked,
    QuiescenceTimeout,
    ResumeAcked,
    HeartbeatTimeout,
    AeadFailed,
    EmacFailed,
    HeaderMacFailed,
    SubstrateEof,
    SubstrateError,
    ChannelErrorReceived,
    ReplayDetected,
    AuditChainDivergence,
    FrameClassUnknown,
    LaneUnknown,
    ReservedBitSet,
    BothGoodbyeAcked,
    DrainTimeout,
    HandshakeTimeout,
    HandshakeNoiseFailed,
    PeerUnregistered,
    CapabilityMismatch,
    StreamFrameReceived,
}

impl SessionEvent {
    pub fn all_variants() -> &'static [SessionEvent] {
        &[
            Self::SubstrateConnected, Self::HelloAckValid,
            Self::GoodbyeSent, Self::GoodbyeReceived,
            Self::QuiesceAcked, Self::QuiescenceTimeout, Self::ResumeAcked,
            Self::HeartbeatTimeout, Self::AeadFailed, Self::EmacFailed,
            Self::HeaderMacFailed, Self::SubstrateEof, Self::SubstrateError,
            Self::ChannelErrorReceived, Self::ReplayDetected,
            Self::AuditChainDivergence, Self::FrameClassUnknown,
            Self::LaneUnknown, Self::ReservedBitSet,
            Self::BothGoodbyeAcked, Self::DrainTimeout,
            Self::HandshakeTimeout, Self::HandshakeNoiseFailed,
            Self::PeerUnregistered, Self::CapabilityMismatch,
            Self::StreamFrameReceived,
        ]
    }
}

#[derive(Debug)]
pub struct SessionTransitionError {
    pub from: SessionState,
    pub event: SessionEvent,
}

impl std::fmt::Display for SessionTransitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid transition from {:?} on {:?}", self.from, self.event)
    }
}

impl SessionState {
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Closed)
    }

    /// Apply an event, transitioning the state if valid.
    /// On error, the state is not modified.
    pub fn apply(&mut self, event: SessionEvent) -> Result<(), SessionTransitionError> {
        let from = *self;
        let next = self.next_state(event)?;
        tracing::info!(
            from = ?from,
            event = ?event,
            to = ?next,
            "session state transition"
        );
        *self = next;
        Ok(())
    }

    fn next_state(self, event: SessionEvent) -> Result<SessionState, SessionTransitionError> {
        use SessionEvent as E;
        use SessionState as S;

        let err = || SessionTransitionError { from: self, event };

        match (self, event) {
            (S::Pending, E::SubstrateConnected) => Ok(S::Handshaking),

            (S::Handshaking, E::HelloAckValid) | (S::Quiesced, E::ResumeAcked) => Ok(S::Established),

            (S::Established, E::GoodbyeSent | E::GoodbyeReceived) => Ok(S::Draining),
            // Bidirectional shutdown: we sent GOODBYE (→ Draining), then
            // receive the peer's GOODBYE. Stay in Draining — both sides
            // have now sent GOODBYE, awaiting mutual GOODBYE_ACK.
            (S::Draining, E::GoodbyeReceived) => Ok(S::Draining),
            (S::Established, E::QuiesceAcked) => Ok(S::Quiesced),

            (S::Handshaking, E::HandshakeTimeout | E::HandshakeNoiseFailed
                | E::PeerUnregistered | E::CapabilityMismatch
                | E::SubstrateError | E::SubstrateEof)
            | (S::Established, E::HeartbeatTimeout | E::AeadFailed | E::EmacFailed
                | E::HeaderMacFailed | E::SubstrateEof | E::SubstrateError
                | E::ChannelErrorReceived | E::ReplayDetected | E::AuditChainDivergence
                | E::FrameClassUnknown | E::LaneUnknown | E::ReservedBitSet)
            | (S::Quiesced, E::QuiescenceTimeout | E::SubstrateEof | E::SubstrateError)
            | (S::Draining, E::BothGoodbyeAcked | E::DrainTimeout) => Ok(S::Closed),

            _ => Err(err()),
        }
    }
}

/// What a frame type is to the session's life: the property the session
/// states admit or refuse it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Part of the handshake, which is over before any lane runs.
    Handshake,
    /// Heartbeat: PING, PONG.
    Liveness,
    /// Closes the session: GOODBYE and its acknowledgement.
    Closing,
    /// Quiesces the session: QUIESCE and its acknowledgement.
    Quiescing,
    /// Resumes a quiesced session: RESUME and its acknowledgement.
    Resuming,
    /// Acknowledges frames already sent: CHANNEL_ACK.
    Acknowledgement,
    /// Commits the audit chain: AUDIT_CHECKPOINT.
    Checkpoint,
    /// Opens a stream: STREAM_OPEN.
    StreamOpen,
    /// Everything a session carries once established.
    Traffic,
}

/// The standing of every frame type. No wildcard: a new kind is given its
/// standing here before the crate compiles.
fn standing(frame: FrameType) -> Standing {
    use ChannelKind as C;
    match frame {
        FrameType::Channel(kind) => match kind {
            C::Hello | C::HelloAck => Standing::Handshake,
            C::Ping | C::Pong => Standing::Liveness,
            C::Goodbye | C::GoodbyeAck => Standing::Closing,
            C::Quiesce | C::QuiesceAck => Standing::Quiescing,
            C::Resume | C::ResumeAck => Standing::Resuming,
            C::Ack => Standing::Acknowledgement,
            C::Nack
            | C::Credit
            | C::Backpressure
            | C::BackpressureClear
            | C::RotateInit
            | C::RotateCommit
            | C::Revoke
            | C::ChannelError
            | C::Subscribe
            | C::SubscribeAck
            | C::SubscribeDeny
            | C::Unsubscribe
            | C::UnsubscribeAck
            | C::ConditionsUpdate
            | C::CapabilitiesQuery
            | C::CapabilitiesReply
            | C::SidechannelCredit => Standing::Traffic,
        },
        FrameType::Stream(kind) => match kind {
            StreamKind::Open => Standing::StreamOpen,
            StreamKind::Payload
            | StreamKind::Fault
            | StreamKind::Fin
            | StreamKind::Ack
            | StreamKind::Nack
            | StreamKind::Reset
            | StreamKind::Cancel
            | StreamKind::CancelAck
            | StreamKind::Resume
            | StreamKind::ResumeDeny
            | StreamKind::Credit
            | StreamKind::Reference
            | StreamKind::Sack => Standing::Traffic,
        },
        FrameType::Audit(kind) => match kind {
            AuditKind::Checkpoint => Standing::Checkpoint,
            AuditKind::Query | AuditKind::Proof | AuditKind::Gap | AuditKind::Replay => Standing::Traffic,
        },
        FrameType::Datagram(_) | FrameType::Handoff(_) => Standing::Traffic,
    }
}

impl SessionState {
    /// Whether a session in this state takes `frame`.
    #[must_use]
    pub fn allows(self, frame: FrameType) -> bool {
        use Standing as F;
        let standing = standing(frame);
        match self {
            Self::Pending | Self::Closed => false,
            Self::Handshaking => standing == F::Handshake,
            Self::Established => standing != F::Handshake,
            Self::Quiesced => match standing {
                F::Liveness | F::Resuming => true,
                F::Handshake | F::Closing | F::Quiescing | F::Acknowledgement | F::Checkpoint | F::StreamOpen | F::Traffic => false,
            },
            Self::Draining => match standing {
                F::Liveness | F::Acknowledgement | F::Closing | F::Checkpoint => true,
                F::Handshake | F::Quiescing | F::Resuming | F::StreamOpen | F::Traffic => false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame types `state` takes.
    fn taken(state: SessionState) -> Vec<FrameType> {
        FrameType::all().filter(|frame| state.allows(*frame)).collect()
    }

    #[test]
    fn nothing_is_taken_before_the_handshake_or_after_the_close() {
        assert!(taken(SessionState::Pending).is_empty());
        assert!(taken(SessionState::Closed).is_empty());
    }

    #[test]
    fn the_handshake_takes_only_hello_and_an_established_session_everything_else() {
        let hello = [FrameType::Channel(ChannelKind::Hello), FrameType::Channel(ChannelKind::HelloAck)];
        assert_eq!(taken(SessionState::Handshaking), hello);
        let established = taken(SessionState::Established);
        assert_eq!(established.len(), FrameType::COUNT - hello.len());
        assert!(hello.iter().all(|frame| !established.contains(frame)));
    }

    #[test]
    fn a_key_rotation_is_traffic_refused_once_the_session_is_closing_or_quiesced() {
        for rotation in [FrameType::Channel(ChannelKind::RotateInit), FrameType::Channel(ChannelKind::RotateCommit)] {
            assert!(SessionState::Established.allows(rotation));
            assert!(!SessionState::Draining.allows(rotation));
            assert!(!SessionState::Quiesced.allows(rotation));
        }
    }

    #[test]
    fn a_quiesced_session_takes_heartbeats_and_its_resume() {
        assert_eq!(
            taken(SessionState::Quiesced),
            [
                FrameType::Channel(ChannelKind::Ping),
                FrameType::Channel(ChannelKind::Pong),
                FrameType::Channel(ChannelKind::Resume),
                FrameType::Channel(ChannelKind::ResumeAck),
            ]
        );
    }

    #[test]
    fn a_draining_session_takes_heartbeats_acknowledgements_goodbyes_and_checkpoints() {
        assert_eq!(
            taken(SessionState::Draining),
            [
                FrameType::Channel(ChannelKind::Goodbye),
                FrameType::Channel(ChannelKind::GoodbyeAck),
                FrameType::Channel(ChannelKind::Ping),
                FrameType::Channel(ChannelKind::Pong),
                FrameType::Channel(ChannelKind::Ack),
                FrameType::Audit(AuditKind::Checkpoint),
            ]
        );
    }
}
