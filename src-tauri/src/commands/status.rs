//! Our status, message, name and avatar are Host calls (plan E1.1): the
//! Host owns our presence and profile and publishes every change.

use rekindle_ipc::protocol::{presence, profile};
use rekindle_types::dto::presence::OwnPresenceView;
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::image_kind::ImageKind;
use rekindle_types::presence::SessionStatus;
use tauri::State;

use crate::host_call;
use crate::state::SharedState;

/// Set our status (`presence::Set`); "Appear Offline" is `invisible`.
#[tauri::command]
pub async fn set_status(
    status: SessionStatus,
    state: State<'_, SharedState>,
) -> Result<Done<OwnPresenceView>, CommandError> {
    host_call::ask(&state, presence::Set { status }).await
}

/// Set our status message (`presence::SetMessage`).
#[tauri::command]
pub async fn set_status_message(
    message: String,
    state: State<'_, SharedState>,
) -> Result<Done<OwnPresenceView>, CommandError> {
    host_call::ask(&state, presence::SetMessage { message }).await
}

/// Change the name we show (`profile::SetNickname`).
#[tauri::command]
pub async fn set_nickname(
    nickname: String,
    state: State<'_, SharedState>,
) -> Result<Done<String>, CommandError> {
    let request = profile::SetNickname {
        display_name: nickname,
    };
    host_call::ask(&state, request).await
}

/// Our bio (`profile::BioGet`, plan E7.2); `None` when we have none.
#[tauri::command]
pub async fn get_bio(state: State<'_, SharedState>) -> Result<Done<Option<String>>, CommandError> {
    host_call::ask(&state, profile::BioGet).await
}

/// A friend's bio as they last sent it (`profile::FriendBioGet`, plan E7.2);
/// `None` when they sent none.
#[tauri::command]
pub async fn get_friend_bio(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Done<Option<String>>, CommandError> {
    host_call::ask(&state, profile::FriendBioGet { public_key }).await
}

/// Change our bio (`profile::SetBio`, plan E7.2): blank removes it; the Host
/// sends it to every accepted friend. The bio as stored.
#[tauri::command]
pub async fn set_bio(
    bio: String,
    state: State<'_, SharedState>,
) -> Result<Done<Option<String>>, CommandError> {
    host_call::ask(&state, profile::SetBio { bio }).await
}

/// Change our avatar (`profile::SetAvatar`): `kind` is the file picker's MIME
/// type; the Host decodes the picture as that kind only and makes it a 128 px
/// WebP.
#[tauri::command]
pub async fn set_avatar(
    avatar_data: Vec<u8>,
    kind: ImageKind,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    let request = profile::SetAvatar {
        image: avatar_data,
        kind,
    };
    host_call::ask(&state, request).await
}

/// Our own or a friend's avatar as WebP bytes (`profile::AvatarGet`).
#[tauri::command]
pub async fn get_avatar(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Done<Option<Vec<u8>>>, CommandError> {
    host_call::ask(&state, profile::AvatarGet { public_key }).await
}
