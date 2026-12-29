//! Channel message handlers: Send, the message changes and the history
//! reads.

use crate::daemon::DaemonState;
use rekindle_ipc::protocol::ChannelMessageRequest;
use rekindle_ipc::protocol::IpcResponse;
use rekindle_types::history_place::HistoryCursor;

use crate::host::adapters::channel::changes::MessageChange;
use crate::host::adapters::channel::HostChannel;

use super::channel::resolve_channel;
use super::{state_error, DaemonContext};

/// A message to post, as the request named it.
pub(crate) struct PostText {
    pub body: String,
    pub reply_to: Option<String>,
    /// The revision of the channel's draft it was typed as.
    pub draft: Option<u64>,
}

async fn handle_send(
    ctx: &DaemonContext,
    state: DaemonState,
    community: &str,
    channel: &str,
    text: PostText,
) -> IpcResponse {
    if !state.can_write() {
        return state_error(state, "write");
    }
    let membership = match ctx.resolve_community(community) {
        Ok(m) => m,
        Err(e) => return e,
    };
    let Some((_, channel_id)) = resolve_channel(ctx, &membership.anchor, channel) else {
        return IpcResponse::error(404, "channel not found");
    };
    post(
        ctx,
        HostChannel::new(ctx),
        &membership.anchor,
        &channel_id,
        text,
    )
    .await
}

#[cfg(all(feature = "webdriver-test", debug_assertions))]
pub(crate) async fn handle_post_skipping_local_permission(
    ctx: &DaemonContext,
    state: DaemonState,
    channel: &str,
    text: PostText,
) -> IpcResponse {
    if !state.can_write() {
        return state_error(state, "write");
    }
    let adapter = HostChannel::for_post_skipping_local_permission(ctx);
    let Some(community_id) =
        crate::host::adapters::governance::channel_messages::community_of_channel(ctx, channel)
    else {
        return IpcResponse::error(404, "channel not found");
    };
    post(ctx, adapter, &community_id, channel, text).await
}

/// The Host's channel send, on both modes: the post's state and id.
async fn post(
    ctx: &DaemonContext,
    channel: HostChannel,
    community_id: &str,
    channel_id: &str,
    text: PostText,
) -> IpcResponse {
    let sent = channel
        .send(
            community_id,
            channel_id,
            &text.body,
            text.reply_to,
            text.draft,
        )
        .await;
    match sent {
        Ok(sent) => {
            ctx.communities
                .mark_channel_synced(community_id, channel_id);
            IpcResponse::ok(&serde_json::json!({
                "status": sent.state,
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
        return IpcResponse::error(404, "channel not found");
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
        ChannelMessageRequest::ChannelSend {
            community,
            channel,
            body,
            reply_to,
            draft,
        } => {
            let text = PostText {
                body,
                reply_to,
                draft,
            };
            handle_send(ctx, state, &community, &channel, text).await
        }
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
/// for `ChannelMessages`.
pub(crate) async fn handle_read(
    ctx: &DaemonContext,
    state: DaemonState,
    channel: &str,
    before: Option<HistoryCursor>,
    limit: u32,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let host = HostChannel::new(ctx);
    // A withdrawn community's channel reads no history (defect 160): its
    // window keeps what it already shows, and hears no "not found".
    let page = if crate::host::join_withdrawal::holds_channel(ctx, channel) {
        host.empty_page(before).await
    } else {
        let Some(community_id) =
            crate::host::adapters::governance::channel_messages::community_of_channel(ctx, channel)
        else {
            return IpcResponse::error(404, "channel not found");
        };
        host.history(&community_id, channel, before, limit).await
    };
    match page {
        Ok(page) => IpcResponse::ok(&page),
        Err(e) => {
            let code = match e {
                rekindle_channel::error::ChannelError::PermissionDenied(_) => 403,
                rekindle_channel::error::ChannelError::ChannelNotFound(_)
                | rekindle_channel::error::ChannelError::CommunityNotFound(_) => 404,
                _ => 500,
            };
            IpcResponse::error(code, format!("channel history: {e}"))
        }
    }
}
