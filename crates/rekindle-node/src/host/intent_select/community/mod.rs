//! The selection of a community, channel, role or moderation request
//! (plans D3.3, E3.1): the community, channel, role or member it is about,
//! and the members it reaches.

mod audit;
mod channels;
mod expressions;
mod lifecycle;
mod members;
mod messages;
#[cfg(all(feature = "webdriver-test", debug_assertions))]
pub(super) use messages::select_channel_post;
mod pins;
mod settings;

use rekindle_governance_runtime::GovernanceRuntimeError;
use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::{
    ActivityRequest, AuditRequest, ChannelMessageRequest, ChannelRequest, ExpressionRequest,
    LifecycleRequest, MemberRequest, PinRequest, RichRequest, SettingsRequest,
};
use rekindle_ipc::protocol::{CommunityRequest, IpcResponse};
use rekindle_types::intent::{Escalation, Fact, IntentKind, Notifies, Reversibility, Subject};

use super::unavailable;
use crate::daemon::dispatch::DaemonContext;

/// Fill `s` for a community, channel, role or moderation request.
///
/// # Errors
/// The community is not joined, or its governance is not loaded.
pub(super) async fn selection(
    ctx: &DaemonContext,
    request: &CommunityRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        CommunityRequest::Lifecycle(LifecycleRequest::CommunityDeviceReEnrol {}) => {
            re_enrol_selection(ctx, s).await
        }
        CommunityRequest::Lifecycle(request) => lifecycle::selection(ctx, request, s),
        CommunityRequest::Channels(request) => channels::selection(ctx, request, s).await,
        CommunityRequest::Messages(request) => messages::selection(ctx, request, s),
        CommunityRequest::Audit(request) => audit::selection(ctx, request, s),
        CommunityRequest::Members(request) => members::selection(ctx, request, s),
        CommunityRequest::Pins(request) => pins::selection(ctx, request, s),
        CommunityRequest::Expressions(request) => expressions::selection(ctx, request, s),
        CommunityRequest::Settings(request) => settings::selection(ctx, request, s),
        CommunityRequest::Activities(
            request @ (ActivityRequest::GameServerAdd { .. }
            | ActivityRequest::GameServerRemove { .. }),
        ) => super::game_servers::selection(ctx, request, s).await,
        CommunityRequest::Activities(request) => super::events::selection(ctx, request, s).await,
        CommunityRequest::Rich(
            RichRequest::ThreadList { .. }
            | RichRequest::ThreadListActive { .. }
            | RichRequest::ThreadMessages { .. }
            | RichRequest::PollResults { .. },
        )
        | CommunityRequest::Unread(_) => Ok(()),
        CommunityRequest::Rich(request) => super::rich_messaging::selection(ctx, request, s),
    }
}

/// Fill `s` for a role grant or a moderation request on one member.
fn member_selection(
    ctx: &DaemonContext,
    request: &MemberRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        MemberRequest::RoleAssign {
            community: target,
            member_pseudonym,
            ..
        }
        | MemberRequest::RoleUnassign {
            community: target,
            member_pseudonym,
            ..
        }
        | MemberRequest::Kick {
            community: target,
            target_pseudonym: member_pseudonym,
            ..
        }
        | MemberRequest::Ban {
            community: target,
            target_pseudonym: member_pseudonym,
            ..
        }
        | MemberRequest::Unban {
            community: target,
            target_pseudonym: member_pseudonym,
        }
        | MemberRequest::Timeout {
            community: target,
            target_pseudonym: member_pseudonym,
            ..
        }
        | MemberRequest::TimeoutRemove {
            community: target,
            target_pseudonym: member_pseudonym,
        }
        | MemberRequest::MemberBlock {
            community: target,
            target_pseudonym: member_pseudonym,
        }
        | MemberRequest::MemberUnblock {
            community: target,
            target_pseudonym: member_pseudonym,
        } => {
            let (id, _) = community(ctx, target)?;
            s.subject = member_person(ctx, &id, member_pseudonym)?;
            s.reversibility = match request {
                MemberRequest::RoleAssign { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::UnassignRole)
                }
                MemberRequest::RoleUnassign { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::AssignRole)
                }
                MemberRequest::Ban { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::UnbanMember)
                }
                MemberRequest::Unban { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::BanMember)
                }
                MemberRequest::Timeout { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::RemoveTimeout)
                }
                MemberRequest::TimeoutRemove { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::TimeoutMember)
                }
                MemberRequest::MemberBlock { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::UnblockUser)
                }
                MemberRequest::MemberUnblock { .. } => {
                    Reversibility::ReversibleByInverse(IntentKind::BlockUser)
                }
                MemberRequest::Kick { .. } => {
                    s.facts.push(Fact::RejoinNeedsInvite);
                    Reversibility::NeedsOthers
                }
                _ => Reversibility::Undoable,
            };
            // A block is ours alone: it reaches no member.
            if !matches!(
                request,
                MemberRequest::MemberBlock { .. } | MemberRequest::MemberUnblock { .. }
            ) {
                s.notifies = members(ctx, &id);
            }
        }
        _ => {}
    }
    Ok(())
}

