//! CHANNEL_GOODBYE handler — full bidirectional shutdown per §24.2.

use std::time::Duration;

use crate::v4::clock::{self, Instant};
use crate::v4::codec::channel::goodbye as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::OutboundFrame;

/// Take the peer's GOODBYE: answer it, say this end's own if it has not,
/// and give the session's end the drain time the peer states, or this
/// session's own (`session_drain`, `config::Deadlines::drain`) when it
/// states none.
pub fn handle(
    shared: &SessionStateHandle,
    outbound: &mut Vec<OutboundFrame>,
    peer_final_session_seq: &mut Option<u64>,
    local_goodbye_sent: &mut bool,
    drain_deadline: &mut Option<Instant>,
    send_seq: u64,
    session_drain: Duration,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let goodbye = codec::decode(payload)
        ?;

    tracing::info!(
        peer_final_session_seq = goodbye.final_session_seq,
        drain_timeout_ms = goodbye.drain_timeout_ms,
        reason = ?goodbye.reason,
        local_goodbye_already_sent = *local_goodbye_sent,
        send_seq,
        "GOODBYE handler: received CHANNEL_GOODBYE"
    );

    shared.write().session_state.apply(SessionEvent::GoodbyeReceived).map_err(|_| HandlerError::FrameDisallowedInState)?;

    *peer_final_session_seq = Some(goodbye.final_session_seq);

    let drain = match goodbye.drain_timeout_ms {
        0 => session_drain,
        stated => Duration::from_millis(u64::from(stated)),
    };
    *drain_deadline = Some(clock::now() + drain);

    // Our last sequence, with the drain time we allow the peer.
    outbound.push(OutboundFrame::goodbye_ack(send_seq));

    if !*local_goodbye_sent {
        outbound.push(OutboundFrame::goodbye(FailureCode::NoError, drain, send_seq));
        *local_goodbye_sent = true;
    }

    Ok(())
}
