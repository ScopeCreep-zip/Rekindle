//! CHANNEL_ERROR handler — records the peer's error and moves the session
//! to its terminal state; the Control lane ends the session with it
//! (`SessionOutcome::ChannelError`).

use crate::v4::codec::channel::error as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;
use crate::v4::wire::failure::FailureCode;

/// The CHANNEL_ERROR a peer ended the session with, kept until the
/// session's outcome is made of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerError {
    pub code: FailureCode,
    /// The frame of ours the peer's error is about, when it named one.
    pub cause: Option<codec::Cause>,
    pub message: String,
}

pub fn handle(
    shared: &SessionStateHandle,
    peer_error: &mut Option<PeerError>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let error = codec::decode(payload)?;
    tracing::warn!(code = ?error.code, cause = ?error.cause, message = %error.message, "peer sent CHANNEL_ERROR");
    shared
        .write()
        .session_state
        .apply(SessionEvent::ChannelErrorReceived)
        .map_err(|_| HandlerError::FrameDisallowedInState)?;
    // The one place a decoded detail is kept beyond its frame.
    *peer_error = Some(PeerError { code: error.code, cause: error.cause, message: error.message.as_str().to_owned() });
    Ok(())
}
