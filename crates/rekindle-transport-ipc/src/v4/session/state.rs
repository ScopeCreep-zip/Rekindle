//! Session state machine — every valid transition is explicit.

use crate::v4::wire::frame_kind::{AuditKind, ChannelKind, DatagramKind, FrameType, HandoffKind, StreamKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Pending,
    Handshaking,
    Established,
    Draining,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    SubstrateConnected,
    HelloAckValid,
    GoodbyeSent,
    GoodbyeReceived,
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
    #[must_use]
    pub fn is_terminal(self) -> bool {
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

            (S::Handshaking, E::HelloAckValid) => Ok(S::Established),

            // A GOODBYE either way starts the drain. One received while
            // draining (this end said GOODBYE first, then the peer did)
            // leaves it draining: both have said it, and each awaits the
            // other's GOODBYE_ACK.
            (S::Established, E::GoodbyeSent | E::GoodbyeReceived) | (S::Draining, E::GoodbyeReceived) => {
                Ok(S::Draining)
            }

            (S::Handshaking, E::HandshakeTimeout | E::HandshakeNoiseFailed
                | E::PeerUnregistered | E::CapabilityMismatch
                | E::SubstrateError | E::SubstrateEof)
            | (S::Established, E::HeartbeatTimeout | E::AeadFailed | E::EmacFailed
                | E::HeaderMacFailed | E::SubstrateEof | E::SubstrateError
                | E::ChannelErrorReceived | E::ReplayDetected | E::AuditChainDivergence
                | E::FrameClassUnknown | E::LaneUnknown | E::ReservedBitSet)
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
    /// Acknowledges frames already sent: CHANNEL_ACK.
    Acknowledgement,
    /// Answers one frame this end sent and asks nothing more of it: a
    /// refusal (CHANNEL_NACK, DATAGRAM_REJECT, SUBSCRIBE_DENY), a reply
    /// (DATAGRAM_REPLY), the end of a registration asked for
    /// (SUBSCRIBE_ACK, UNSUBSCRIBE_ACK), an arena taken (ARENA_ACK). The
    /// frame it answers left before this end's GOODBYE, or crossed the
    /// peer's, and whoever sent it is owed the answer: an end that refused
    /// one would be answered with a refusal of its own refusal.
    Answer,
    /// Commits the audit chain: AUDIT_CHECKPOINT.
    Checkpoint,
    /// Opens a stream: STREAM_OPEN.
    StreamOpen,
    /// Grants credit for transfers: CHANNEL_CREDIT, STREAM_CREDIT. A
    /// receiver grants whenever its application lets go of what it holds,
    /// whatever the session is doing.
    Credit,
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
            C::Ack => Standing::Acknowledgement,
            C::Credit => Standing::Credit,
            C::Nack | C::SubscribeAck | C::SubscribeDeny | C::UnsubscribeAck => Standing::Answer,
            C::RotateInit | C::RotateCommit | C::Revoke | C::ChannelError | C::Subscribe | C::Unsubscribe => Standing::Traffic,
        },
        FrameType::Stream(kind) => match kind {
            StreamKind::Open => Standing::StreamOpen,
            StreamKind::Credit => Standing::Credit,
            StreamKind::Payload
            | StreamKind::Ack
            | StreamKind::Nack
            | StreamKind::Reset
            | StreamKind::Cancel
            | StreamKind::Held
            | StreamKind::Resume
            | StreamKind::ResumeDeny
            | StreamKind::Reference => Standing::Traffic,
        },
        FrameType::Audit(kind) => match kind {
            AuditKind::Checkpoint => Standing::Checkpoint,
            AuditKind::Query | AuditKind::Gap | AuditKind::Replay => Standing::Traffic,
        },
        FrameType::Datagram(kind) => match kind {
            DatagramKind::Reply | DatagramKind::Reject => Standing::Answer,
            DatagramKind::Request | DatagramKind::Notify | DatagramKind::Publish => Standing::Traffic,
        },
        FrameType::Handoff(kind) => match kind {
            HandoffKind::ArenaAck => Standing::Answer,
            HandoffKind::ArenaWrite | HandoffKind::SlotRelease | HandoffKind::ArenaSetup | HandoffKind::DmaBufRef => Standing::Traffic,
        },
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
            Self::Draining => match standing {
                F::Liveness | F::Acknowledgement | F::Answer | F::Closing | F::Checkpoint | F::Credit => true,
                F::Handshake | F::StreamOpen | F::Traffic => false,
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
        assert_eq!(taken(SessionState::Pending), Vec::new());
        assert_eq!(taken(SessionState::Closed), Vec::new());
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
    fn a_key_rotation_is_traffic_refused_once_the_session_is_closing() {
        for rotation in [FrameType::Channel(ChannelKind::RotateInit), FrameType::Channel(ChannelKind::RotateCommit)] {
            assert!(SessionState::Established.allows(rotation));
            assert!(!SessionState::Draining.allows(rotation));
        }
    }

    /// A draining session takes what ends, measures or answers what was
    /// already sent, and nothing that begins anything: no request, no
    /// subscription, no rotation, no transfer.
    #[test]
    fn a_draining_session_takes_heartbeats_acknowledgements_answers_credit_goodbyes_and_checkpoints() {
        assert_eq!(
            taken(SessionState::Draining),
            [
                FrameType::Channel(ChannelKind::Goodbye),
                FrameType::Channel(ChannelKind::GoodbyeAck),
                FrameType::Channel(ChannelKind::Ping),
                FrameType::Channel(ChannelKind::Pong),
                FrameType::Channel(ChannelKind::Ack),
                FrameType::Channel(ChannelKind::Nack),
                FrameType::Channel(ChannelKind::Credit),
                FrameType::Channel(ChannelKind::SubscribeAck),
                FrameType::Channel(ChannelKind::SubscribeDeny),
                FrameType::Channel(ChannelKind::UnsubscribeAck),
                FrameType::Stream(StreamKind::Credit),
                FrameType::Datagram(DatagramKind::Reply),
                FrameType::Datagram(DatagramKind::Reject),
                FrameType::Audit(AuditKind::Checkpoint),
                FrameType::Handoff(HandoffKind::ArenaAck),
            ]
        );
    }
}
