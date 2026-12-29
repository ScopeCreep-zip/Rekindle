//! Threads (plan E3.1 E3), answered by the Host.

use rekindle_ipc::protocol::RichRequest;
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest};
use rekindle_types::dto::{CommandError, Done};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;
use rekindle_types::dto::channel_message::ChannelMessageView;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::read_position::MessageRef;
use rekindle_types::thread::{ForumPostCreated, ThreadInfo, ThreadReplyOutcome};

/// Open a thread off a channel message (`CommunityRequest::ThreadCreate`).
#[tauri::command]
pub async fn create_thread(
    state: State<'_, SharedState>,
    community_id: String,
    channel_id: String,
    name: Option<String>,
    starter: MessageRef,
    forum_tag: Option<String>,
    auto_archive_seconds: Option<u64>,
) -> Result<Done<String>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadCreate {
            community: community_id,
            channel_id,
            name,
            starter,
            forum_tag,
            auto_archive_seconds,
        })),
    )
    .await
}

/// A channel's threads (`CommunityRequest::ThreadList`).
#[tauri::command]
pub async fn get_channel_threads(
    state: State<'_, SharedState>,
    community_id: String,
    channel_id: String,
) -> Result<Done<Vec<ThreadInfo>>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadList {
            community: community_id,
            channel_id,
        })),
    )
    .await
}

/// A channel's open threads (`CommunityRequest::ThreadListActive`).
#[tauri::command]
pub async fn get_active_threads(
    state: State<'_, SharedState>,
    community_id: String,
    channel_id: String,
) -> Result<Done<Vec<ThreadInfo>>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadListActive {
            community: community_id,
            channel_id,
        })),
    )
    .await
}

/// Post to a thread, and to its channel too when `also_to_channel`
/// (`CommunityRequest::ThreadSend`).
#[tauri::command]
pub async fn send_thread_message(
    state: State<'_, SharedState>,
    community_id: String,
    thread_id: String,
    body: String,
    also_to_channel: bool,
) -> Result<Done<ThreadReplyOutcome>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadSend {
            community: community_id,
            thread_id,
            body,
            also_to_channel,
            draft: None,
        })),
    )
    .await
}

/// Open a forum post: the thread and its starter, one outcome
/// (`CommunityRequest::CreateForumPost`, plan E3.3 FT1).
#[tauri::command]
pub async fn create_forum_post(
    state: State<'_, SharedState>,
    community_id: String,
    channel_id: String,
    title: String,
    forum_tag: Option<String>,
    body: String,
) -> Result<Done<ForumPostCreated>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::CreateForumPost {
            community: community_id,
            channel_id,
            title,
            forum_tag,
            body,
        })),
    )
    .await
}

/// The latest `limit` messages of a thread, only those that stand before
/// `before` when given (`CommunityRequest::ThreadMessages`).
#[tauri::command]
pub async fn get_thread_messages(
    state: State<'_, SharedState>,
    community_id: String,
    thread_id: String,
    limit: u32,
    before: Option<HistoryCursor>,
) -> Result<Done<HistoryPage<ChannelMessageView>>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadMessages {
            community: community_id,
            thread_id,
            limit,
            before,
        })),
    )
    .await
}

/// Archive a thread (`CommunityRequest::ThreadArchive`).
#[tauri::command]
pub async fn archive_thread(
    state: State<'_, SharedState>,
    community_id: String,
    thread_id: String,
) -> Result<Done<serde_json::Value>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadArchive {
            community: community_id,
            thread_id,
        })),
    )
    .await
}

/// Reopen a thread (`CommunityRequest::ThreadUnarchive`).
#[tauri::command]
pub async fn unarchive_thread(
    state: State<'_, SharedState>,
    community_id: String,
    thread_id: String,
) -> Result<Done<serde_json::Value>, CommandError> {
    host_call::call(
        &state,
        IpcRequest::Community(CommunityRequest::Rich(RichRequest::ThreadUnarchive {
            community: community_id,
            thread_id,
        })),
    )
    .await
}
