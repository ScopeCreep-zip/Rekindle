use rekindle_ipc::protocol::host;
use rekindle_node::host::settings_view::{SettingsTab, SettingsTabRequest};
use rekindle_types::display::NetworkState;
use rekindle_types::dto::{CommandError, Done};
use tauri::{Manager, State};

use crate::state::SharedState;
use crate::window_labels;
use crate::windows::{self, ChatTarget, OpenMode};

/// Transition from login window to buddy list after successful authentication.
///
/// Creates a fresh buddy-list window so its `onMount → hydrateState()` runs
/// AFTER the backend identity is set, then destroys the login window.
#[tauri::command]
pub async fn show_buddy_list(
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    windows::open_buddy_list(&app, state.inner()).await?;
    // Destroy login window (if still alive). Using destroy() for immediate
    // label cleanup — close() is async and would cause label collisions
    // if the user somehow triggers this path again quickly.
    if let Some(login) = app.get_webview_window(window_labels::LOGIN) {
        let _ = login.destroy();
    }
    Ok(())
}

/// Quit Rekindle from the menu bar: the tray's Quit (`tray::quit_rekindle`). Closing
/// the buddy list only hides it and leaves the app in the tray.
#[tauri::command]
pub async fn quit_app(app: tauri::AppHandle) {
    crate::tray::quit_rekindle(&app);
}

/// Open a chat window: 1:1 with a friend or community member, or a group
/// DM. The window title is resolved from backend state.
#[tauri::command]
pub async fn open_chat_window(
    target: ChatTarget,
    call_reason: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let pool = state.db.current()?;
    // Call setup can open a chat on either side of the call. Only the
    // caller's own start, or a direct open command, takes focus.
    let mode = match call_reason.as_deref() {
        None | Some("call-started") => OpenMode::Foreground,
        Some(_) => OpenMode::Background,
    };
    windows::open_chat_window(&app, state.inner(), &pool, &target, mode).await
}

/// Open the settings window, optionally to a specific tab.
#[tauri::command]
pub async fn open_settings_window(
    tab: Option<SettingsTab>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    windows::open_settings(&app, tab)
}

/// Read the current Settings selection after subscribing for changes.
#[tauri::command]
pub async fn get_settings_tab(state: State<'_, SharedState>) -> Result<SettingsTabRequest, String> {
    Ok(state.host.get().await.settings_tab())
}

/// Commit a rail selection in the Host's order of accepted requests.
#[tauri::command]
pub async fn select_settings_tab(
    tab: SettingsTab,
    state: State<'_, SharedState>,
) -> Result<SettingsTabRequest, String> {
    let host = state.host.get().await;
    Ok(windows::request_settings_tab(&state, &host, tab))
}

/// Open the skin editor from Settings → Appearance (plan E7.7.5).
#[tauri::command]
pub async fn open_skin_editor_window(app: tauri::AppHandle) -> Result<(), String> {
    windows::open_skin_editor(&app)
}

/// Open, or close if open, the pack popup `popup` beside the calling skin
/// window (plan SK2-A5). The Host has answered the pack's `LaunchPopup`;
/// the popup's place comes from the skin the Host shows now (`SkinGet`),
/// never from the webview. An invalid name, or a skin whose launcher has
/// no such popup, is an error.
#[tauri::command]
pub async fn open_skin_popup(
    popup: String,
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let name = window_labels::PopupName::parse(&popup)
        .ok_or_else(|| "invalid popup name: 1 to 64 ASCII letters and digits".to_owned())?;
    let outline = windows::popup::launcher_outline(&window)?;
    if windows::popup::close_if_open(&app, &window, &name) {
        return Ok(());
    }
    let shown = rekindle_ipc::protocol::skin::Get { id: None };
    let skin = crate::host_call::ask(&state, shown)
        .await
        .map_err(|e| e.to_string())?;
    let place = windows::popup_place::served_popup(&skin.value.shells, outline, name.as_str())
        .ok_or_else(|| "the shown skin has no such popup for this window".to_owned())?;
    windows::popup::open(&app, state.inner(), &window, &name, place)
}

/// Open a community window, or the community browser when `community_id`
/// is absent.
#[tauri::command]
pub async fn open_community_window(
    community_id: Option<String>,
    channel: Option<String>,
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    windows::open_community_window(
        &app,
        state.inner(),
        community_id.as_deref(),
        channel.as_deref(),
    )
}

/// Open a profile window for a friend or community member.
#[tauri::command]
pub async fn open_profile_window(
    public_key: String,
    app: tauri::AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let pool = state.db.current()?;
    windows::open_profile_window(
        &app,
        state.inner(),
        &pool,
        &public_key,
        OpenMode::Foreground,
    )
    .await
}

/// Wave 12 W12.7 — pop the active call into its own webview window.
#[tauri::command]
pub async fn open_call_window(call_id: String, app: tauri::AppHandle) -> Result<(), String> {
    windows::open_call_window(&app, &call_id, OpenMode::Foreground)
}

/// Open an https link in the system browser (`host::LinkOpen`): the
/// Host holds it for review, an `OpenExternalUrl` whose proof states that
/// the site will see our IP address, and once committed answers the
/// normalized URL, which this opens. This is the only way the webview opens
/// a link: the opener plugin's own link interception is off.
#[tauri::command]
pub async fn open_external_url(
    url: String,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, crate::state::SharedState>,
) -> Result<rekindle_types::dto::Done<String>, rekindle_types::dto::CommandError> {
    let request = rekindle_ipc::protocol::host::LinkOpen { url };
    let done = match crate::host_call::ask(&state, request).await {
        Ok(done) => done,
        Err(rekindle_types::dto::CommandError::IntentRequired(review)) => {
            // Its commit opens the URL (`commands::intent::intent_commit`).
            state
                .held_links
                .held(review.intent_id, crate::held_links::Asked::Link);
            return Err(rekindle_types::dto::CommandError::IntentRequired(review));
        }
        Err(e) => return Err(e),
    };
    crate::held_links::open(window.app_handle(), &done.value)?;
    Ok(done)
}

/// How the node stands on the network (`host::NetworkStatus`): a window reads
/// it once, and each later change is an event.
#[tauri::command]
pub async fn get_network_status(
    state: State<'_, SharedState>,
) -> Result<Done<NetworkState>, CommandError> {
    crate::host_call::ask(&state, host::NetworkStatus).await
}
