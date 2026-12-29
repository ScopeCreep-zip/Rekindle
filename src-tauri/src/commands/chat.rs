use rekindle_ipc::protocol::{dm, outbox};
use rekindle_types::dto::dm::DmMessage;
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::message::SendState;
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// A channel message and its parts, in the Host's DTO shape (plan E3.1 E2c).
pub use rekindle_types::dto::channel_message::{
    ChannelMessageView as Message, MessageAttachment as MessageAttachmentDto, MessagePoll,
    MessagePollAnswer, ReactionGroup,
};

/// The `send_state` column of a `messages` row (the schema's CHECK keeps it
/// in the vocabulary).
///
/// # Errors
/// The column is missing or holds an unknown state.
pub fn stored_send_state(row: &rusqlite::Row<'_>) -> rusqlite::Result<SendState> {
    let stored: String = row.get("send_state")?;
    SendState::parse(&stored).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("unknown send state {stored}").into(),
        )
    })
}

/// The state of a message read back from the network: at consensus, so
/// `sent` when it is ours and `delivered` otherwise.
#[must_use]
pub fn network_send_state(is_own: bool) -> SendState {
    if is_own {
        SendState::Sent
    } else {
        SendState::Delivered
    }
}

/// Send a direct message (`dm::Send`), a reply to `reply_to` (the parent's
/// client id) when given; the stored message.
#[tauri::command]
pub async fn send_message(
    to: String,
    body: String,
    reply_to: Option<String>,
    state: State<'_, SharedState>,
) -> Result<Done<DmMessage>, CommandError> {
    let send = dm::Send {
        peer_key: to,
        body,
        reply_to,
        draft: None,
    };
    host_call::ask(&state, send).await
}

/// Retry a send by its client id (`outbox::Retry`, plan E2.5): the stored
/// row goes out under the same id, so no new row appears; its state arrives
/// as `DmSendStatus`.
#[tauri::command]
pub async fn outbox_retry(
    client_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, outbox::Retry { client_id }).await
}

/// Discard a failed send by its client id (`outbox::Discard`).
#[tauri::command]
pub async fn outbox_discard(
    client_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, outbox::Discard { client_id }).await
}

/// Report the draft to a peer (`dm::Typing`): `typing` is whether it holds
/// text. The Host sends the start, its refresh and the idle stop (plan
/// E2.3); typing is dropped, never queued, when there is no route.
#[tauri::command]
pub async fn send_typing(
    peer_id: String,
    typing: bool,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    let report = dm::Typing {
        peer_key: peer_id,
        typing,
    };
    host_call::ask(&state, report).await
}

/// The newest `limit` messages with a friend, only those that stand before
/// `before` when given, oldest first (`dm::History`).
#[tauri::command]
pub async fn get_message_history(
    peer_id: String,
    limit: u32,
    before: Option<HistoryCursor>,
    state: State<'_, SharedState>,
) -> Result<Done<HistoryPage<DmMessage>>, CommandError> {
    let history = dm::History {
        peer_key: peer_id,
        limit,
        before,
    };
    host_call::ask(&state, history).await
}
