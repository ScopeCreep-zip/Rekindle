//! A group DM's game lobby (plan E7.2 G6, SK2-G design §5), carried as
//! `IpcRequest::Lobby`. One member hosts a lobby for the game it shows, the
//! other members join or leave it, and the host launches it on a server or
//! closes it; every member folds the same `Lobby*` frames, so all of them
//! show the same lobby.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)).

use rekindle_types::dto::group_lobby::LobbyView;
use rekindle_types::game_server::ServerAddress;

use super::request::{domain, request};
use super::AgentCapability::{ImHistory, ImWrite};

request! {
    /// Open a game lobby in `group_id` for the game we show now: refused
    /// when we show no game, when the group already shows an open lobby, or
    /// when it is not a group we hold. Every other member is told through
    /// the group's chain and shows it with Join enabled. Reversed by
    /// [`Close`].
    #[derive(Debug)]
    Host { group_id: String },
    "LobbyHost", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Join `lobby_id` (32 hex), another member's open lobby in `group_id`:
    /// refused for our own lobby, a lobby already launched or closed, or
    /// one we are already in. Reversed by [`Leave`].
    #[derive(Debug)]
    Join { group_id: String, lobby_id: String },
    "LobbyJoin", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Leave `lobby_id`, a lobby we joined and do not host; the host closes
    /// its own lobby instead ([`Close`]).
    #[derive(Debug)]
    Leave { group_id: String, lobby_id: String },
    "LobbyLeave", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Close `lobby_id`, a lobby we host and have not closed: every member
    /// shows it closed, and no one can join it again.
    #[derive(Debug)]
    Close { group_id: String, lobby_id: String },
    "LobbyClose", Write, Authenticated, Some(ImWrite) => ()
}

request! {
    /// Launch `lobby_id`, a lobby we host with at least one member, on
    /// `server` (`None`: the server our shown game reports, refused when it
    /// reports none). TrustChanging (`LaunchGameLobby`): every member is
    /// sent the address, so the review names it before anything leaves us.
    Launch { group_id: String, lobby_id: String, server: Option<ServerAddress> },
    "LobbyLaunch", Write, Authenticated, Some(ImWrite) => ()
}

/// A server address is a peer's network location: only whether one was
/// named.
impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launch")
            .field("group_id", &self.group_id)
            .field("lobby_id", &self.lobby_id)
            .field("server_named", &self.server.is_some())
            .finish()
    }
}

request! {
    /// The lobby `group_id` shows now (`None` when none), with the Host's
    /// Join, Leave, Launch and Close verdicts for us; composed only from
    /// what we hold.
    #[derive(Debug)]
    Get { group_id: String },
    "LobbyGet", Query, Authenticated, Some(ImHistory) => Option<LobbyView>
}

domain! {
    /// A lobby request. The order is the wire: a request is added at the
    /// end.
    LobbyRequest in Lobby {
        Host,
        Join,
        Leave,
        Close,
        Launch,
        Get,
    }
}
