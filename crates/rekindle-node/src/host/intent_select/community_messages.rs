//! The selection of a channel message forward or a moderator's delete
//! (plan E3.1 E2d): the channel it lands in or deletes from, the members it
//! reaches, and for a forward the E4 `CrossAudience` when the destination's
//! readers differ from the source's (`intent_facts::forward_escalations`
//! over `channel_members`).

use rekindle_governance::intent_facts::{forward_escalations, ChannelAudience};
use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::Refusal;
use rekindle_ipc::protocol::{community::messages, ChannelMessageRequest};
use rekindle_types::intent::Subject;

use super::community::{channel_name, community, members, roster};
use super::unavailable;
use crate::daemon::dispatch::{adapter, DaemonContext};

/// Fill `s` for a forward, an admin delete or a bulk delete.
///
/// # Errors
/// A community is not joined, a channel is unknown, or a governance is not
/// loaded.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &ChannelMessageRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        ChannelMessageRequest::ChannelMessageForward(messages::ChannelMessageForward {
            source_community,
            source_channel,
            dest_community,
            dest_channel,
            ..
        }) => {
            let (from_id, _) = community(ctx, source_community)?;
            let (to_id, to_name) = community(ctx, dest_community)?;
            s.escalations =
                cross_audience(ctx, (&from_id, source_channel), (&to_id, dest_channel))?;
            s.subject = Subject::Channel {
                name: channel_name(ctx, &to_id, dest_channel),
                community_name: to_name,
                id: dest_channel.clone(),
            };
            s.notifies = members(ctx, &to_id);
        }
        ChannelMessageRequest::ChannelMessageAdminDelete(messages::ChannelMessageAdminDelete {
            community: target,
            channel,
            ..
        })
        | ChannelMessageRequest::ChannelMessageBulkDelete(messages::ChannelMessageBulkDelete {
            community: target,
            channel,
            ..
        }) => {
            let (id, community_name) = community(ctx, target)?;
            s.subject = Subject::Channel {
                name: channel_name(ctx, &id, channel),
                community_name,
                id: channel.clone(),
            };
            s.notifies = members(ctx, &id);
        }
        _ => {}
    }
    Ok(())
}

/// E4 for a forward from `(community, channel)` `from` into `to`.
fn cross_audience(
    ctx: &DaemonContext,
    from: (&str, &str),
    to: (&str, &str),
) -> Result<Vec<rekindle_types::intent::Escalation>, Refusal> {
    let side = |(community_id, channel): (&str, &str)| {
        let state = ctx
            .communities
            .governance_state(community_id)
            .ok_or_else(|| unavailable("the community's governance", "not loaded"))?;
        let id = adapter(ctx)
            .channel_named(community_id, channel)
            .ok_or_else(|| Refusal::new(404, "channel not found"))?;
        Ok::<_, Refusal>((state, id, roster(ctx, community_id)))
    };
    let (from_state, from_channel, from_members) = side(from)?;
    let (to_state, to_channel, to_members) = side(to)?;
    Ok(forward_escalations(
        ChannelAudience {
            state: &from_state,
            channel: &from_channel,
            members: &from_members,
        },
        ChannelAudience {
            state: &to_state,
            channel: &to_channel,
            members: &to_members,
        },
    ))
}
