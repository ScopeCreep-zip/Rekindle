//! What the user has read, in a conversation of any kind: each request runs
//! `rekindle_transport::operations::reading` over the Host.

use rekindle_ipc::protocol::{IpcResponse, ReadingRequest};
use rekindle_transport::operations::reading;

use super::{friends, state_error, DaemonContext};
use crate::daemon::DaemonState;
use crate::host::adapters::friends::HostFriends;

/// Answer one reading request.
pub(crate) async fn handle(
    ctx: &DaemonContext,
    state: DaemonState,
    request: ReadingRequest,
) -> IpcResponse {
    // It changes only what is stored here, so it needs no network.
    if !state.can_query() {
        return state_error(state, "query");
    }
    let host = HostFriends::of(ctx);
    let done = match request {
        ReadingRequest::MarkRead { conversation, seen } => {
            match ctx.resolve_conversation(conversation) {
                Ok(conversation) => reading::mark_read(&host, &conversation, &seen).await,
                Err(refused) => return refused,
            }
        }
        ReadingRequest::MarkUnread { conversation, from } => {
            match ctx.resolve_conversation(conversation) {
                Ok(conversation) => reading::mark_unread(&host, &conversation, &from).await,
                Err(refused) => return refused,
            }
        }
        ReadingRequest::UnreadList => return friends::untyped(reading::unread(&host).await),
    };
    friends::untyped(done)
}
