//! CHANNEL_GOODBYE handler: the peer's half of a close.

use std::time::Duration;

use crate::v4::clock::{self, Instant};
use crate::v4::codec::channel::goodbye as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::OutboundFrame;

/// Take the peer's GOODBYE: record it, answer it, say this end's own if it
/// has not, and give the session's end the drain time the peer states, or
/// this session's own (`session_drain`, `config::Deadlines::drain`) when
/// it states none. Whether the close is thereby complete is
/// `goodbye_ack::complete`'s to say.
pub fn handle(
    shared: &SessionStateHandle,
    outbound: &mut Vec<OutboundFrame>,
    peer_said_goodbye: &mut bool,
    local_goodbye_sent: &mut bool,
    drain_deadline: &mut Option<Instant>,
    session_drain: Duration,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let goodbye = codec::decode(payload)?;

    tracing::info!(
        drain_timeout_ms = goodbye.drain_timeout_ms,
        reason = ?goodbye.reason,
        local_goodbye_already_sent = *local_goodbye_sent,
        "GOODBYE handler: received CHANNEL_GOODBYE"
    );

    shared.write().session_state.apply(SessionEvent::GoodbyeReceived).map_err(|_| HandlerError::FrameDisallowedInState)?;

    *peer_said_goodbye = true;

    let drain = match goodbye.drain_timeout_ms {
        0 => session_drain,
        stated => Duration::from_millis(u64::from(stated)),
    };
    *drain_deadline = Some(clock::now() + drain);

    outbound.push(OutboundFrame::goodbye_ack());

    // This end's own, with the drain time it allows the peer.
    if !*local_goodbye_sent {
        outbound.push(OutboundFrame::goodbye(FailureCode::NoError, drain));
        *local_goodbye_sent = true;
    }

    Ok(())
}