/// The member a moderation or role request is about, as a person: the
/// grouped fingerprint of their pseudonym, the name on their verified card
/// beside it, and the full fingerprint as the confirm token, as for a
/// friend (finding 79 review, M3). There is no local nickname for a member.
fn member_person(
    ctx: &DaemonContext,
    community_id: &str,
    member_pseudonym: &str,
) -> Result<Subject, IpcResponse> {
    let key = pseudonym(member_pseudonym)
        .ok_or_else(|| IpcResponse::error(400, "member pseudonym: not a 32-byte hex key"))?;
    Ok(Subject::Person {
        local_nickname: None,
        display_name: ctx.communities.member_card_name(community_id, &key),
        fingerprint: rekindle_crypto::identity::key_fingerprint(&key.0),
    })
}

/// A community by anchor key or name: `(id, name)`.
pub(super) fn community(
    ctx: &DaemonContext,
    target: &str,
) -> Result<(String, String), IpcResponse> {
    ctx.resolve_community(target)
        .map(|m| (m.anchor, m.community_name))
}

/// The members a community action reaches (its known members, the
/// validated roster in the daemon).
pub(super) fn members(ctx: &DaemonContext, community_id: &str) -> Notifies {
    Notifies::Members(u32::try_from(ctx.communities.member_count(community_id)).unwrap_or(u32::MAX))
}

/// The channel `channel` of `target` as the subject, reaching its members.
fn channel_subject(
    ctx: &DaemonContext,
    target: &str,
    channel: &str,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    let (id, community_name) = community(ctx, target)?;
    s.subject = Subject::Channel {
        name: channel_name(ctx, &id, channel),
        community_name,
        id: channel.to_owned(),
    };
    s.notifies = members(ctx, &id);
    Ok(())
}

pub(super) fn channel_name(ctx: &DaemonContext, community_id: &str, channel_id: &str) -> String {
    let parsed = hex::decode(channel_id)
        .ok()
        .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
        .map(rekindle_types::id::ChannelId);
    parsed
        .and_then(|id| {
            ctx.communities
                .governance_state(community_id)
                .and_then(|state| state.channels.get(&id).map(|c| c.name.clone()))
        })
        .unwrap_or_else(|| channel_id.to_string())
}

/// A role's name and how many hold it.
fn role(
    ctx: &DaemonContext,
    community_id: &str,
    role_id: &str,
) -> Result<(String, u32), IpcResponse> {
    let state = ctx
        .communities
        .governance_state(community_id)
        .ok_or_else(|| unavailable("the community's governance", "not loaded"))?;
    let id = rekindle_types::id::RoleId::from_hex(role_id)
        .ok_or_else(|| IpcResponse::error(400, "invalid role id: must be 32 hex characters"))?;
    let name = state
        .roles
        .get(&id)
        .map_or_else(|| role_id.to_owned(), |r| r.name.clone());
    Ok((
        name,
        rekindle_governance::intent_facts::role_holders(&state, &id),
    ))
}

