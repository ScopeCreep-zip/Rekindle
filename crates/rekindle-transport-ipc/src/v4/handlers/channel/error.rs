//! CHANNEL_ERROR handler — records the peer's error and moves the session
//! to its terminal state; the Control lane ends the session with it
//! (`SessionOutcome::ChannelError`).

use crate::v4::codec::channel::error::{self as codec, ErrorPayload};
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;

pub fn handle(
    shared: &SessionStateHandle,
    peer_error: &mut Option<ErrorPayload>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let error = codec::decode(payload)?;
    tracing::warn!(code = ?error.code, message = %error.message, "peer sent CHANNEL_ERROR");
    shared
        .write()
        .session_state
        .apply(SessionEvent::ChannelErrorReceived)
        .map_err(|_| HandlerError::FrameDisallowedInState)?;
    *peer_error = Some(error);
    Ok(())
}
