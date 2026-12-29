//! The selection of a channel message and channel key request (plans D3.3, E3.1).

use super::{
    channel_name, community, members, ChannelMessageRequest, DaemonContext, IpcResponse, Selection,
    Subject,
};

/// `selection` for the channel message and channel key requests.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &ChannelMessageRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        ChannelMessageRequest::ChannelSend {
            community: target,
            channel,
            ..
        }
        | ChannelMessageRequest::MekRotate {
            community: target,
            channel,
        } => select_channel(ctx, target, channel, s)?,
        ChannelMessageRequest::ChannelMessageEdit { channel, .. }
        | ChannelMessageRequest::ChannelMessageDelete { channel, .. } => {
            select_channel_post(ctx, channel, s)?;
        }
        ChannelMessageRequest::ChannelMessageForward { .. }
        | ChannelMessageRequest::ChannelMessageAdminDelete { .. }
        | ChannelMessageRequest::ChannelMessageBulkDelete { .. } => {
            super::super::community_messages::selection(ctx, request, s)?;
        }
        _ => {}
    }
    Ok(())
}

pub(in crate::host::intent_select) fn select_channel_post(
    ctx: &DaemonContext,
    channel: &str,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    let target =
        crate::host::adapters::governance::channel_messages::community_of_channel(ctx, channel)
            .ok_or_else(|| IpcResponse::error(404, "channel not found"))?;
    select_channel(ctx, &target, channel, s)
}

fn select_channel(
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
