//! The user's sessions, answered from the Host's one copy (`host::workspace`).

use std::future::{ready, Future};

use rekindle_ipc::protocol::workspace::{Change, Create, Delete, Get, List, Reopen};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, WorkspaceRequest};
use rekindle_ipc::ConnId;

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;

/// Route one request about sessions, which came over `conn`: the router's one
/// arm for the domain. Sessions need an unlocked identity, never the network.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: WorkspaceRequest,
    conn: ConnId,
) -> IpcResponse {
    match state.queryable() {
        Ok(()) => request.route(&Sessions { ctx, conn }).await,
        Err(refused) => refused.into(),
    }
}

/// What answers every request about sessions.
struct Sessions<'a> {
    ctx: &'a DaemonContext,
    conn: ConnId,
}

impl Handle<List> for Sessions<'_> {
    fn handle(&self, _: List) -> impl Future<Output = Answer<List>> + Send {
        ready(Ok(self.ctx.sessions()))
    }
}

impl Handle<Create> for Sessions<'_> {
    fn handle(&self, request: Create) -> impl Future<Output = Answer<Create>> + Send {
        ready(self.ctx.create_session(request.name).map_err(Into::into))
    }
}

impl Handle<Get> for Sessions<'_> {
    fn handle(&self, request: Get) -> impl Future<Output = Answer<Get>> + Send {
        ready(self.ctx.workspace(&request.session).map_err(Into::into))
    }
}

impl Handle<Change> for Sessions<'_> {
    fn handle(&self, request: Change) -> impl Future<Output = Answer<Change>> + Send {
        let changed = (self.ctx).change_session(&request.session, request.change, self.conn);
        ready(changed.map_err(Into::into))
    }
}

impl Handle<Delete> for Sessions<'_> {
    fn handle(&self, request: Delete) -> impl Future<Output = Answer<Delete>> + Send {
        ready(
            self.ctx
                .delete_session(&request.session)
                .map_err(Into::into),
        )
    }
}

impl Handle<Reopen> for Sessions<'_> {
    fn handle(&self, request: Reopen) -> impl Future<Output = Answer<Reopen>> + Send {
        ready(
            self.ctx
                .reopen_session(&request.session)
                .map_err(Into::into),
        )
    }
}
