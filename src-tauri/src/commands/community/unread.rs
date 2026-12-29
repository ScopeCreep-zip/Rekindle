//! The members on screen (plan E3.4 Q1): a Host call.

use rekindle_ipc::protocol::UnreadRequest;
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest};
use rekindle_types::dto::{CommandError, Done};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// The members the member list shows (plan E3.4 Q1, at most 50): the Host
/// keeps their beats live beside the ring's.
#[tauri::command]
pub async fn set_members_on_screen(
    state: State<'_, SharedState>,
    community_id: String,
    members: Vec<String>,
) -> Result<Done<()>, CommandError> {
    let request = IpcRequest::Community(CommunityRequest::Unread(UnreadRequest::MembersOnScreen {
        community: community_id,
        members,
    }));
    host_call::call(&state, request).await
}
