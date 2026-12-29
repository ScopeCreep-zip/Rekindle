use rekindle_ipc::protocol::ChannelMessageRequest;
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest};
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use tauri::State;

use crate::commands::chat::Message;
use crate::state::SharedState;

/// Forward our stored copy of a channel message into another channel
/// (`CommunityRequest::ChannelMessageForward`); the source and destination
/// may be in different communities.
#[tauri::command]
pub async fn forward_channel_message(
    source_community_id: String,
    source_channel_id: String,
    source_message_id: String,
    dest_community_id: String,
    dest_channel_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let request = IpcRequest::Community(CommunityRequest::Messages(
        ChannelMessageRequest::ChannelMessageForward {
            source_community: source_community_id,
            source_channel: source_channel_id,
            source_message: source_message_id,
            dest_community: dest_community_id,
            dest_channel: dest_channel_id,
        },
    ));
    crate::host_call::call(&state, request).await
}

/// Post a message in a community channel (`ChannelMessageRequest::ChannelSend`).
#[tauri::command]
pub async fn send_channel_message(
    community_id: String,
    channel_id: String,
    body: String,
    reply_to_id: Option<String>,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let request = IpcRequest::Community(CommunityRequest::Messages(
        ChannelMessageRequest::ChannelSend {
            community: community_id,
            channel: channel_id,
            body,
            reply_to: reply_to_id,
            draft: None,
        },
    ));
    crate::host_call::call(&state, request).await
}

/// Replace the body of our message in a channel
/// (`CommunityRequest::ChannelMessageEdit`).
#[tauri::command]
pub async fn edit_channel_message(
    channel_id: String,
    message_id: String,
    new_body: String,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let request = IpcRequest::Community(CommunityRequest::Messages(
        ChannelMessageRequest::ChannelMessageEdit {
            channel: channel_id,
            message_id,
            body: new_body,
        },
    ));
    crate::host_call::call(&state, request).await
}

/// Delete our message in a channel (`CommunityRequest::ChannelMessageDelete`).
#[tauri::command]
pub async fn delete_channel_message(
    channel_id: String,
    message_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let request = IpcRequest::Community(CommunityRequest::Messages(
        ChannelMessageRequest::ChannelMessageDelete {
            channel: channel_id,
            message_id,
        },
    ));
    crate::host_call::call(&state, request).await
}

/// The latest `limit` messages of a channel, only those that stand before
/// `before` when given, our rows merged with the channel record's
/// (`CommunityRequest::ChannelMessages`).
#[tauri::command]
pub async fn get_channel_messages(
    channel_id: String,
    limit: u32,
    before: Option<HistoryCursor>,
    state: State<'_, SharedState>,
) -> Result<Done<HistoryPage<Message>>, CommandError> {
    let request = IpcRequest::Community(CommunityRequest::Messages(
        ChannelMessageRequest::ChannelMessages {
            channel: channel_id,
            limit,
            before,
        },
    ));
    crate::host_call::call(&state, request).await
}