/// E6 for leaving: the last admin, or the only member.
fn leave_escalations(
    ctx: &DaemonContext,
    community_id: &str,
) -> Result<Vec<Escalation>, IpcResponse> {
    let state = ctx
        .communities
        .governance_state(community_id)
        .ok_or_else(|| unavailable("the community's governance", "not loaded"))?;
    let me = pseudonym(&ctx.my_pseudonym(community_id))
        .ok_or_else(|| unavailable("our pseudonym", "not in the community"))?;
    // The members the merge counts (finding I1), never the known members
    // a gossip announce or a registry read added.
    let members: Vec<_> = state.counted_members().cloned().collect();
    Ok(rekindle_governance::intent_facts::leave_escalations(
        &state,
        &me,
        &members,
        ctx.clock.now_secs(),
    ))
}

/// E7 for deleting `channel` (plan E3.1): the messages we store for it
/// (`repo::intent_facts::channel_messages`) and the members who read it
/// (`intent_facts::channel_members` over the registry's members).
async fn channel_delete_escalations(
    ctx: &DaemonContext,
    community_id: &str,
    channel: &str,
) -> Result<Vec<Escalation>, IpcResponse> {
    let state = ctx
        .communities
        .governance_state(community_id)
        .ok_or_else(|| unavailable("the community's governance", "not loaded"))?;
    let Some((id, hex_id)) =
        crate::daemon::dispatch::channel::resolve_channel(ctx, community_id, channel)
    else {
        return Err(IpcResponse::error(404, "channel not found"));
    };
    let members = roster(ctx, community_id);
    let (owner, db) = (ctx.require_owner()?, ctx.require_db()?);
    let messages = db
        .call(move |conn| rekindle_db::repo::intent_facts::channel_messages(conn, &owner, &hex_id))
        .await
        .map_err(|e| unavailable("the channel's messages", e))?;
    Ok(
        rekindle_governance::intent_facts::channel_delete_escalations(
            &state, &id, &members, messages,
        ),
    )
}

/// The community's members the merge counts, ourselves among them (finding
/// I1): the members a channel's read roster is drawn from. A key a gossip
/// announce or a registry read made known, and the merge never admitted,
/// is no member here.
pub(super) fn roster(
    ctx: &DaemonContext,
    community_id: &str,
) -> Vec<rekindle_types::id::PseudonymKey> {
    ctx.communities
        .governance_state(community_id)
        .map_or_default(|state| state.counted_members().cloned().collect())
}

pub(super) fn pseudonym(hex_key: &str) -> Option<rekindle_types::id::PseudonymKey> {
    hex::decode(hex_key)
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .map(rekindle_types::id::PseudonymKey)
}

/// The `ReEnrolDevice` review (ADR 0022 rules 4 and 9, plan E3.2
/// S7d-keys.10): it states the restore or copy the Host found and the seq
/// the old key is retired at (the lowest over the communities that found
/// it); nothing undoes it.
async fn re_enrol_selection(ctx: &DaemonContext, s: &mut Selection) -> Result<(), IpcResponse> {
    check_re_enrol_hold(ctx)?;
    let last_seq = crate::daemon::dispatch::adapter(ctx)
        .re_enrol_last_seq()
        .await
        .ok_or_else(|| IpcResponse::error(409, "this device's key needs no re-enrolment"))?;
    s.subject = Subject::Named {
        name: "this device's key in every community".into(),
    };
    s.facts.push(Fact::device_re_enrolment(last_seq));
    s.reversibility = Reversibility::Never;
    Ok(())
}

/// Device enrolment requests cannot start a review over a committed approval.
fn check_re_enrol_hold(ctx: &DaemonContext) -> Result<(), IpcResponse> {
    crate::daemon::dispatch::adapter(ctx)
        .require_no_held_re_enrol()
        .map_err(|error| match error {
            GovernanceRuntimeError::DeviceActRefused(reason) => IpcResponse::error(409, reason),
            error => IpcResponse::error(500, error.to_string()),
        })
}
