//! What the user has read, in a conversation of any kind: Host calls.

use rekindle_ipc::protocol::{IpcRequest, ReadingRequest};
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::{ConversationRef, UnreadIn};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// The window showed `seen` of `conversation` (`ReadingRequest::MarkRead`).
#[tauri::command]
pub async fn mark_read(
    conversation: ConversationRef,
    seen: Seen,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let request = ReadingRequest::MarkRead { conversation, seen };
    host_call::call(&state, IpcRequest::Reading(request)).await
}

/// Mark `conversation` unread from the message `from` on
/// (`ReadingRequest::MarkUnread`).
#[tauri::command]
pub async fn mark_unread(
    conversation: ConversationRef,
    from: MessageRef,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let request = ReadingRequest::MarkUnread { conversation, from };
    host_call::call(&state, IpcRequest::Reading(request)).await
}

/// What is unread in every conversation (`ReadingRequest::UnreadList`).
#[tauri::command]
pub async fn get_unread_counts(
    state: State<'_, SharedState>,
) -> Result<Done<Vec<UnreadIn>>, CommandError> {
    host_call::call(&state, IpcRequest::Reading(ReadingRequest::UnreadList)).await
}
