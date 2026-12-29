//! Group DMs (plan E2.6): each command is one Host request; the Host
//! validates it, reviews its intent and runs `operations::group_dm`.

use rekindle_ipc::protocol::{disappearing, group_dm, lobby};
use rekindle_types::dto::dm::{DisappearingTimerView, DmMessage};
use rekindle_types::dto::group_dm::GroupDmView;
use rekindle_types::dto::group_lobby::LobbyView;
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::game_server::ServerAddress;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// Create a group of us and `members` (2-7 friends) named `name`
/// (`group_dm::Create`); the answer is its id.
#[tauri::command]
pub async fn group_dm_create(
    name: String,
    members: Vec<String>,
    origin_peer: Option<String>,
    state: State<'_, SharedState>,
) -> Result<Done<String>, CommandError> {
    let create = group_dm::Create {
        name,
        members,
        origin_peer,
    };
    host_call::ask(&state, create).await
}

/// Accept a pending group invite (`group_dm::Accept`).
#[tauri::command]
pub async fn group_dm_accept(
    group_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, group_dm::Accept { group_id }).await
}

/// Decline a pending group invite (`group_dm::Decline`).
#[tauri::command]
pub async fn group_dm_decline(
    group_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, group_dm::Decline { group_id }).await
}

/// Leave a group (`group_dm::Leave`).
#[tauri::command]
pub async fn group_dm_leave(
    group_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, group_dm::Leave { group_id }).await
}

/// Rename a group we created (`group_dm::Rename`).
#[tauri::command]
pub async fn group_dm_rename(
    group_id: String,
    name: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, group_dm::Rename { group_id, name }).await
}

/// Invite friends into a group we created (`group_dm::Invite`).
#[tauri::command]
pub async fn group_dm_invite(
    group_id: String,
    members: Vec<String>,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, group_dm::Invite { group_id, members }).await
}

/// Set a DM's or group DM's disappearing-message timer
/// (`disappearing::Set`, plan E7.1).
#[tauri::command]
pub async fn disappearing_set(
    conversation: String,
    seconds: u32,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    let set = disappearing::Set {
        conversation,
        seconds,
    };
    host_call::ask(&state, set).await
}

/// The disappearing-message timer a DM or group DM carries now
/// (`disappearing::Get`, plan E7.1).
#[tauri::command]
pub async fn disappearing_get(
    conversation: String,
    state: State<'_, SharedState>,
) -> Result<Done<DisappearingTimerView>, CommandError> {
    host_call::ask(&state, disappearing::Get { conversation }).await
}

/// Send `body` to a group (`group_dm::Send`), a reply to `reply_to` (the
/// parent's client id) when given; the answer is the message's client id
/// once its row and echo are committed (`queued`, then
/// `GroupDmEvent::SendStatus`).
#[tauri::command]
pub async fn group_dm_send(
    group_id: String,
    body: String,
    reply_to: Option<String>,
    state: State<'_, SharedState>,
) -> Result<Done<String>, CommandError> {
    let send = group_dm::Send {
        group_id,
        body,
        reply_to,
        draft: None,
    };
    host_call::ask(&state, send).await
}

/// Report the draft to a group (`group_dm::Typing`): `typing` is whether it
/// holds text; the Host decides what goes out, as for a peer.
#[tauri::command]
pub async fn group_dm_typing(
    group_id: String,
    typing: bool,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, group_dm::Typing { group_id, typing }).await
}

/// Every group we are in and every unanswered invite (`group_dm::List`).
#[tauri::command]
pub async fn group_dm_list(
    state: State<'_, SharedState>,
) -> Result<Done<Vec<GroupDmView>>, CommandError> {
    host_call::ask(&state, group_dm::List).await
}

/// The newest `limit` messages of a group, only those that stand before
/// `before` when given, oldest first (`group_dm::Messages`).
#[tauri::command]
pub async fn group_dm_messages(
    group_id: String,
    limit: u32,
    before: Option<HistoryCursor>,
    state: State<'_, SharedState>,
) -> Result<Done<HistoryPage<DmMessage>>, CommandError> {
    let messages = group_dm::Messages {
        group_id,
        limit,
        before,
    };
    host_call::ask(&state, messages).await
}

/// Open a lobby in a group for the game we show (`lobby::Host`, plan E7.2
/// G6).
#[tauri::command]
pub async fn lobby_host(
    group_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, lobby::Host { group_id }).await
}

/// Join another member's open lobby (`lobby::Join`).
#[tauri::command]
pub async fn lobby_join(
    group_id: String,
    lobby_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, lobby::Join { group_id, lobby_id }).await
}

/// Leave a lobby we joined (`lobby::Leave`).
#[tauri::command]
pub async fn lobby_leave(
    group_id: String,
    lobby_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, lobby::Leave { group_id, lobby_id }).await
}

/// Close a lobby we host (`lobby::Close`).
#[tauri::command]
pub async fn lobby_close(
    group_id: String,
    lobby_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    host_call::ask(&state, lobby::Close { group_id, lobby_id }).await
}

/// Launch a lobby we host (`lobby::Launch`): `None` launches on our shown
/// game's server.
#[tauri::command]
pub async fn lobby_launch(
    group_id: String,
    lobby_id: String,
    server: Option<ServerAddress>,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    let launch = lobby::Launch {
        group_id,
        lobby_id,
        server,
    };
    host_call::ask(&state, launch).await
}

/// The lobby a group shows now, or none (`lobby::Get`).
#[tauri::command]
pub async fn lobby_get(
    group_id: String,
    state: State<'_, SharedState>,
) -> Result<Done<Option<LobbyView>>, CommandError> {
    host_call::ask(&state, lobby::Get { group_id }).await
}
