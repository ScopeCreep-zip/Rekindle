//! Direct messages, the outbox, the disappearing-message timer, group DMs
//! and their lobbies on both hosts (plans E2.3, E2.5, E2.6, E7.1): each
//! request runs the ported operation (`operations::{dm, group_dm}`) over
//! the Host (`HostFriends`), and answers with the type the request names
//! (`rekindle_ipc::protocol::Request::Answer`).

use rekindle_ipc::protocol::{
    disappearing, dm as direct, group_dm as group, lobby, outbox, DisappearingRequest, DmRequest,
    GroupDmRequest, Handle, IpcResponse, Lane, LobbyRequest, OutboxRequest, Refusal,
};
use rekindle_transport::operations::dm::NewText;
use rekindle_transport::operations::group_dm::lobby::LobbyStep;
use rekindle_transport::operations::{dm, group_dm};
use rekindle_types::subscription_events::ConversationContext;

use super::friends::{answered, refused_in, Answer};
use super::DaemonContext;
use crate::daemon::DaemonState;
use crate::host::adapters::friends::HostFriends;
use crate::host::gate::Acknowledged;

/// What answers every request of these five domains.
struct Direct<'a> {
    ctx: &'a DaemonContext,
    host: HostFriends,
    /// What committing the request's review acknowledged: a send or a retry
    /// that was held on a peer's verified key changing acknowledges the
    /// change with its own write.
    acknowledged: Acknowledged,
}

/// The handler for a request in `lane`, unless the Host's state refuses it.
fn direct(
    ctx: &DaemonContext,
    state: DaemonState,
    lane: Lane,
    acknowledged: Acknowledged,
) -> Result<Direct<'_>, IpcResponse> {
    match refused_in(state, lane) {
        Some(refused) => Err(refused),
        None => Ok(Direct {
            ctx,
            host: HostFriends::of(ctx),
            acknowledged,
        }),
    }
}

/// Route one direct-message request: the router's one arm for the domain.
pub(crate) async fn messages(
    ctx: &DaemonContext,
    state: DaemonState,
    request: DmRequest,
    acknowledged: Acknowledged,
) -> IpcResponse {
    match direct(ctx, state, request.lane(), acknowledged) {
        Ok(handler) => request.route(&handler).await,
        Err(refused) => refused,
    }
}

/// Route one outbox request.
pub(crate) async fn outbox(
    ctx: &DaemonContext,
    state: DaemonState,
    request: OutboxRequest,
    acknowledged: Acknowledged,
) -> IpcResponse {
    match direct(ctx, state, request.lane(), acknowledged) {
        Ok(handler) => request.route(&handler).await,
        Err(refused) => refused,
    }
}

/// Route one disappearing-timer request.
pub(crate) async fn timer(
    ctx: &DaemonContext,
    state: DaemonState,
    request: DisappearingRequest,
) -> IpcResponse {
    match direct(ctx, state, request.lane(), Acknowledged::NOTHING) {
        Ok(handler) => request.route(&handler).await,
        Err(refused) => refused,
    }
}

/// Route one group-DM request.
pub(crate) async fn group(
    ctx: &DaemonContext,
    state: DaemonState,
    request: GroupDmRequest,
    acknowledged: Acknowledged,
) -> IpcResponse {
    match direct(ctx, state, request.lane(), acknowledged) {
        Ok(handler) => request.route(&handler).await,
        Err(refused) => refused,
    }
}

/// Route one lobby request.
pub(crate) async fn lobby(
    ctx: &DaemonContext,
    state: DaemonState,
    request: LobbyRequest,
) -> IpcResponse {
    match direct(ctx, state, request.lane(), Acknowledged::NOTHING) {
        Ok(handler) => request.route(&handler).await,
        Err(refused) => refused,
    }
}

impl Handle<direct::Send> for Direct<'_> {
    async fn handle(&self, r: direct::Send) -> Answer<direct::Send> {
        let text = NewText {
            body: &r.body,
            reply_to: r.reply_to.as_deref(),
            draft: r.draft,
        };
        let key_change = self.acknowledged.key_change;
        answered(dm::send_dm(&self.host, &r.peer_key, text, key_change).await)
    }
}

impl Handle<direct::Typing> for Direct<'_> {
    async fn handle(&self, r: direct::Typing) -> Answer<direct::Typing> {
        let conversation = ConversationContext::Dm {
            peer_key: r.peer_key,
        };
        answered(dm::report_draft(&self.host, &conversation, r.typing).await)
    }
}

impl Handle<direct::Inbox> for Direct<'_> {
    async fn handle(&self, r: direct::Inbox) -> Answer<direct::Inbox> {
        answered(dm::inbox(&self.host, r.peer_key, r.limit).await)
    }
}

impl Handle<direct::History> for Direct<'_> {
    async fn handle(&self, r: direct::History) -> Answer<direct::History> {
        let conversation = ConversationContext::Dm {
            peer_key: r.peer_key,
        };
        answered(dm::history(&self.host, conversation, r.limit, r.before).await)
    }
}

impl Handle<outbox::Retry> for Direct<'_> {
    async fn handle(&self, r: outbox::Retry) -> Answer<outbox::Retry> {
        let key_change = self.acknowledged.key_change;
        answered(dm::retry_send(&self.host, &r.client_id, key_change).await)
    }
}

