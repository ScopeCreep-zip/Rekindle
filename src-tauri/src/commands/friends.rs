//! Friends, invites, blocks, groups, session resets and verification are
//! Host calls (plans E2.1, E2.3): the Host's friend operations run them on
//! both hosts, and the windows learn their effects from
//! `SubscriptionEvent::Friend` (verification from its own answer).

use rekindle_ipc::protocol::friend;
use rekindle_types::dto::friends::{
    BlockedUser, Friend, FriendCodeView, FriendGroupCreated, InviteCreated, OutgoingInvite,
    PendingRequest, SafetyNumberView,
};
use rekindle_types::dto::{CommandError, Done};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// What a friend action answers when it ran: nothing but the undo it
/// offers. Each command's answer type is its request's
/// (`rekindle_ipc::protocol::Request::Answer`), so a command that declares
/// another does not compile.
type Ran = Done<()>;

/// The requests waiting for our answer (`FriendRequest::Requests`).
#[tauri::command]
pub async fn get_pending_requests(
    state: State<'_, SharedState>,
) -> Result<Done<Vec<PendingRequest>>, CommandError> {
    host_call::ask(&state, friend::Requests).await
}

/// Send a friend request to the identity a friend code names
/// (`FriendRequest::AddFromCode`).
#[tauri::command]
pub async fn add_friend_from_code(
    code: String,
    message: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::AddFromCode { code, message }).await
}

/// Our friend code and its QR (`FriendRequest::Code`).
#[tauri::command]
pub async fn get_friend_code(
    state: State<'_, SharedState>,
) -> Result<Done<FriendCodeView>, CommandError> {
    host_call::ask(&state, friend::Code).await
}

/// Mint a new friend-request token; codes already shared stop working
/// (`FriendRequest::TokenRotate`).
#[tauri::command]
pub async fn rotate_friend_token(
    state: State<'_, SharedState>,
) -> Result<Done<FriendCodeView>, CommandError> {
    host_call::ask(&state, friend::TokenRotate).await
}

/// Remove a friend (`FriendRequest::Remove`).
#[tauri::command]
pub async fn remove_friend(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::Remove { public_key }).await
}

/// Accept a pending request (`FriendRequest::Accept`).
#[tauri::command]
pub async fn accept_request(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::Accept { public_key }).await
}

/// The buddy list (`FriendRequest::List`).
#[tauri::command]
pub async fn get_friends(state: State<'_, SharedState>) -> Result<Done<Vec<Friend>>, CommandError> {
    host_call::ask(&state, friend::List).await
}

/// Reject a pending request (`FriendRequest::Reject`).
#[tauri::command]
pub async fn reject_request(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::Reject { public_key }).await
}

/// Cancel the request we sent (`FriendRequest::CancelRequest`).
#[tauri::command]
pub async fn cancel_request(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::CancelRequest { public_key }).await
}

/// Retry the secure session that did not open with a friend
/// (`FriendRequest::RetryHandshake`, plan E2.4 B7).
#[tauri::command]
pub async fn retry_handshake(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::RetryHandshake { public_key }).await
}

/// Reset our secure session with a friend (`FriendRequest::ResetStart`,
/// TrustChanging): the review shows whose session it is; the friend
/// compares safety numbers before accepting.
#[tauri::command]
pub async fn reset_signal_session(
    peer_public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(
        &state,
        friend::ResetStart {
            public_key: peer_public_key,
        },
    )
    .await
}

/// Our safety number with a friend, its QR, and whether we verified their
/// key (`FriendRequest::SafetyNumber`, plan E2.3).
#[tauri::command]
pub async fn get_safety_number(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Done<SafetyNumberView>, CommandError> {
    host_call::ask(&state, friend::SafetyNumber { peer: public_key }).await
}

/// Mark a friend's key verified after comparing the safety number
/// (`FriendRequest::MarkVerified`, TrustChanging: the review states
/// the number).
#[tauri::command]
pub async fn mark_identity_verified(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::MarkVerified { peer: public_key }).await
}

/// Withdraw a friend's verification
/// (`FriendRequest::ClearVerification`, TrustChanging).
#[tauri::command]
pub async fn clear_identity_verification(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::ClearVerification { peer: public_key }).await
}

/// Create a friend group (`FriendRequest::GroupCreate`).
#[tauri::command]
pub async fn create_friend_group(
    name: String,
    state: State<'_, SharedState>,
) -> Result<Done<FriendGroupCreated>, CommandError> {
    host_call::ask(&state, friend::GroupCreate { name }).await
}

/// Set (or clear) our alias for one friend (`FriendRequest::SetNickname`),
/// distinct from `set_nickname`, our own display name.
#[tauri::command]
pub async fn set_friend_nickname(
    public_key: String,
    nickname: Option<String>,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(
        &state,
        friend::SetNickname {
            public_key,
            nickname,
        },
    )
    .await
}

/// Rename a friend group (`FriendRequest::GroupRename`).
#[tauri::command]
pub async fn rename_friend_group(
    group_id: i64,
    name: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::GroupRename { group_id, name }).await
}

/// Delete a friend group; its friends fall back to no group
/// (`FriendRequest::GroupDelete`).
#[tauri::command]
pub async fn delete_friend_group(
    group_id: i64,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::GroupDelete { group_id }).await
}

/// Move a friend into a group, or out of any with `None`
/// (`FriendRequest::GroupMove`).
#[tauri::command]
pub async fn move_friend_to_group(
    public_key: String,
    group_id: Option<i64>,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(
        &state,
        friend::GroupMove {
            public_key,
            group_id,
        },
    )
    .await
}

/// Make a tracked invite link (`FriendRequest::InviteCreate`).
#[tauri::command]
pub async fn generate_invite(
    state: State<'_, SharedState>,
) -> Result<Done<InviteCreated>, CommandError> {
    host_call::ask(&state, friend::InviteCreate).await
}

/// Add the friend a pasted invite link names
/// (`FriendRequest::AddFromInvite`, reviewed with their fingerprint).
#[tauri::command]
pub async fn add_friend_from_invite(
    invite_string: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(
        &state,
        friend::AddFromInvite {
            invite: invite_string,
        },
    )
    .await
}

/// Block anyone by public key (`FriendRequest::Block`): our profile
/// moves to a new key.
#[tauri::command]
pub async fn block_user(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::Block { public_key }).await
}

/// Unblock a user (`FriendRequest::Unblock`); they are not re-added.
#[tauri::command]
pub async fn unblock_user(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::Unblock { public_key }).await
}

/// Everyone we blocked (`FriendRequest::BlockedList`).
#[tauri::command]
pub async fn get_blocked_users(
    state: State<'_, SharedState>,
) -> Result<Done<Vec<BlockedUser>>, CommandError> {
    host_call::ask(&state, friend::BlockedList).await
}

/// Cancel an open invite (`FriendRequest::InviteCancel`).
#[tauri::command]
pub async fn cancel_invite(
    invite_id: String,
    state: State<'_, SharedState>,
) -> Result<Ran, CommandError> {
    host_call::ask(&state, friend::InviteCancel { invite_id }).await
}

/// Our open invites (`FriendRequest::InviteList`).
#[tauri::command]
pub async fn get_outgoing_invites(
    state: State<'_, SharedState>,
) -> Result<Done<Vec<OutgoingInvite>>, CommandError> {
    host_call::ask(&state, friend::InviteList).await
}
