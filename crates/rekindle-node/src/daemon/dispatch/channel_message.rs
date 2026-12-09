//! Channel message handlers: Send, the message changes and the history
//! reads.

use crate::daemon::DaemonState;
use rekindle_ipc::protocol::ChannelMessageRequest;
use rekindle_ipc::protocol::{CommunityContentRead, IpcResponse};
use rekindle_types::dto::channel_message::ChannelMessageView;

use crate::host::adapters::channel::changes::MessageChange;
use crate::host::adapters::channel::HostChannel;

use super::channel::resolve_channel;
use super::{state_error, DaemonContext};

pub(crate) async fn handle_send(
    ctx: &DaemonContext,
    state: DaemonState,
    community: &str,
    channel: &str,
    body: &str,
    reply_to: Option<String>,
) -> IpcResponse {
    if !state.can_write() {
        return state_error(state, "write");
    }
    let membership = match ctx.resolve_community(community) {
        Ok(m) => m,
        Err(e) => return e,
    };
    let Some((_, channel_id)) = resolve_channel(ctx, &membership.anchor, channel) else {
        return IpcResponse::error(404, format!("channel '{channel}' not found"));
    };
    post(
        ctx,
        HostChannel::new(ctx),
        &membership.anchor,
        &channel_id,
        body,
        reply_to,
    )
    .await
}

/// Post `body` to `channel` (a channel id; plan E3.1 E2b).
pub(crate) async fn handle_post(
    ctx: &DaemonContext,
    state: DaemonState,
    channel: &str,
    body: &str,
    reply_to: Option<String>,
) -> IpcResponse {
    post_to_channel(ctx, state, HostChannel::new(ctx), channel, body, reply_to).await
}

#[cfg(all(feature = "webdriver-test", debug_assertions))]
pub(crate) async fn handle_post_skipping_local_permission(
    ctx: &DaemonContext,
    state: DaemonState,
    channel: &str,
    body: &str,
    reply_to: Option<String>,
) -> IpcResponse {
    post_to_channel(
        ctx,
        state,
        HostChannel::for_post_skipping_local_permission(ctx),
        channel,
        body,
        reply_to,
    )
    .await
}

async fn post_to_channel(
    ctx: &DaemonContext,
    state: DaemonState,
    adapter: HostChannel,
    channel: &str,
    body: &str,
    reply_to: Option<String>,
) -> IpcResponse {
    if !state.can_write() {
        return state_error(state, "write");
    }
    let Some(community_id) =
        crate::host::adapters::governance::channel_messages::community_of_channel(ctx, channel)
    else {
        return IpcResponse::error(404, format!("channel '{channel}' not found"));
    };
    post(ctx, adapter, &community_id, channel, body, reply_to).await
}

/// The Host's channel send, on both modes, as a reply to the message at
/// id `reply_to` when given: the post's state and id.
async fn post(
    ctx: &DaemonContext,
    channel: HostChannel,
    community_id: &str,
    channel_id: &str,
    body: &str,
    reply_to: Option<String>,
) -> IpcResponse {
    match channel.send(community_id, channel_id, body, reply_to).await {
        Ok(sent) => {
            ctx.communities
                .mark_channel_synced(community_id, channel_id);
            IpcResponse::ok(&serde_json::json!({
                "status": sent.status,
                "messageId": sent.message_id,
                "timestamp": sent.timestamp_ms,
            }))
        }
        Err(e) => crate::host::adapters::channel::refusal(&e),
    }
}

