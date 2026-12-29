//! The selection of a channel message and channel key request (plans D3.3, E3.1).

use super::{channel_subject, ChannelMessageRequest, DaemonContext, IpcResponse, Selection};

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
        } => channel_subject(ctx, target, channel, s)?,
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
    channel_subject(ctx, &target, channel, s)
}
