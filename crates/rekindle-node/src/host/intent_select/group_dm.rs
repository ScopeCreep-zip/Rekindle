//! The selection of a group-DM, lobby or timer request (plans E2.6, E7.1,
//! E7.2): the group by its creator's name, the members each step tells, and
//! a send's escalation on a friend member's key change.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::{
    disappearing, group_dm as group_dm_request, lobby as lobby_request, DisappearingRequest,
    GroupDmRequest, IpcResponse, LobbyRequest,
};
use rekindle_transport::operations::group_dm;
use rekindle_types::intent::{IntentKind, Notifies, Reversibility, Subject};

use super::unavailable;
use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::friends::HostFriends;

fn count(n: usize) -> Notifies {
    Notifies::Members(u32::try_from(n).unwrap_or(u32::MAX))
}

/// Name the group `group_id` as `s`'s subject. Its name and how many other
/// members it has; `None` while no identity is unlocked, when nothing of it
/// can be read and the review says nothing of it.
///
/// # Errors
/// The groups cannot be read, or no group or invite has that id.
async fn group(
    ctx: &DaemonContext,
    group_id: &str,
    s: &mut Selection,
) -> Result<Option<(String, usize)>, IpcResponse> {
    if ctx.require_owner().is_err() {
        return Ok(None);
    }
    let view = group_dm::find(&HostFriends::of(ctx), group_id)
        .await
        .map_err(|e| unavailable("the group", e))?
        .ok_or_else(|| IpcResponse::error(404, "no such group or invite"))?;
    let others = view.members.len().saturating_sub(1);
    s.subject = Subject::Named {
        name: view.name.clone(),
    };
    Ok(Some((view.name, others)))
}

/// Every other member is told, and taking it back needs them.
fn tells_the_others(s: &mut Selection, others: usize) {
    s.notifies = count(others);
    s.reversibility = Reversibility::NeedsOthers;
}

/// Fill `s` for a group-DM request.
///
/// # Errors
/// As [`group`], or the members' key verification cannot be read.
pub(super) async fn selection(
    ctx: &DaemonContext,
    request: &GroupDmRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    let group_id = match request {
        GroupDmRequest::Create(group_dm_request::Create { name, members, .. }) => {
            s.subject = Subject::Named { name: name.clone() };
            s.notifies = count(members.len());
            s.reversibility = Reversibility::NeedsOthers;
            return Ok(());
        }
        // Not intents: the gate never selects them.
        GroupDmRequest::List(_) | GroupDmRequest::Messages(_) | GroupDmRequest::Typing(_) => {
            return Ok(());
        }
        GroupDmRequest::Accept(group_dm_request::Accept { group_id })
        | GroupDmRequest::Decline(group_dm_request::Decline { group_id })
        | GroupDmRequest::Leave(group_dm_request::Leave { group_id })
        | GroupDmRequest::Rename(group_dm_request::Rename { group_id, .. })
        | GroupDmRequest::Invite(group_dm_request::Invite { group_id, .. })
        | GroupDmRequest::Send(group_dm_request::Send { group_id, .. }) => group_id,
    };
    let Some((_, others)) = group(ctx, group_id, s).await? else {
        return Ok(());
    };
    match request {
        GroupDmRequest::Accept(_) => {
            s.notifies = count(others);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::LeaveGroupDm);
        }
        GroupDmRequest::Rename(_) => {
            s.notifies = count(others);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::RenameGroupDm);
        }
        GroupDmRequest::Invite(group_dm_request::Invite { members, .. }) => {
            // Every member it had, and each newcomer, is told.
            tells_the_others(s, others + members.len());
        }
        GroupDmRequest::Decline(_) => tells_the_others(s, 1),
        GroupDmRequest::Send(_) => {
            // Reviewed as a direct send: escalated on each friend
            // member's unacknowledged verified key change (R-4).
            s.notifies = count(others);
            s.escalations.extend(
                group_dm::key_changes(&HostFriends::of(ctx), group_id)
                    .await
                    .map_err(|e| unavailable("the members' key verification", e))?,
            );
        }
        GroupDmRequest::Leave(_) => tells_the_others(s, others),
        // Answered above.
        GroupDmRequest::Create(_)
        | GroupDmRequest::List(_)
        | GroupDmRequest::Messages(_)
        | GroupDmRequest::Typing(_) => {}
    }
    Ok(())
}

/// Fill `s` for a lobby request.
///
/// # Errors
/// As [`group`], or the server to launch on cannot be named.
pub(super) async fn lobby(
    ctx: &DaemonContext,
    request: &LobbyRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    let group_id = match request {
        // Not an intent: the gate never selects it.
        LobbyRequest::Get(_) => return Ok(()),
        LobbyRequest::Host(lobby_request::Host { group_id })
        | LobbyRequest::Join(lobby_request::Join { group_id, .. })
        | LobbyRequest::Leave(lobby_request::Leave { group_id, .. })
        | LobbyRequest::Close(lobby_request::Close { group_id, .. })
        | LobbyRequest::Launch(lobby_request::Launch { group_id, .. }) => group_id,
    };
    let Some((name, others)) = group(ctx, group_id, s).await? else {
        return Ok(());
    };
    match request {
        LobbyRequest::Host(_) => {
            s.notifies = count(others);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::CloseGameLobby);
        }
        LobbyRequest::Join(_) => {
            s.notifies = count(others);
            s.reversibility = Reversibility::ReversibleByInverse(IntentKind::LeaveGameLobby);
        }
        LobbyRequest::Launch(lobby_request::Launch { server, .. }) => {
            // TrustChanging (`LaunchGameLobby`): the review names the
            // address every member receives.
            let server = super::super::lobby::launch_server(ctx, server.as_ref())?;
            s.subject = Subject::Named {
                name: format!("{name} at {server}"),
            };
            tells_the_others(s, others);
        }
        LobbyRequest::Leave(_) | LobbyRequest::Close(_) => tells_the_others(s, others),
        // Answered above.
        LobbyRequest::Get(_) => {}
    }
    Ok(())
}

/// Fill `s` for a disappearing-timer request: setting it on our DM with a
/// friend tells them; on a group, every other member.
///
/// # Errors
/// As [`group`], or the friend cannot be read.
pub(super) async fn timer(
    ctx: &DaemonContext,
    request: &DisappearingRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        // Not an intent: the gate never selects it.
        DisappearingRequest::Get(_) => {}
        DisappearingRequest::Set(disappearing::Set { conversation, .. })
            if conversation.len() != 32 =>
        {
            // Our DM with a friend: they are told and shown the notice.
            if ctx.require_owner().is_ok() {
                s.subject = super::friends::person(ctx, conversation).await?;
            }
            tells_the_others(s, 1);
        }
        DisappearingRequest::Set(disappearing::Set { conversation, .. }) => {
            if let Some((_, others)) = group(ctx, conversation, s).await? {
                tells_the_others(s, others);
            }
        }
    }
    Ok(())
}
