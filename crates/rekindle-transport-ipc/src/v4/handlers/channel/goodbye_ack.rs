//! CHANNEL_GOODBYE_ACK handler, and the one rule for when a close is
//! complete.
//!
//! A close is two GOODBYEs and their acknowledgements. This end's part is
//! done when the peer has acknowledged its GOODBYE and it has taken the
//! peer's (which it acknowledges as it takes it). The two arrive in either
//! order: the end that says GOODBYE first is sent the acknowledgement and
//! then the peer's GOODBYE; the end that answers takes the GOODBYE and then
//! the acknowledgement of its own. Each handler records its half and asks
//! [`complete`], so neither order leaves an end waiting for the other to
//! hang up.

use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::session::state::SessionEvent;

/// Take the peer's acknowledgement of this end's GOODBYE. One that
/// acknowledges a GOODBYE this end has not said records nothing.
pub fn handle(
    shared: &SessionStateHandle,
    local_goodbye_sent: bool,
    local_goodbye_acked: &mut bool,
    peer_said_goodbye: bool,
    _payload: &[u8],
) -> Result<(), HandlerError> {
    if local_goodbye_sent {
        *local_goodbye_acked = true;
    }
    complete(shared, *local_goodbye_acked, peer_said_goodbye)
}

/// Close the session if the close is complete: this end's GOODBYE
/// acknowledged, and the peer's taken.
///
/// # Errors
///
/// `FrameDisallowedInState` when the session's state does not take the
/// close's completion.
pub fn complete(
    shared: &SessionStateHandle,
    local_goodbye_acked: bool,
    peer_said_goodbye: bool,
) -> Result<(), HandlerError> {
    if local_goodbye_acked && peer_said_goodbye {
        shared
            .write()
            .session_state
            .apply(SessionEvent::BothGoodbyeAcked)
            .map_err(|_| HandlerError::FrameDisallowedInState)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::v4::io::control_loop::shared_state::SharedSessionState;
    use crate::v4::session::state::SessionState;

    fn draining() -> SessionStateHandle {
        Arc::new(parking_lot::RwLock::new(SharedSessionState { session_state: SessionState::Draining }))
    }

    fn state(shared: &SessionStateHandle) -> SessionState {
        shared.read().session_state
    }

    /// The end that said GOODBYE first is acknowledged before the peer's
    /// GOODBYE reaches it: the close completes when that GOODBYE is taken.
    #[test]
    fn the_end_that_said_goodbye_first_closes_when_it_takes_the_peers() {
        let shared = draining();
        let mut acked = false;
        handle(&shared, true, &mut acked, false, &[]).expect("an acknowledgement is taken while closing");
        assert!(acked);
        assert_eq!(state(&shared), SessionState::Draining, "the peer has yet to say GOODBYE");
        complete(&shared, acked, true).expect("the peer's GOODBYE completes the close");
        assert_eq!(state(&shared), SessionState::Closed);
    }

    /// The end that answers takes the GOODBYE first: the close completes
    /// when its own is acknowledged.
    #[test]
    fn the_end_that_answered_closes_when_its_own_goodbye_is_acknowledged() {
        let shared = draining();
        let mut acked = false;
        complete(&shared, acked, true).expect("a GOODBYE taken with this end's unacknowledged completes nothing");
        assert_eq!(state(&shared), SessionState::Draining);
        handle(&shared, true, &mut acked, true, &[]).expect("the acknowledgement completes the close");
        assert_eq!(state(&shared), SessionState::Closed);
    }

    /// An acknowledgement of a GOODBYE this end never said is no half of a
    /// close.
    #[test]
    fn an_acknowledgement_of_a_goodbye_never_said_records_nothing() {
        let shared = draining();
        let mut acked = false;
        handle(&shared, false, &mut acked, true, &[]).expect("it is taken and changes nothing");
        assert!(!acked);
        assert_eq!(state(&shared), SessionState::Draining);
    }
}
