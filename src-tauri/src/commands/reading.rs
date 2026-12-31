//! What the user has read, in a conversation of any kind: Host calls.

use rekindle_ipc::protocol::reading;
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::{ConversationRef, UnreadIn};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// The window showed `seen` of `conversation` (`reading::MarkRead`).
#[tauri::command]
pub async fn mark_read(
    conversation: ConversationRef,
    seen: Seen,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, reading::MarkRead { conversation, seen }).await
}

/// Mark `conversation` unread from the message `from` on
/// (`reading::MarkUnread`).
#[tauri::command]
pub async fn mark_unread(
    conversation: ConversationRef,
    from: MessageRef,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, reading::MarkUnread { conversation, from }).await
}

/// What is unread in every conversation (`reading::UnreadList`).
#[tauri::command]
pub async fn get_unread_counts(
    state: State<'_, SharedState>,
) -> Result<Done<Vec<UnreadIn>>, CommandError> {
    host_call::ask(&state, reading::UnreadList).await
}
