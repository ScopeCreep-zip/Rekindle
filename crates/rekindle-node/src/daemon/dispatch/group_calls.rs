//! Verified calls of a held group (`host::adapters::calls`), on both hosts.

use rekindle_ipc::protocol::group_calls::{Decline, End, Join, MuteCaller, Start, Status};
use rekindle_ipc::protocol::{Answer, GroupCallRequest, Handle, IpcResponse, Refusal};
use rekindle_transport::operations::group_dm::parse_group_id;

use super::DaemonContext;
use crate::daemon::dispatch::StateServes;
use crate::daemon::DaemonState;
use crate::host::adapters::{calls, friends::HostFriends};

/// Route one group call request: the router's one arm for the domain. A
/// ring is taken while the identity is unlocked, attached or not: declining
/// or muting one needs no network.
pub(super) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: GroupCallRequest,
) -> IpcResponse {
    if let Err(refused) = state.queryable() {
        return refused.into();
    }
    let host = HostFriends::of(ctx);
    request.route(&GroupCalls { ctx, host }).await
}

/// What answers every group call request.
struct GroupCalls<'a> {
    ctx: &'a DaemonContext,
    host: HostFriends,
}

/// `result` as a request's answer: a call that cannot be acted on is a
/// conflict with where it stands.
fn acted<T>(result: Result<T, impl std::fmt::Display>) -> Result<T, Refusal> {
    result.map_err(|e| Refusal::new(409, e.to_string()))
}

impl Handle<Start> for GroupCalls<'_> {
    async fn handle(&self, r: Start) -> Answer<Start> {
        let group = parse_group_id(&r.group_id).map_err(|_| Refusal::new(400, "invalid group"))?;
        acted(calls::start(&self.host, group, r.invitees, u8::from(r.video)).await)
    }
}

impl Handle<Join> for GroupCalls<'_> {
    async fn handle(&self, r: Join) -> Answer<Join> {
        acted(calls::join(&self.host, &r.call_id).await)
    }
}

impl Handle<Decline> for GroupCalls<'_> {
    async fn handle(&self, r: Decline) -> Answer<Decline> {
        acted(calls::end(&self.host, &r.call_id, true).await)
    }
}

impl Handle<End> for GroupCalls<'_> {
    async fn handle(&self, r: End) -> Answer<End> {
        acted(calls::end(&self.host, &r.call_id, false).await)
    }
}

impl Handle<MuteCaller> for GroupCalls<'_> {
    async fn handle(&self, r: MuteCaller) -> Answer<MuteCaller> {
        calls::mute_caller_temp(self.ctx, r.peer, r.duration_ms).await;
        Ok(())
    }
}

impl Handle<Status> for GroupCalls<'_> {
    async fn handle(&self, r: Status) -> Answer<Status> {
        Ok(self.ctx.group_rings.status(Some(&r.call_id), None).await)
    }
}
