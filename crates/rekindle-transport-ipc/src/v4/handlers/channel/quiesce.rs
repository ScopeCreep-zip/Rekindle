//! CHANNEL_QUIESCE / CHANNEL_RESUME handlers.

use std::time::Duration;

use crate::v4::clock::{self, Instant};
use crate::v4::codec::channel::quiesce as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

pub fn handle_quiesce(
    shared: &SessionStateHandle,
    outbound: &mut Vec<OutboundFrame>,
    quiescence_deadline: &mut Option<Instant>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let quiesce = codec::decode(payload)
        ?;

    {
        let mut s = shared.write();
        s.session_state
            .apply(SessionEvent::QuiesceAcked)
            .map_err(|_| HandlerError::FrameDisallowedInState)?;
    }

    // The duration is the peer's: it is held to what this end allows, and
    // the acknowledgement states what was granted.
    let granted = Duration::from_millis(quiesce.duration_ms).min(MAX_QUIESCENCE);
    *quiescence_deadline = Some(clock::now() + granted);
    let granted_ms = u64::try_from(granted.as_millis()).expect("at most MAX_QUIESCENCE");
    outbound.push(answer(ChannelKind::QuiesceAck, granted_ms));

    Ok(())
}

/// The longest quiescence a peer is granted.
pub const MAX_QUIESCENCE: Duration = Duration::from_secs(60 * 60);

/// The acknowledgement `kind` of a quiesce or a resume, for `duration_ms`.
fn answer(kind: ChannelKind, duration_ms: u64) -> OutboundFrame {
    let ack = codec::QuiescePayload { duration_ms, reason: None };
    OutboundFrame::Channel { kind, payload: Payload::write(|buf| codec::encode(&ack, buf)) }
}

pub fn handle_resume(
    shared: &SessionStateHandle,
    outbound: &mut Vec<OutboundFrame>,
    quiescence_deadline: &mut Option<Instant>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    // A RESUME has the QUIESCE layout; a malformed one is refused.
    codec::decode(payload)?;
    {
        let mut s = shared.write();
        s.session_state
            .apply(SessionEvent::ResumeAcked)
            .map_err(|_| HandlerError::FrameDisallowedInState)?;
    }

    *quiescence_deadline = None;

    outbound.push(answer(ChannelKind::ResumeAck, 0));

    Ok(())
}
