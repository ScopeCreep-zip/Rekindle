//! The Servers view (plan E7.2 G3, SK2-G design §3), carried as
//! `IpcRequest::Servers`: the view itself, forgetting a server we visited,
//! our favourites, and asking every listed server what it runs. The view and
//! the favourites read what our own identity holds; which servers we keep is
//! the user's own, so no agent adds or forgets one.

use rekindle_types::dto::presence::FavouriteServerView;
use rekindle_types::dto::servers::{RefreshAnswer, ServersView};
use rekindle_types::game_server::ServerAddress;

use super::request::{domain, request};
use super::AgentCapability;

request! {
    /// Our favourites, the servers we recently visited, our friends'
    /// servers (presence and game invites) and each community's list,
    /// every row with the Host's Join, add-favourite and remove verdicts.
    /// Composed only from what we hold.
    #[derive(Debug)]
    View,
    "ServersView", Query, Authenticated, Some(AgentCapability::IdentityRead) => ServersView
}

request! {
    /// Forget a recently visited server. The view as it now is.
    RecentRemove { game_id: u32, server: ServerAddress },
    "RecentServerRemove", Write, Authenticated, None => ServersView
}

request! {
    /// Our favourite game servers (plan E7.2), each with whether an invite
    /// may name it (`invitable`: not a hidden game, current-game sharing on).
    #[derive(Debug)]
    FavouritesGet,
    "FavouriteServersGet", Query, Authenticated, Some(AgentCapability::IdentityRead)
        => Vec<FavouriteServerView>
}

request! {
    /// Add a favourite game server, or relabel one (plan E7.2): `server` is
    /// parsed on deserialize, `label` at most 64 characters. The list as it
    /// now is.
    FavouriteAdd { game_id: u32, server: ServerAddress, label: String },
    "FavouriteServerAdd", Write, Authenticated, None => Vec<FavouriteServerView>
}

request! {
    /// Remove a favourite game server (plan E7.2). The list as it now is.
    FavouriteRemove { game_id: u32, server: ServerAddress },
    "FavouriteServerRemove", Write, Authenticated, None => Vec<FavouriteServerView>
}

request! {
    /// Ask every listed server what it is running (plan E7.2 G4): the
    /// user's Refresh only, since a query shows our IP address to the
    /// server. The rows' answers come through `ServersViewChanged`.
    #[derive(Debug)]
    Refresh,
    "ServersRefresh", Write, Authenticated, None => RefreshAnswer
}

/// A server's address is a peer's network location: only the game is logged.
macro_rules! debug_game_only {
    ($($request:ident),+) => {$(
        impl std::fmt::Debug for $request {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($request))
                    .field("game_id", &self.game_id)
                    .finish_non_exhaustive()
            }
        }
    )+};
}
debug_game_only!(RecentRemove, FavouriteAdd, FavouriteRemove);

domain! {
    /// A Servers view request. The order is the wire: a request is added at
    /// the end.
    ServersRequest in Servers {
        View,
        RecentRemove,
        FavouritesGet,
        FavouriteAdd,
        FavouriteRemove,
        Refresh,
    }
}