impl Handle<outbox::Discard> for Direct<'_> {
    async fn handle(&self, r: outbox::Discard) -> Answer<outbox::Discard> {
        answered(dm::discard_send(&self.host, &r.client_id).await)
    }
}

impl Handle<disappearing::Set> for Direct<'_> {
    async fn handle(&self, r: disappearing::Set) -> Answer<disappearing::Set> {
        let kind = crate::validation::conversation_kind(&r.conversation);
        answered(dm::disappearing::set(&self.host, &r.conversation, kind, r.seconds).await)
    }
}

impl Handle<disappearing::Get> for Direct<'_> {
    async fn handle(&self, r: disappearing::Get) -> Answer<disappearing::Get> {
        let kind = crate::validation::conversation_kind(&r.conversation);
        answered(dm::disappearing::current(&self.host, &r.conversation, kind).await)
    }
}

impl Handle<group::Create> for Direct<'_> {
    async fn handle(&self, r: group::Create) -> Answer<group::Create> {
        let origin = r.origin_peer.as_deref();
        answered(group_dm::create_from(&self.host, &r.name, &r.members, origin).await)
    }
}

impl Handle<group::Accept> for Direct<'_> {
    async fn handle(&self, r: group::Accept) -> Answer<group::Accept> {
        answered(group_dm::accept(&self.host, &r.group_id).await)
    }
}

impl Handle<group::Decline> for Direct<'_> {
    async fn handle(&self, r: group::Decline) -> Answer<group::Decline> {
        answered(group_dm::decline(&self.host, &r.group_id).await)
    }
}

impl Handle<group::Leave> for Direct<'_> {
    async fn handle(&self, r: group::Leave) -> Answer<group::Leave> {
        answered(group_dm::leave(&self.host, &r.group_id).await)
    }
}

impl Handle<group::Rename> for Direct<'_> {
    async fn handle(&self, r: group::Rename) -> Answer<group::Rename> {
        answered(group_dm::rename(&self.host, &r.group_id, &r.name).await)
    }
}

impl Handle<group::Invite> for Direct<'_> {
    async fn handle(&self, r: group::Invite) -> Answer<group::Invite> {
        answered(group_dm::invite(&self.host, &r.group_id, &r.members).await)
    }
}

impl Handle<group::Send> for Direct<'_> {
    async fn handle(&self, r: group::Send) -> Answer<group::Send> {
        let text = NewText {
            body: &r.body,
            reply_to: r.reply_to.as_deref(),
            draft: r.draft,
        };
        let key_change = self.acknowledged.key_change;
        answered(group_dm::send_reviewed(&self.host, &r.group_id, text, key_change).await)
    }
}

impl Handle<group::Typing> for Direct<'_> {
    async fn handle(&self, r: group::Typing) -> Answer<group::Typing> {
        let conversation = ConversationContext::GroupDm {
            group_id: r.group_id,
        };
        answered(dm::report_draft(&self.host, &conversation, r.typing).await)
    }
}

impl Handle<group::List> for Direct<'_> {
    async fn handle(&self, _: group::List) -> Answer<group::List> {
        answered(group_dm::list(&self.host).await)
    }
}

impl Handle<group::Messages> for Direct<'_> {
    async fn handle(&self, r: group::Messages) -> Answer<group::Messages> {
        answered(group_dm::messages(&self.host, &r.group_id, r.limit, r.before).await)
    }
}

impl Direct<'_> {
    /// Take `step` on a lobby of a group.
    async fn step(&self, group_id: &str, lobby_id: &str, step: LobbyStep) -> Result<(), Refusal> {
        answered(group_dm::lobby::act(&self.host, group_id, lobby_id, step).await)
    }
}

impl Handle<lobby::Host> for Direct<'_> {
    async fn handle(&self, r: lobby::Host) -> Answer<lobby::Host> {
        let game_id = crate::host::lobby::own_game(self.ctx).map_err(Refusal::of)?;
        answered(group_dm::lobby::open(&self.host, &r.group_id, game_id).await)
    }
}

impl Handle<lobby::Join> for Direct<'_> {
    async fn handle(&self, r: lobby::Join) -> Answer<lobby::Join> {
        self.step(&r.group_id, &r.lobby_id, LobbyStep::Join).await
    }
}

impl Handle<lobby::Leave> for Direct<'_> {
    async fn handle(&self, r: lobby::Leave) -> Answer<lobby::Leave> {
        self.step(&r.group_id, &r.lobby_id, LobbyStep::Leave).await
    }
}

impl Handle<lobby::Close> for Direct<'_> {
    async fn handle(&self, r: lobby::Close) -> Answer<lobby::Close> {
        self.step(&r.group_id, &r.lobby_id, LobbyStep::Close).await
    }
}

impl Handle<lobby::Launch> for Direct<'_> {
    async fn handle(&self, r: lobby::Launch) -> Answer<lobby::Launch> {
        let server =
            crate::host::lobby::launch_server(self.ctx, r.server.as_ref()).map_err(Refusal::of)?;
        self.step(&r.group_id, &r.lobby_id, LobbyStep::Launch(server))
            .await
    }
}

impl Handle<lobby::Get> for Direct<'_> {
    async fn handle(&self, r: lobby::Get) -> Answer<lobby::Get> {
        answered(group_dm::lobby::get(&self.host, &r.group_id).await)
    }
}
