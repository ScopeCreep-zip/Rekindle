//! What the user has read, in a conversation of any kind: each request runs
//! `rekindle_transport::operations::reading` over the Host.

use rekindle_ipc::protocol::reading::{MarkRead, MarkUnread, UnreadList};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, ReadingRequest};
use rekindle_transport::operations::reading;

use super::friends::answered;
use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::adapters::friends::HostFriends;

/// Route one reading request: the router's one arm for the domain. It
/// changes only what is stored here, so it needs no network.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: ReadingRequest,
) -> IpcResponse {
    match state.queryable() {
        Ok(()) => {
            let host = HostFriends::of(ctx);
            request.route(&Reading { ctx, host }).await
        }
        Err(refused) => refused.into(),
    }
}

/// What answers every reading request.
struct Reading<'a> {
    ctx: &'a DaemonContext,
    host: HostFriends,
}

impl Handle<MarkRead> for Reading<'_> {
    async fn handle(&self, request: MarkRead) -> Answer<MarkRead> {
        let conversation = self.ctx.resolve_conversation(request.conversation)?;
        answered(reading::mark_read(&self.host, &conversation, &request.seen).await)
    }
}

impl Handle<MarkUnread> for Reading<'_> {
    async fn handle(&self, request: MarkUnread) -> Answer<MarkUnread> {
        let conversation = self.ctx.resolve_conversation(request.conversation)?;
        answered(reading::mark_unread(&self.host, &conversation, &request.from).await)
    }
}

impl Handle<UnreadList> for Reading<'_> {
    async fn handle(&self, _: UnreadList) -> Answer<UnreadList> {
        answered(reading::unread(&self.host).await)
    }
}
