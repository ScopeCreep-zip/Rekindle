//! Games (plan E7.2), one implementation on both hosts: time played, the hide
//! list, the one launch path (lead decision (50), plan E7.15 IV3), and game
//! invites.
//!
//! The intent gate has already classed a launch by its `JoinSource`
//! (`host::intent_select::game_launch`), and `validation` has checked that
//! the game has a launch method for it.

use rekindle_game_detect::database::GameEntry;
use rekindle_game_detect::installed::SteamLayout;
use rekindle_game_detect::{installed, launcher, GameDatabase};
use rekindle_ipc::protocol::game::{
    FriendTotalsGet, HiddenGet, Hide, InstalledGet, InviteSend, Launch, TotalsGet, Unhide,
};
use rekindle_ipc::protocol::{Answer, GameRequest, Handle, IpcResponse, Refusal};
use rekindle_transport::operations::friend::{game_invite, game_totals};
use rekindle_types::dto::presence::{HiddenGameView, InstalledGameView};
use rekindle_utils::paths::AppRoots;

use super::friends::answered;
use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::adapters::friends::HostFriends;

/// Route one game request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: GameRequest,
) -> IpcResponse {
    match state.serves(request.lane()) {
        Ok(()) => request.route(&Games { ctx }).await,
        Err(refused) => refused.into(),
    }
}

/// Our totals to every accepted friend, while totals sharing is on.
pub(super) async fn send_totals(ctx: &DaemonContext) {
    let reached = game_totals::send_to_friends(&HostFriends::of(ctx)).await;
    tracing::debug!(reached, "game totals sent to friends");
}

/// What answers every request about games.
struct Games<'a> {
    ctx: &'a DaemonContext,
}

impl Games<'_> {
    /// The hide list, named and given icon keys from the bundled database.
    async fn hidden(&self) -> Answer<HiddenGet> {
        let (db, owner) = self.ctx.require_identity()?;
        let ids = db
            .call(move |conn| rekindle_db::repo::hidden_games::list(conn, &owner))
            .await
            .map_err(|e| Refusal::new(500, format!("hide list not read: {e}")))?;
        let database = GameDatabase::shared();
        Ok(ids
            .into_iter()
            .map(|game_id| {
                let (game_name, icon_key) = shown(database, game_id);
                HiddenGameView {
                    game_id,
                    game_name,
                    icon_key,
                }
            })
            .collect())
    }

    /// The list changes, the shown game follows it, and our totals go again
    /// so friends' copies, which each frame replaces, drop a newly hidden
    /// game.
    async fn set_hidden(&self, game_id: u32, hidden: bool) -> Answer<HiddenGet> {
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| {
            if hidden {
                rekindle_db::repo::hidden_games::hide(conn, &owner, game_id)
            } else {
                rekindle_db::repo::hidden_games::unhide(conn, &owner, game_id)
            }
        })
        .await
        .map_err(|e| Refusal::new(500, format!("hide list not saved: {e}")))?;
        self.ctx.game.reapply().await;
        send_totals(self.ctx).await;
        self.hidden().await
    }
}

/// `game_sessions` summed per game, each named and given its icon key from
/// the bundled database.
impl Handle<TotalsGet> for Games<'_> {
    async fn handle(&self, _: TotalsGet) -> Answer<TotalsGet> {
        let (db, owner) = self.ctx.require_identity()?;
        let totals = db
            .call(move |conn| rekindle_db::repo::game_sessions::totals(conn, &owner))
            .await
            .map_err(|e| Refusal::new(500, format!("game totals not read: {e}")))?;
        Ok(crate::host::game::total_views(&totals))
    }
}

impl Handle<FriendTotalsGet> for Games<'_> {
    async fn handle(&self, request: FriendTotalsGet) -> Answer<FriendTotalsGet> {
        let (db, owner) = self.ctx.require_identity()?;
        let totals = db
            .call(move |conn| {
                rekindle_db::repo::friend_game_totals::of(conn, &owner, &request.public_key)
            })
            .await
            .map_err(|e| Refusal::new(500, format!("friend's game totals not read: {e}")))?;
        Ok(crate::host::game::total_views(&totals))
    }
}

