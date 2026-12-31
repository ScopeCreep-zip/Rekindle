//! Friend commands (plan E2.1): requests, the list, removal and blocks,
//! nicknames, invite links, groups, session resets, and safety numbers and
//! verification (plan E2.3). The host reviews what needs it
//! (`helpers::send`).

use rekindle_ipc::protocol::{friend, IpcRequest};
use rekindle_types::dto::friends::{qr_text, FriendCodeView, SafetyNumberView};

use crate::cli::{FriendCmd, FriendCodeCmd, FriendInviteCmd, GroupCmd};
use crate::friend_ref;
use crate::helpers;
use crate::output::OutputMode;
use crate::output::{format, table};
use rekindle_client::DaemonClient;

pub async fn dispatch(
    cmd: &FriendCmd,
    client: &DaemonClient,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let request = match cmd {
        FriendCmd::Add { code, message } => IpcRequest::from(friend::AddFromCode {
            code: code.clone(),
            message: message.clone().unwrap_or_default(),
        }),
        FriendCmd::Accept { request_id } => IpcRequest::from(friend::Accept {
            public_key: request_id.clone(),
        }),
        FriendCmd::Reject { request_id } => IpcRequest::from(friend::Reject {
            public_key: request_id.clone(),
        }),
        FriendCmd::Cancel { friend } => IpcRequest::from(friend::CancelRequest {
            public_key: friend.clone(),
        }),
        FriendCmd::Remove { friend } => IpcRequest::from(friend::Remove {
            public_key: friend_ref::resolve(client, friend).await?,
        }),
        FriendCmd::List { status, .. } => return list(client, status.as_deref(), mode).await,
        FriendCmd::Requests => IpcRequest::from(friend::Requests),
        FriendCmd::Block { friend } => IpcRequest::from(friend::Block {
            public_key: friend.clone(),
        }),
        FriendCmd::Unblock { friend } => IpcRequest::from(friend::Unblock {
            public_key: friend.clone(),
        }),
        FriendCmd::Blocked => IpcRequest::from(friend::BlockedList),
        FriendCmd::Nickname { friend, name } => IpcRequest::from(friend::SetNickname {
            public_key: friend_ref::resolve(client, friend).await?,
            nickname: name.clone(),
        }),
        FriendCmd::Code { action } => return friend_code(client, action.as_ref(), mode).await,
        FriendCmd::Invite(invite) => invite_request(invite),
        FriendCmd::Group(group) => group_request(client, group).await?,
        FriendCmd::ResetSession { friend } => IpcRequest::from(friend::ResetStart {
            public_key: friend.clone(),
        }),
        FriendCmd::SafetyNumber { friend } => return safety_number(client, friend, mode).await,
        FriendCmd::Verify { friend } => IpcRequest::from(friend::MarkVerified {
            peer: friend.clone(),
        }),
        FriendCmd::Unverify { friend } => IpcRequest::from(friend::ClearVerification {
            peer: friend.clone(),
        }),
    };
    let value = helpers::send(client, request).await?;
    format::print_structured(&value, mode)
}

fn invite_request(cmd: &FriendInviteCmd) -> IpcRequest {
    match cmd {
        FriendInviteCmd::Create => IpcRequest::from(friend::InviteCreate),
        FriendInviteCmd::List => IpcRequest::from(friend::InviteList),
        FriendInviteCmd::Cancel { invite_id } => IpcRequest::from(friend::InviteCancel {
            invite_id: invite_id.clone(),
        }),
        FriendInviteCmd::Redeem { link } => IpcRequest::from(friend::AddFromInvite {
            invite: link.clone(),
        }),
    }
}

/// The request a group subcommand makes, its friend named by key
/// ([`friend_ref::resolve`]).
async fn group_request(client: &DaemonClient, cmd: &GroupCmd) -> anyhow::Result<IpcRequest> {
    Ok(match cmd {
        GroupCmd::Create { name } => IpcRequest::from(friend::GroupCreate { name: name.clone() }),
        GroupCmd::Rename { group_id, name } => IpcRequest::from(friend::GroupRename {
            group_id: *group_id,
            name: name.clone(),
        }),
        GroupCmd::Delete { group_id } => IpcRequest::from(friend::GroupDelete {
            group_id: *group_id,
        }),
        GroupCmd::Move { friend, group_id } => IpcRequest::from(friend::GroupMove {
            public_key: friend_ref::resolve(client, friend).await?,
            group_id: *group_id,
        }),
    })
}

/// `friend list`: the buddy list, filtered by status.
async fn list(client: &DaemonClient, status: Option<&str>, mode: OutputMode) -> anyhow::Result<()> {
    let mut value = helpers::send(client, IpcRequest::from(friend::List)).await?;
    let text = |f: &serde_json::Value, key: &str| {
        f.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    if let (Some(status), Some(friends)) = (status, value.as_array_mut()) {
        friends.retain(|f| status == "all" || text(f, "status") == status);
    }
    if mode.is_structured() {
        return format::print_structured(&value, mode);
    }
    let rows = value.as_array().map_or_default(|arr| {
        arr.iter()
            .map(|f| {
                let name = f
                    .get("nickname")
                    .and_then(|v| v.as_str())
                    .map_or_else(|| text(f, "displayName"), str::to_string);
                vec![
                    rekindle_utils::text::sanitize_for_display(&name),
                    text(f, "status"),
                    rekindle_client::fmt::abbreviate_key(&text(f, "publicKey")),
                    text(f, "friendshipState"),
                ]
            })
            .collect::<Vec<_>>()
    });
    table::print_table(&["Name", "Status", "Key", "Friendship"], &rows, mode)
}

/// `friend code [rotate]`: our friend code (a new one after a rotation,
/// which the host reviews) and its QR.
async fn friend_code(
    client: &DaemonClient,
    action: Option<&FriendCodeCmd>,
    mode: OutputMode,
) -> anyhow::Result<()> {
    let request = match action {
        None => IpcRequest::from(friend::Code),
        Some(FriendCodeCmd::Rotate) => IpcRequest::from(friend::TokenRotate),
    };
    let value = helpers::send(client, request).await?;
    if mode.is_structured() {
        return format::print_structured(&value, mode);
    }
    let view: FriendCodeView = serde_json::from_value(value)?;
    format::print_text(&view.url)?;
    format::print_text("")?;
    format::print_text(&qr_text(&view.qr_rows)?)
}

/// `friend safety-number`: the 60 digits in twelve groups of five (four to
/// a line, as Signal shows them), the QR code, and the verified state.
async fn safety_number(client: &DaemonClient, peer: &str, mode: OutputMode) -> anyhow::Result<()> {
    let value = helpers::send(
        client,
        IpcRequest::from(friend::SafetyNumber {
            peer: peer.to_string(),
        }),
    )
    .await?;
    if mode.is_structured() {
        return format::print_structured(&value, mode);
    }
    let view: SafetyNumberView = serde_json::from_value(value)?;
    let groups: Vec<&str> = view
        .digits
        .as_bytes()
        .chunks(5)
        .filter_map(|group| std::str::from_utf8(group).ok())
        .collect();
    for line in groups.chunks(4) {
        format::print_text(&line.join(" "))?;
    }
    format::print_text("")?;
    format::print_text(&qr_text(&view.qr_rows)?)?;
    let state = if view.changed {
        "their key changed since you verified it: compare the new number"
    } else if view.verified {
        "verified"
    } else {
        "not verified"
    };
    format::print_text(state)
}

#[cfg(test)]
#[path = "friends_tests.rs"]
mod tests;
