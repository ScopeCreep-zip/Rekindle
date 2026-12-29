//! The user's sessions, answered from the Host's one copy (`host::workspace`).

use rekindle_ipc::protocol::{IpcResponse, WorkspaceRequest};
use rekindle_ipc::ConnId;

use super::{state_error, DaemonContext};
use crate::daemon::DaemonState;
use crate::host::workspace::SessionError;

/// Answer one request about sessions, which came over `conn`.
pub(crate) fn handle(
    ctx: &DaemonContext,
    state: DaemonState,
    request: WorkspaceRequest,
    conn: ConnId,
) -> IpcResponse {
    // Sessions need an unlocked identity, never the network.
    if !state.can_query() {
        return state_error(state, "query");
    }
    match request {
        WorkspaceRequest::List => IpcResponse::ok(&ctx.sessions()),
        WorkspaceRequest::Create { name } => answer(ctx.create_session(name)),
        WorkspaceRequest::Get { session } => answer(ctx.workspace(&session)),
        WorkspaceRequest::Change { session, change } => {
            answer(ctx.change_session(&session, change, conn))
        }
        WorkspaceRequest::Delete { session } => answer(ctx.delete_session(&session)),
        WorkspaceRequest::Reopen { session } => answer(ctx.reopen_session(&session)),
    }
}

fn answer<T: serde::Serialize>(result: Result<T, SessionError>) -> IpcResponse {
    result.map_or_else(IpcResponse::from, |value| IpcResponse::ok(&value))
}