impl Handle<HiddenGet> for Games<'_> {
    async fn handle(&self, _: HiddenGet) -> Answer<HiddenGet> {
        self.hidden().await
    }
}

impl Handle<Hide> for Games<'_> {
    async fn handle(&self, request: Hide) -> Answer<Hide> {
        self.set_hidden(request.game_id, true).await
    }
}

impl Handle<Unhide> for Games<'_> {
    async fn handle(&self, request: Unhide) -> Answer<Unhide> {
        self.set_hidden(request.game_id, false).await
    }
}

/// Steam's installed games and the OS's own native games present (both read
/// only while game detection is on, threat model I10) with the games we have
/// played, minus the hide list.
impl Handle<InstalledGet> for Games<'_> {
    async fn handle(&self, _: InstalledGet) -> Answer<InstalledGet> {
        let (db, owner) = self.ctx.require_identity()?;
        let (detection, played, hidden) = db
            .call(move |conn| {
                let prefs = rekindle_db::repo::preferences::load(conn, &owner)?;
                let played = rekindle_db::repo::game_sessions::totals(conn, &owner)?;
                let hidden = rekindle_db::repo::hidden_games::list(conn, &owner)?;
                Ok((prefs.game_detection_enabled, played, hidden))
            })
            .await
            .map_err(|e| Refusal::new(500, format!("games not read: {e}")))?;
        let apps = self.ctx.root.apps.clone();
        rekindle_lifecycle::run_blocking(move || {
            let database = GameDatabase::shared();
            let (steam, native) = if detection {
                (
                    installed::scan_steam(&apps),
                    installed::native_installed(database, SteamLayout::CURRENT, &apps),
                )
            } else {
                Default::default()
            };
            let played: Vec<u32> = played.iter().map(|total| total.game_id).collect();
            installed::installed_games(database, &steam, &native, &played, &hidden)
                .into_iter()
                .map(|game_id| installed_view(database, &apps, game_id))
                .collect()
        })
        .await
        .map_err(|e| Refusal::new(500, format!("installed games not read: {e}")))
    }
}

/// The OS opens the launch URI or the native app, read under the Host's own
/// roots. A launch to a server is a visit (plan E7.2 G3: `recent_servers`).
impl Handle<Launch> for Games<'_> {
    async fn handle(&self, request: Launch) -> Answer<Launch> {
        let Launch {
            game_id, server, ..
        } = request;
        let (apps, to) = (self.ctx.root.apps.clone(), server.clone());
        rekindle_lifecycle::run_blocking(move || {
            launcher::launch(GameDatabase::shared(), &apps, game_id, to.as_ref())
        })
        .await
        .map_err(|e| Refusal::new(500, format!("game not launched: {e}")))?
        .map_err(|e| Refusal::new(500, format!("game not launched: {e}")))?;
        if let Some(server) = server {
            crate::host::servers::visited(self.ctx, game_id, &server).await;
        }
        Ok(())
    }
}

/// Refused for a non-friend, a hidden game, and while `share_current_game` is
/// off. Joining an invite is [`Launch`] with `source: Invite`, the same act
/// as "Join Game" from a friend's presence.
impl Handle<InviteSend> for Games<'_> {
    async fn handle(&self, request: InviteSend) -> Answer<InviteSend> {
        let friends = HostFriends::of(self.ctx);
        let (to, game, server) = (&request.public_key, request.game_id, request.server);
        answered(game_invite::send(&friends, to, game, server).await)
    }
}

/// A game's name and icon key in the bundled database.
fn shown(database: &GameDatabase, game_id: u32) -> (String, Option<String>) {
    let entry = database.lookup_by_id(game_id);
    (
        entry.map_or_else(|| format!("Game {game_id}"), |entry| entry.name.clone()),
        entry.and_then(GameEntry::icon_key),
    )
}

fn installed_view(database: &GameDatabase, apps: &AppRoots, game_id: u32) -> InstalledGameView {
    let (game_name, icon_key) = shown(database, game_id);
    InstalledGameView {
        game_id,
        game_name,
        icon_key,
        launchable: database
            .lookup_by_id(game_id)
            .is_some_and(|entry| launcher::launchable(entry, SteamLayout::CURRENT, apps)),
    }
}
