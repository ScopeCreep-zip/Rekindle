//! Our own presence (plan E1.1), one implementation on both hosts, over
//! `host::own_presence`.

use std::future::{ready, Future};

use rekindle_ipc::protocol::presence::{GameClear, GameSet, Get, Set, SetMessage};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, Lane, PresenceRequest, Refusal};
use rekindle_types::game_server::ServerAddress;
use rekindle_types::presence::SessionStatus;

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::own_presence::Game;

/// Route one presence request: the router's one arm for the domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: PresenceRequest,
) -> IpcResponse {
    request.route(&Presence { ctx, state }).await
}

/// What answers every request about our own presence.
struct Presence<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

impl Presence<'_> {
    /// Show `game`, or none. A change that did not publish is shown here and
    /// goes out with the next beat.
    async fn show(&self, game: Option<Game>) -> Answer<GameSet> {
        if let Err(e) = self.ctx.own_presence.set_game(game).await {
            tracing::warn!(error = %e, "game not published");
        }
        Ok(self.ctx.own_presence.view())
    }
}

/// The status the user picked. Taken while the identity is unlocked,
/// attached or not (Discord and Signal apply your status at once): it is ours
/// to show, and our presence publishes a new beat with it when the network
/// turns ready (`OwnPresence::publish_on_ready`), never a held one (presence
/// beats are never held, `rekindle-record-pool` `durable.rs`).
impl Handle<Set> for Presence<'_> {
    async fn handle(&self, Set { status }: Set) -> Answer<Set> {
        self.state.queryable()?;
        let ctx = self.ctx;
        let was_invisible = ctx.own_presence.status() == SessionStatus::Invisible;
        {
            let _membership = ctx.friend_stores.group_membership_gate.lock().await;
            if status == SessionStatus::Invisible {
                ctx.group_rings.ack_permits.revoke_all();
            }
            ctx.own_presence.set_status(status).await;
        }
        if was_invisible && status != SessionStatus::Invisible {
            // The receipts held while Invisible go now (plan E2.5).
            let host = crate::host::adapters::friends::HostFriends::of(ctx);
            crate::host::adapters::calls::flush(&host).await;
            ctx.unlock_scope_or_closed()
                .spawn_or_drop("held dm acks", async move {
                    rekindle_transport::operations::dm::ack::flush_held(&host).await;
                });
        }
        Ok(ctx.own_presence.view())
    }
}

impl Handle<SetMessage> for Presence<'_> {
    async fn handle(&self, request: SetMessage) -> Answer<SetMessage> {
        self.state.serves(Lane::Write)?;
        if let Err(e) = self.ctx.own_presence.set_message(request.message).await {
            tracing::warn!(error = %e, "status message not published");
        }
        Ok(self.ctx.own_presence.view())
    }
}

impl Handle<Get> for Presence<'_> {
    fn handle(&self, _: Get) -> impl Future<Output = Answer<Get>> + Send {
        ready(
            self.state
                .queryable()
                .map(|()| self.ctx.own_presence.view()),
        )
    }
}

/// A game set by hand, until the detector's next change.
impl Handle<GameSet> for Presence<'_> {
    async fn handle(&self, request: GameSet) -> Answer<GameSet> {
        self.state.serves(Lane::Write)?;
        let server_address = (request.server_address.as_deref())
            .map(ServerAddress::parse)
            .transpose()
            .map_err(|e| Refusal::new(400, format!("invalid server address: {e}")))?;
        let played_ms = u64::from(request.elapsed_seconds) * 1000;
        self.show(Some(Game {
            id: request.game_id.unwrap_or(0),
            name: request.game_name,
            server_info: None,
            server_address,
            started_at_ms: self.ctx.clock.now_ms().saturating_sub(played_ms),
        }))
        .await
    }
}

impl Handle<GameClear> for Presence<'_> {
    async fn handle(&self, _: GameClear) -> Answer<GameClear> {
        self.state.serves(Lane::Write)?;
        self.show(None).await
    }
}
