//! The preferences the Host acts on, one implementation on both hosts: each
//! change is saved, then takes effect at once.
//!
//! What is stored here and sends nothing is taken while the identity is
//! unlocked, attached or not, so a detached network never refuses it. What
//! sends to friends needs an operational host.

use rekindle_db::repo::preferences as stored;
use rekindle_db::rusqlite;
use rekindle_ipc::protocol::preferences::{
    MediaDevicesGet, SetAutoAway, SetGameDetection, SetKeepActivityLog, SetMediaDevice,
    SetReadReceiptsEnabled, SetShareCurrentGame, SetShareGameTotals,
};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, Lane, PreferencesRequest, Refusal};
use rekindle_types::preferences::Preferences;

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;

/// Auto-away's bound: the schema's `CHECK(auto_away_minutes BETWEEN 0 AND
/// 1440)`.
const MAX_AWAY_MINUTES: u32 = 1440;

/// Route one preferences request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: PreferencesRequest,
) -> IpcResponse {
    request.route(&Settings { ctx, state }).await
}

/// What answers every request about the preferences.
struct Settings<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

impl Settings<'_> {
    /// Run `write` for our identity and read the preferences as they then
    /// are, as one job on the database connection. `what` names the
    /// setting.
    async fn save(
        &self,
        what: &str,
        write: impl FnOnce(&mut rusqlite::Connection, &str) -> rusqlite::Result<()> + Send + 'static,
    ) -> Result<Preferences, Refusal> {
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| {
            write(conn, &owner)?;
            stored::load(conn, &owner)
        })
        .await
        .map_err(|e| Refusal::new(500, format!("{what} not saved: {e}")))
    }
}

/// The receipt policy (the outbox) reads the setting from the database.
impl Handle<SetReadReceiptsEnabled> for Settings<'_> {
    async fn handle(&self, request: SetReadReceiptsEnabled) -> Answer<SetReadReceiptsEnabled> {
        self.state.queryable()?;
        self.save("read receipts", move |conn, owner| {
            stored::set_read_receipts_enabled(conn, owner, request.enabled)
        })
        .await
    }
}

/// Turned on, our totals go to every accepted friend; turned off, nothing
/// more is sent, and what friends already received stays with them (the plan
/// removes a friend's copy only with the friendship).
impl Handle<SetShareGameTotals> for Settings<'_> {
    async fn handle(&self, request: SetShareGameTotals) -> Answer<SetShareGameTotals> {
        self.state.serves(Lane::Write)?;
        let prefs = self
            .save("game totals sharing", move |conn, owner| {
                stored::set_share_game_totals(conn, owner, request.enabled)
            })
            .await?;
        if request.enabled {
            super::games::send_totals(self.ctx).await;
        }
        Ok(prefs)
    }
}

/// The scanner starts or stops at once (off, the process table is never
/// read), and the same off-switch forgets the servers we visited (plan E7.2
/// G3).
impl Handle<SetGameDetection> for Settings<'_> {
    async fn handle(&self, request: SetGameDetection) -> Answer<SetGameDetection> {
        self.state.serves(Lane::Write)?;
        let enabled = request.enabled;
        let prefs = self
            .save("game detection", move |conn, owner| {
                stored::set_game_detection_enabled(conn, owner, enabled)?;
                if enabled {
                    return Ok(());
                }
                rekindle_db::repo::recent_servers::clear(conn, owner)
            })
            .await?;
        if enabled {
            let owner = self.ctx.require_owner()?;
            (self.ctx.game)
                .start(self.ctx, &self.ctx.unlock_scope_or_closed(), owner)
                .map_err(|e| Refusal::new(503, format!("game detection not started: {e}")))?;
        } else {
            self.ctx.game.stop().await;
        }
        Ok(prefs)
    }
}

/// Applied over `host::idle`, so an auto-away whose reason went ends now, not
/// at the idle stage's next tick (Xfire cleared auto-away as soon as its
/// reason went). Our presence publishes the status it restores when the
/// network turns ready.
impl Handle<SetAutoAway> for Settings<'_> {
    async fn handle(&self, SetAutoAway { minutes }: SetAutoAway) -> Answer<SetAutoAway> {
        self.state.queryable()?;
        if minutes > MAX_AWAY_MINUTES {
            return Err(Refusal::new(
                400,
                format!("invalid auto-away minutes: {minutes} (at most {MAX_AWAY_MINUTES})"),
            ));
        }
        let prefs = self
            .save("auto-away", move |conn, owner| {
                stored::set_auto_away_minutes(conn, owner, minutes)
            })
            .await?;
        crate::host::idle::apply_now(&self.ctx.own_presence, &self.ctx.idle, minutes).await;
        Ok(prefs)
    }
}

/// The detected game is shown or cleared at once.
impl Handle<SetShareCurrentGame> for Settings<'_> {
    async fn handle(&self, request: SetShareCurrentGame) -> Answer<SetShareCurrentGame> {
        self.state.serves(Lane::Write)?;
        let prefs = self
            .save("game sharing", move |conn, owner| {
                stored::set_share_current_game(conn, owner, request.enabled)
            })
            .await?;
        self.ctx.game.reapply().await;
        Ok(prefs)
    }
}

/// Off clears the feed in the same transaction.
impl Handle<SetKeepActivityLog> for Settings<'_> {
    async fn handle(&self, request: SetKeepActivityLog) -> Answer<SetKeepActivityLog> {
        self.state.queryable()?;
        self.save("activity log setting", move |conn, owner| {
            stored::set_keep_activity_log(conn, owner, request.enabled)
        })
        .await
    }
}

/// The desktop uses the saved ids to change capture or playback in its
/// running session; every frontend reads and writes the same ones.
impl Handle<MediaDevicesGet> for Settings<'_> {
    async fn handle(&self, _: MediaDevicesGet) -> Answer<MediaDevicesGet> {
        let (db, owner) = self.ctx.require_identity()?;
        db.call(move |conn| stored::load(conn, &owner))
            .await
            .map_err(|e| Refusal::new(500, format!("media devices not read: {e}")))
    }
}

impl Handle<SetMediaDevice> for Settings<'_> {
    async fn handle(&self, request: SetMediaDevice) -> Answer<SetMediaDevice> {
        self.save("media device choice", move |conn, owner| {
            let mut prefs = stored::load(conn, owner)?;
            request.choice.apply(&mut prefs);
            stored::save(conn, owner, &prefs)
        })
        .await
    }
}
