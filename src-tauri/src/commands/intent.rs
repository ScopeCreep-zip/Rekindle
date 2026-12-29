//! The window's side of the intent gate (plan E1.1, U1.6; ADR 0019): the
//! commit and cancel of an action the Host held for review, and the undo of
//! one that ran. Each is a Host call; the window only renders the review
//! and collects its proof.

use rekindle_ipc::protocol::IpcRequest;
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::intent::{IntentId, IntentProof};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// Commit a held action with the proof its review asks for
/// (`IpcRequest::IntentCommit`). The answer is the action's own; a review
/// whose facts changed comes back as a fresh `IntentRequired`. A committed
/// `LinkOpen` this window asked for opens its URL here, the one opener.
#[tauri::command]
pub async fn intent_commit(
    intent_id: IntentId,
    proof: IntentProof,
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    let commit = IpcRequest::IntentCommit { intent_id, proof };
    let done: Done<serde_json::Value> = match host_call::call(&state, commit).await {
        Ok(done) => done,
        Err(CommandError::IntentRequired(again)) => {
            state.held_links.held_again(intent_id, again.intent_id);
            return Err(CommandError::IntentRequired(again));
        }
        // A refused proof leaves the review held: it may be committed again.
        Err(refused) => return Err(refused),
    };
    if let Some(url) = state.held_links.committed(intent_id, &done.value) {
        crate::held_links::open(&app, &url)?;
    }
    Ok(done)
}

/// Drop a held action (`IpcRequest::IntentCancel`). Its value is the
/// error the cancelled call ends with (`CommandError::Cancelled`), so the
/// window rejects that call with the Host's answer, never one of its own.
#[tauri::command]
pub async fn intent_cancel(
    intent_id: IntentId,
    state: State<'_, SharedState>,
) -> Result<Done<CommandError>, CommandError> {
    state.held_links.dropped(intent_id);
    let done: Done<serde_json::Value> =
        host_call::call(&state, IpcRequest::IntentCancel { intent_id }).await?;
    Ok(Done {
        value: CommandError::Cancelled,
        undo: done.undo,
    })
}

/// Take back an action that ran, while its offer lasts (`IpcRequest::Undo`).
#[tauri::command]
pub async fn undo(
    id: IntentId,
    state: State<'_, SharedState>,
) -> Result<Done<serde_json::Value>, CommandError> {
    host_call::call(&state, IpcRequest::Undo { id }).await
}
