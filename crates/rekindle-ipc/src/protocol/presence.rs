//! Our own presence, carried as `IpcRequest::Presence`: the status we pick,
//! our status message, and a game set by hand. Each change answers our
//! presence as it now is.
//!
//! Text the user wrote reaches no log: only its length does.

use rekindle_types::dto::presence::OwnPresenceView;
use rekindle_types::presence::SessionStatus;

use super::request::{domain, request};
use super::AgentCapability;

request! {
    /// Set our status. `Offline` is refused: only the host's teardown
    /// writes it; "Appear Offline" is `Invisible`, which peers cannot tell
    /// from it.
    #[derive(Debug)]
    Set { status: SessionStatus },
    "PresenceSet", Write, Authenticated, Some(AgentCapability::PresenceWrite) => OwnPresenceView
}

request! {
    /// Set our status message (`MAX_STATUS_LEN`).
    SetMessage { message: String },
    "PresenceSetMessage", Write, Authenticated, Some(AgentCapability::PresenceWrite)
        => OwnPresenceView
}

impl std::fmt::Debug for SetMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetMessage")
            .field("message_len", &self.message.len())
            .finish()
    }
}

request! {
    /// Our own status, message, game and idle state.
    #[derive(Debug)]
    Get,
    "PresenceGet", Query, Authenticated, Some(AgentCapability::IdentityRead) => OwnPresenceView
}

request! {
    /// Show a game set by hand, until the detector's next change.
    #[derive(Debug)]
    GameSet {
        game_name: String,
        game_id: Option<u32>,
        elapsed_seconds: u32,
        server_address: Option<String>,
    },
    "GamePresenceSet", Write, Authenticated, Some(AgentCapability::PresenceWrite)
        => OwnPresenceView
}

request! {
    /// Show no game.
    #[derive(Debug)]
    GameClear,
    "GamePresenceClear", Write, Authenticated, Some(AgentCapability::PresenceWrite)
        => OwnPresenceView
}

domain! {
    /// A request about our own presence. The order is the wire: a request
    /// is added at the end.
    PresenceRequest in Presence {
        Set,
        SetMessage,
        Get,
        GameSet,
        GameClear,
    }
}
