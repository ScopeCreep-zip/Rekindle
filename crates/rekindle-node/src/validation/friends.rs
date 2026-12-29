//! Friends, session resets and verification (plans E2.1, E2.3).

use rekindle_ipc::protocol::{friend, FriendRequest, IpcResponse};
use rekindle_types::key_format::{MAX_INVITE_ID_LEN, MAX_NOTE_LEN};

use super::{name, opt, public_key, text, Checked};

/// A friend invite link, bounded before anything decodes it (its signature
/// and recency are checked where it is reviewed).
fn friend_invite(link: &str) -> Checked {
    let max = rekindle_types::invite::MAX_FRIEND_INVITE_URL_LEN;
    if link.is_empty() || link.len() > max {
        return Err(IpcResponse::error(
            400,
            format!("invalid invite: must be 1-{max} bytes, got {}", link.len()),
        ));
    }
    Ok(())
}

/// Check a friend request: every key is a key, every name a name, and a
/// code or a link is bounded before anything decodes it.
pub(super) fn check(request: &FriendRequest) -> Checked {
    match request {
        FriendRequest::List(_)
        | FriendRequest::Requests(_)
        | FriendRequest::InviteCreate(_)
        | FriendRequest::InviteList(_)
        | FriendRequest::Code(_)
        | FriendRequest::TokenRotate(_)
        | FriendRequest::BlockedList(_)
        | FriendRequest::GroupDelete(friend::GroupDelete { group_id: _ }) => Ok(()),
        FriendRequest::AddFromCode(friend::AddFromCode { code, message }) => {
            rekindle_types::friend_code::FriendCode::parse(code)
                .map_err(|e| IpcResponse::error(400, e.to_string()))?;
            text(message, MAX_NOTE_LEN, "message")
        }
        FriendRequest::SetNickname(friend::SetNickname {
            public_key: key,
            nickname,
        }) => {
            public_key(key, "public key")?;
            opt(nickname.as_deref(), |n| name(n, "nickname"))
        }
        FriendRequest::GroupMove(friend::GroupMove {
            public_key: key,
            group_id: _,
        })
        | FriendRequest::Accept(friend::Accept { public_key: key })
        | FriendRequest::Block(friend::Block { public_key: key })
        | FriendRequest::Reject(friend::Reject { public_key: key })
        | FriendRequest::Remove(friend::Remove { public_key: key })
        | FriendRequest::CancelRequest(friend::CancelRequest { public_key: key })
        | FriendRequest::RetryHandshake(friend::RetryHandshake { public_key: key })
        | FriendRequest::Unblock(friend::Unblock { public_key: key })
        | FriendRequest::ResetStart(friend::ResetStart { public_key: key })
        | FriendRequest::Reinitiate(friend::Reinitiate { public_key: key })
        | FriendRequest::ResetAccept(friend::ResetAccept { public_key: key })
        | FriendRequest::ResetDecline(friend::ResetDecline { public_key: key })
        | FriendRequest::SafetyNumber(friend::SafetyNumber { peer: key })
        | FriendRequest::MarkVerified(friend::MarkVerified { peer: key })
        | FriendRequest::ClearVerification(friend::ClearVerification { peer: key }) => {
            public_key(key, "public key")
        }
        FriendRequest::RotationAccept(friend::RotationAccept {
            public_key: key,
            new_key,
        })
        | FriendRequest::RotationDecline(friend::RotationDecline {
            public_key: key,
            new_key,
        }) => public_key(key, "public key").and_then(|()| public_key(new_key, "new key")),
        FriendRequest::AddFromInvite(friend::AddFromInvite { invite }) => friend_invite(invite),
        FriendRequest::InviteCancel(friend::InviteCancel { invite_id }) => {
            text(invite_id, MAX_INVITE_ID_LEN, "invite id")
        }
        FriendRequest::GroupCreate(friend::GroupCreate { name: group })
        | FriendRequest::GroupRename(friend::GroupRename {
            group_id: _,
            name: group,
        }) => name(group, "group"),
    }
}
