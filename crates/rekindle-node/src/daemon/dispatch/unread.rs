//! A community's members on screen, kept by the Host's governance adapter on
//! both hosts.

use rekindle_ipc::protocol::IpcResponse;
use rekindle_ipc::protocol::UnreadRequest;

use super::{adapter, state_error, DaemonContext};
use crate::daemon::DaemonState;

/// An on-screen request.
pub(crate) fn handle(
    ctx: &DaemonContext,
    state: DaemonState,
    request: UnreadRequest,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let UnreadRequest::MembersOnScreen { community, members } = request;
    let membership = match ctx.resolve_community(&community) {
        Ok(m) => m,
        Err(e) => return e,
    };
    adapter(ctx).set_members_on_screen(&membership.anchor, members);
    IpcResponse::ok(&())
}