/// Edit or delete our message `message_id` in `channel` (plan E3.1 E2): an
/// entry in our record (plan E3.3).
pub(crate) async fn handle_change(
    ctx: &DaemonContext,
    state: DaemonState,
    channel: &str,
    message_id: &str,
    change: MessageChange,
) -> IpcResponse {
    if !state.can_write() {
        return state_error(state, "write");
    }
    let Some(community_id) =
        crate::host::adapters::governance::channel_messages::community_of_channel(ctx, channel)
    else {
        return IpcResponse::error(404, format!("channel '{channel}' not found"));
    };
    match HostChannel::new(ctx)
        .change_own_message(&community_id, channel, message_id, change)
        .await
    {
        Ok(()) => IpcResponse::ok(&serde_json::Value::Null),
        Err(e @ rekindle_channel::ChannelError::ChangeRefused(_)) => {
            IpcResponse::error(409, e.to_string())
        }
        Err(e) => IpcResponse::error(500, format!("channel message change failed: {e}")),
    }
}

/// Route a channel message send, edit or delete (the community router's
/// channel-message arm) to its handler.
pub(crate) async fn handle(
    ctx: &DaemonContext,
    state: DaemonState,
    request: ChannelMessageRequest,
) -> IpcResponse {
    match request {
        ChannelMessageRequest::ChannelMessageSend {
            channel,
            body,
            reply_to,
        } => handle_post(ctx, state, &channel, &body, reply_to).await,
        ChannelMessageRequest::ChannelMessageEdit {
            channel,
            message_id,
            body,
        } => {
            let change = MessageChange::Edit { body };
            handle_change(ctx, state, &channel, &message_id, change).await
        }
        ChannelMessageRequest::ChannelMessageDelete {
            channel,
            message_id,
        } => handle_change(ctx, state, &channel, &message_id, MessageChange::Delete).await,
        _ => IpcResponse::error(400, "not a channel message request"),
    }
}

/// Read a page of a channel's history (plan E3.1 E2c): the router's arm
/// for `ChannelMessages` and `ChannelMessagesBefore`.
pub(crate) async fn handle_read(
    ctx: &DaemonContext,
    state: DaemonState,
    request: ChannelMessageRequest,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let withdrawn = || {
        IpcResponse::ok(&CommunityContentRead::<ChannelMessageView>::Withdrawn {
            withdrawn: rekindle_types::dto::community::WITHDRAWN_MESSAGES.into(),
        })
    };
    let (community_id, channel, before, limit) = match request {
        ChannelMessageRequest::ChannelMessages { channel, limit } => {
            let Some(community_id) =
                crate::host::adapters::governance::channel_messages::community_of_channel(
                    ctx, &channel,
                )
            else {
                return ctx
                    .communities
                    .withdrawn_channel_reason(&channel)
                    .map_or_else(
                        || IpcResponse::error(404, "Channel not found."),
                        |_| withdrawn(),
                    );
            };
            (community_id, channel, None, limit)
        }
        ChannelMessageRequest::ChannelMessagesBefore {
            community,
            channel,
            before_timestamp,
            limit,
        } => match ctx.resolve_community(&community) {
            Ok(membership) => (membership.anchor, channel, Some(before_timestamp), limit),
            Err(e @ IpcResponse::Error { code: 404, .. }) => {
                return ctx
                    .communities
                    .withdrawn_target(&community)
                    .map_or(e, |_| withdrawn());
            }
            Err(e) => return e,
        },
        _ => return IpcResponse::error(400, "not a channel history request"),
    };
    let channel_adapter = crate::host::adapters::channel::HostChannel::new(ctx);
    let result = channel_adapter
        .history(&community_id, &channel, before, limit)
        .await;
    if ctx.communities.withdrawn_reason(&community_id).is_some() {
        return withdrawn();
    }
    use rekindle_channel::error::ChannelError;
    match result {
        Ok(messages) => IpcResponse::ok(&CommunityContentRead::Rows(messages)),
        Err(e @ ChannelError::PermissionDenied(_)) => IpcResponse::error(403, e.to_string()),
        Err(ChannelError::ChannelNotFound(_)) => IpcResponse::error(404, "Channel not found."),
        Err(ChannelError::CommunityNotFound(_)) => IpcResponse::error(404, "Community not found."),
        Err(_) => IpcResponse::error(500, "Channel history could not be read."),
    }
}
