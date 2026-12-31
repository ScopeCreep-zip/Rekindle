//! The Servers view (plan E7.2 G3, SK2-G design §3; Xfire's Servers tab):
//! `ServersView` composes it from what we hold, `RecentServerRemove`
//! forgets a visited server, and one worker pushes the view again
//! (`SystemEvent::ServersViewChanged`) when what it shows changes. The same
//! request path serves the desktop, the TUI and the CLI (decisions 51, 52).

mod compose;
mod favourites;
pub(crate) mod refresh;
mod worker;

use std::collections::VecDeque;

use rekindle_db::repo::recent_servers::{self, RecentServer};
use rekindle_ipc::protocol::servers::{
    FavouriteAdd, FavouriteRemove, FavouritesGet, RecentRemove, Refresh, View,
};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, Refusal, ServersRequest};
use rekindle_types::dto::servers::ServersView;
use rekindle_types::game_server::ServerAddress;
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

use crate::daemon::dispatch::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;

pub(crate) use compose::compose;
use worker::push;
pub(crate) use worker::run_worker;

/// How many received game invites the view keeps (newest first).
pub(crate) const MAX_INVITES: usize = 20;

/// A friend's game invite as the Friends category shows it: held in
/// memory for the session only, like Xfire's invites (never stored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeldInvite {
    pub peer_key: String,
    pub game_id: u32,
    pub server: String,
}

/// The session's received game invites (`ctx.servers`), the worker's
/// trigger for a change no journal event names (a favourite removed), and
/// the Refresh's port and answers (plan E7.2 G4).
#[derive(Debug)]
pub(crate) struct ServersState {
    invites: parking_lot::Mutex<VecDeque<HeldInvite>>,
    stale: tokio::sync::Notify,
    pub(crate) refresh: refresh::RefreshState,
}

impl ServersState {
    /// Over the Host's server-query port (`HostConfig::server_query`).
    pub(crate) fn new(
        query: std::sync::Arc<dyn rekindle_game_detect::server_query::ServerQuery>,
    ) -> Self {
        Self {
            invites: parking_lot::Mutex::default(),
            stale: tokio::sync::Notify::new(),
            refresh: refresh::RefreshState::new(query),
        }
    }

    /// Hold `invite` first; a repeat moves to the front, the oldest past
    /// [`MAX_INVITES`] goes.
    pub(crate) fn hold(&self, invite: HeldInvite) {
        let mut held = self.invites.lock();
        held.retain(|i| *i != invite);
        held.push_front(invite);
        held.truncate(MAX_INVITES);
    }

    pub(crate) fn invites(&self) -> Vec<HeldInvite> {
        self.invites.lock().iter().cloned().collect()
    }

    /// What the view shows changed without a journal event: the worker
    /// composes again one coalescing period later. A mark made while the
    /// worker is busy is kept (one permit), never lost.
    pub(crate) fn mark_stale(&self) {
        self.stale.notify_one();
    }

    /// Resolves at the next [`Self::mark_stale`].
    pub(super) async fn marked_stale(&self) {
        self.stale.notified().await;
    }

    /// The session ended.
    pub(crate) fn clear(&self) {
        self.invites.lock().clear();
        self.refresh.clear();
    }
}

/// Route one Servers request: the router's one arm for the domain. Each is
/// taken while the identity is unlocked, attached or not: the lists are
/// local, and a Refresh asks the game servers, not the network we attach to.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: ServersRequest,
) -> IpcResponse {
    if let Err(refused) = state.queryable() {
        return refused.into();
    }
    request.route(&Servers { ctx }).await
}

/// What answers every Servers request.
struct Servers<'a> {
    ctx: &'a DaemonContext,
}

impl Handle<View> for Servers<'_> {
    async fn handle(&self, _: View) -> Answer<View> {
        compose(self.ctx).await
    }
}

impl Handle<RecentRemove> for Servers<'_> {
    async fn handle(&self, r: RecentRemove) -> Answer<RecentRemove> {
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| recent_servers::remove(conn, &owner, r.game_id, r.server.as_str()))
            .await
            .map_err(|e| Refusal::new(500, format!("recent server not removed: {e}")))?;
        compose_and_push(self.ctx).await
    }
}

impl Handle<FavouritesGet> for Servers<'_> {
    async fn handle(&self, _: FavouritesGet) -> Answer<FavouritesGet> {
        favourites::list(self.ctx).await
    }
}

impl Handle<FavouriteAdd> for Servers<'_> {
    async fn handle(&self, r: FavouriteAdd) -> Answer<FavouriteAdd> {
        favourites::add(self.ctx, r).await
    }
}

impl Handle<FavouriteRemove> for Servers<'_> {
    async fn handle(&self, r: FavouriteRemove) -> Answer<FavouriteRemove> {
        favourites::remove(self.ctx, r).await
    }
}

impl Handle<Refresh> for Servers<'_> {
    async fn handle(&self, _: Refresh) -> Answer<Refresh> {
        refresh::start(self.ctx).await
    }
}

/// Compose the view and push it to every window showing it.
async fn compose_and_push(ctx: &DaemonContext) -> Result<ServersView, Refusal> {
    let view = compose(ctx).await?;
    ctx.publish_event(SubscriptionEvent::System(SystemEvent::ServersViewChanged {
        view: view.clone(),
    }));
    Ok(view)
}

/// We visited `server` for `game_id` (our presence shows it, or we launched
/// to it): record it in `recent_servers` and push the view.
pub(crate) async fn visited(ctx: &DaemonContext, game_id: u32, server: &ServerAddress) {
    let Ok((db, owner)) = ctx.require_identity() else {
        return;
    };
    let recent = RecentServer {
        game_id,
        address: server.as_str().to_owned(),
        last_seen: ctx.clock.now_ms_i64() / 1000,
    };
    let stored = db
        .call(move |conn| {
            recent_servers::touch(conn, &owner, &recent)?;
            Ok(())
        })
        .await;
    if let Err(e) = stored {
        tracing::warn!(game_id, ?e, "recent server not stored");
        return;
    }
    if let Err(refused) = compose_and_push(ctx).await {
        tracing::warn!(
            game_id,
            code = refused.code,
            "the Servers view was not pushed"
        );
    }
}
