//! Shared request dispatch for verified group calls.

use rekindle_ipc::protocol::{GroupCallRequest, IpcResponse};
use rekindle_transport::operations::group_dm::parse_group_id;

use super::{state_error, DaemonContext};
use crate::daemon::DaemonState;
use crate::host::adapters::{calls, friends::HostFriends};

pub(super) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: GroupCallRequest,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "group call");
    }
    let host = HostFriends::of(ctx);
    let outcome = match request {
        GroupCallRequest::Start {
            group_id,
            invitees,
            video,
        } => {
            let Ok(group_id) = parse_group_id(&group_id) else {
                return IpcResponse::error(400, "invalid group");
            };
            return match calls::start(&host, group_id, invitees, u8::from(video)).await {
                Ok(call_id) => IpcResponse::ok(&call_id),
                Err(error) => IpcResponse::error(409, error.to_string()),
            };
        }
        GroupCallRequest::Join { call_id } => calls::join(&host, &call_id).await,
        GroupCallRequest::Decline { call_id } => calls::end(&host, &call_id, true).await,
        GroupCallRequest::End { call_id } => calls::end(&host, &call_id, false).await,
        GroupCallRequest::MuteCaller { peer, duration_ms } => {
            if rekindle_types::key_format::public_key_hex(&peer).is_err() {
                return IpcResponse::error(400, "invalid caller");
            }
            calls::mute_caller_temp(ctx, peer, duration_ms).await;
            Ok(())
        }
        GroupCallRequest::Status { call_id } => {
            return IpcResponse::ok(&ctx.group_rings.status(Some(&call_id), None).await);
        }
    };
    match outcome {
        Ok(()) => IpcResponse::ok(&()),
        Err(error) => IpcResponse::error(409, error.to_string()),
    }
}
