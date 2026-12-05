//! CHANNEL_GOODBYE handler — full bidirectional shutdown per §24.2.

use std::time::Duration;

use crate::v4::clock::{self, Instant};
use crate::v4::codec::channel::goodbye as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// The drain time taken for a GOODBYE that states none.
const DEFAULT_DRAIN_TIMEOUT_MS: u32 = 5000;

pub fn handle(
    shared: &SessionStateHandle,
    outbound: &mut Vec<OutboundFrame>,
    peer_final_session_seq: &mut Option<u64>,
    local_goodbye_sent: &mut bool,
    drain_deadline: &mut Option<Instant>,
    send_seq: u64,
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

    {
        let mut s = shared.write();
        s.session_state
            .apply(SessionEvent::GoodbyeReceived)
            .map_err(|_| HandlerError::FrameDisallowedInState)?;
        s.shutting_down = true;
    }

    *peer_final_session_seq = Some(goodbye.final_session_seq);

    // A peer that states no drain time gets the default.
    let drain_timeout_ms = match goodbye.drain_timeout_ms {
        0 => DEFAULT_DRAIN_TIMEOUT_MS,
        stated => stated,
    };
    *drain_deadline = Some(clock::now() + Duration::from_millis(u64::from(drain_timeout_ms)));

    // Our last sequence, with the drain time we allow the peer.
    let closing = |kind, drain_timeout_ms| {
        let goodbye = codec::GoodbyePayload { reason: None, drain_timeout_ms, final_session_seq: send_seq };
        OutboundFrame::Channel { kind, payload: Payload::write(|buf| codec::encode(&goodbye, buf)) }
    };
    outbound.push(closing(ChannelKind::GoodbyeAck, 0));

    if !*local_goodbye_sent {
        outbound.push(closing(ChannelKind::Goodbye, drain_timeout_ms));
        *local_goodbye_sent = true;
    }

    Ok(())
}
