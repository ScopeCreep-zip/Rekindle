//! The selection of a channel message and channel key request (plans D3.3, E3.1).

use rekindle_ipc::protocol::community::messages;

use super::{channel_subject, ChannelMessageRequest, DaemonContext, Refusal, Selection};

/// `selection` for the channel message and channel key requests.
pub(super) fn selection(
    ctx: &DaemonContext,
    request: &ChannelMessageRequest,
    s: &mut Selection,
) -> Result<(), Refusal> {
    match request {
        ChannelMessageRequest::ChannelSend(messages::ChannelSend {
            community: target,
            channel,
            ..
        })
        | ChannelMessageRequest::MekRotate(messages::MekRotate {
            community: target,
            channel,
        }) => channel_subject(ctx, target, channel, s)?,
        ChannelMessageRequest::ChannelMessageEdit(messages::ChannelMessageEdit {
            channel, ..
        })
        | ChannelMessageRequest::ChannelMessageDelete(messages::ChannelMessageDelete {
            channel,
            ..
        }) => {
            select_channel_post(ctx, channel, s)?;
        }
        ChannelMessageRequest::ChannelMessageForward(_)
        | ChannelMessageRequest::ChannelMessageAdminDelete(_)
        | ChannelMessageRequest::ChannelMessageBulkDelete(_) => {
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
) -> Result<(), Refusal> {
    let target =
        crate::host::adapters::governance::channel_messages::community_of_channel(ctx, channel)
            .ok_or_else(|| Refusal::new(404, "channel not found"))?;
    channel_subject(ctx, &target, channel, s)
}
