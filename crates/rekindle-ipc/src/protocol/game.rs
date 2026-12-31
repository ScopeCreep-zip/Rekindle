//! Games (plan E7.2), carried as `IpcRequest::Game`: how long we and our
//! friends played, the hide list, the games we can launch, launching one, and
//! inviting a friend to a server.

use rekindle_types::dto::presence::{GameTotalView, HiddenGameView, InstalledGameView};
use rekindle_types::game_server::{JoinSource, ServerAddress};

use super::request::{domain, request};
use super::AgentCapability;

request! {
    /// Our time in each detected game and when we last played it, the most
    /// recent first.
    #[derive(Debug)]
    TotalsGet,
    "GameTotalsGet", Query, Authenticated, Some(AgentCapability::IdentityRead)
        => Vec<GameTotalView>
}

request! {
    /// A friend's time in each game, as they last shared it
    /// (`friend_game_totals`); empty when they share none.
    #[derive(Debug)]
    FriendTotalsGet { public_key: String },
    "FriendGameTotalsGet", Query, Authenticated, Some(AgentCapability::FriendsRead)
        => Vec<GameTotalView>
}

request! {
    /// The games on the hide list.
    #[derive(Debug)]
    HiddenGet,
    "HiddenGamesGet", Query, Authenticated, Some(AgentCapability::IdentityRead)
        => Vec<HiddenGameView>
}

request! {
    /// Hide a game from everyone: never our shown game, never in the totals
    /// friends receive; still recorded locally. The hide list as it now is.
    #[derive(Debug)]
    Hide { game_id: u32 },
    "GameHide", Write, Authenticated, None => Vec<HiddenGameView>
}

request! {
    /// Take a game off the hide list. The hide list as it now is.
    #[derive(Debug)]
    Unhide { game_id: u32 },
    "GameUnhide", Write, Authenticated, None => Vec<HiddenGameView>
}

request! {
    /// The games we can launch (plan E7.15 IV3): the bundled database's
    /// games Steam has installed (read only while game detection is on),
    /// with the games we have played, minus the hide list.
    #[derive(Debug)]
    InstalledGet,
    "InstalledGamesGet", Query, Authenticated, Some(AgentCapability::IdentityRead)
        => Vec<InstalledGameView>
}

request! {
    /// Launch a game, to `server` when given (lead decision (50)): the one
    /// launch path for every frontend. `source` says where the address came
    /// from and so the intent class: a peer's address is TrustChanging, the
    /// review naming it; our own favourite or an installed game is Routine.
    /// `Installed` takes no server, every other source one. No agent starts
    /// a process on the user's machine.
    Launch { game_id: u32, server: Option<ServerAddress>, source: JoinSource },
    "GameLaunch", Write, Authenticated, None => ()
}

/// A server's address is where a peer can be found.
impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launch")
            .field("game_id", &self.game_id)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

request! {
    /// Invite an accepted friend to join us on a game server: a
    /// ratchet-sealed `GameInvite` (0x0170) through the outbox. `server` is
    /// parsed on decode, so no unparsed address enters. Refused for a hidden
    /// game and while `share_current_game` is off. The outbox id.
    InviteSend { public_key: String, game_id: u32, server: ServerAddress },
    "GameInviteSend", Write, Authenticated, Some(AgentCapability::ImWrite) => String
}

impl std::fmt::Debug for InviteSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InviteSend")
            .field("public_key", &self.public_key)
            .field("game_id", &self.game_id)
            .finish_non_exhaustive()
    }
}

domain! {
    /// A request about games. The order is the wire: a request is added at
    /// the end.
    GameRequest in Game {
        TotalsGet,
        FriendTotalsGet,
        HiddenGet,
        Hide,
        Unhide,
        InstalledGet,
        Launch,
        InviteSend,
    }
}
