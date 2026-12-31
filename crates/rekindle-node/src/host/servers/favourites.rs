//! Our favourite game servers (plan E7.2), on both hosts: stored locally in
//! `favourite_servers`, never sent. Each view carries `invitable`, the
//! Host's answer to whether a `GameInvite` may name it (the game is not
//! hidden and current-game sharing is on), so no frontend decides it.

use rekindle_db::repo::favourite_servers::{self, FavouriteServer};
use rekindle_db::rusqlite::{Connection, Result as Stored};
use rekindle_ipc::protocol::servers::{FavouriteAdd, FavouriteRemove};
use rekindle_ipc::protocol::Refusal;
use rekindle_types::dto::presence::FavouriteServerView;
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

use crate::daemon::dispatch::DaemonContext;

/// Our favourites as they are.
pub(super) async fn list(ctx: &DaemonContext) -> Result<Vec<FavouriteServerView>, Refusal> {
    after(ctx, |_, _| Ok(())).await
}

/// Add or relabel `r`'s server; the activity feed folds it once it is
/// stored (lead decision (51)).
pub(super) async fn add(
    ctx: &DaemonContext,
    r: FavouriteAdd,
) -> Result<Vec<FavouriteServerView>, Refusal> {
    let label = r.label.trim().to_owned();
    let added = SystemEvent::FavouriteServerAdded {
        game_id: r.game_id,
        server: r.server.as_str().to_owned(),
        label: label.clone(),
    };
    let server = FavouriteServer {
        game_id: r.game_id,
        address: r.server.as_str().to_owned(),
        label,
        added_at: ctx.clock.now_ms_i64() / 1000,
    };
    let views = after(ctx, move |conn, owner| {
        favourite_servers::add(conn, owner, &server).map(drop)
    })
    .await?;
    ctx.publish_event(SubscriptionEvent::System(added));
    Ok(views)
}

/// Remove `r`'s server. No journal event names a removal, so the Servers
/// view's worker is told directly.
pub(super) async fn remove(
    ctx: &DaemonContext,
    r: FavouriteRemove,
) -> Result<Vec<FavouriteServerView>, Refusal> {
    let views = after(ctx, move |conn, owner| {
        favourite_servers::remove(conn, owner, r.game_id, r.server.as_str()).map(drop)
    })
    .await?;
    ctx.servers.mark_stale();
    Ok(views)
}

/// Our favourites once `change` is stored.
async fn after(
    ctx: &DaemonContext,
    change: impl FnOnce(&mut Connection, &str) -> Stored<()> + Send + 'static,
) -> Result<Vec<FavouriteServerView>, Refusal> {
    let (db, owner) = ctx.require_identity()?;
    db.call(move |conn| {
        change(conn, &owner)?;
        let shared = rekindle_db::repo::preferences::load(conn, &owner)?.share_current_game;
        let hidden = rekindle_db::repo::hidden_games::list(conn, &owner)?;
        Ok(favourite_servers::list(conn, &owner)?
            .into_iter()
            .map(|f| {
                let invitable = shared && !hidden.contains(&f.game_id);
                view(f, invitable)
            })
            .collect())
    })
    .await
    .map_err(|e| Refusal::new(500, format!("favourite servers: {e}")))
}

fn view(f: FavouriteServer, invitable: bool) -> FavouriteServerView {
    let entry = rekindle_game_detect::GameDatabase::shared().lookup_by_id(f.game_id);
    FavouriteServerView {
        game_id: f.game_id,
        game_name: entry.map_or_else(|| format!("Game {}", f.game_id), |e| e.name.clone()),
        icon_key: entry.and_then(rekindle_game_detect::database::GameEntry::icon_key),
        address: f.address,
        label: f.label,
        added_at: f.added_at,
        invitable,
    }
}
