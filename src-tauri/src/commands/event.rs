//! The per-window event stream. See `crate::event_router`.

use rekindle_types::subscription_events::Cursor;
use tauri::ipc::Channel;
use tauri::{State, WebviewWindow};

use crate::event_router::{OutboundEnvelope, WindowFrame};
use crate::event_snapshot::{resume_window, standing_for};
use crate::state::SharedState;

/// The node's time. A window asks before it draws anything, and again when it
/// is shown after being hidden; between those, every frame of its event stream
/// carries it. No window reads its own clock.
#[tauri::command]
pub async fn node_time(state: State<'_, SharedState>) -> Result<rekindle_ipc::Timestamp, String> {
    Ok(state.event_router.now())
}

/// Open this window's event stream on `channel`.
///
/// `from` is `None` for a window that just opened: it hydrates its history
/// from the database, so only the session's standing events (a security
/// alert raised before it subscribed, plan E7.1) and the reviews the backend
/// holds (`heldReviews`) are handed to it. A window
/// that reloaded passes the last cursor it processed (plan D3.2) and
/// receives the journaled events after it that were addressed to it, then
/// `resumed`, then the same standing snapshot (the held reviews included,
/// plan E3.2 S7d-keys.10); or `invalidSession` when the host can no longer
/// serve the cursor, and it reloads. The window is identified by the webview that invoked the
/// command, so it cannot subscribe as another window.
#[tauri::command]
pub async fn subscribe_events(
    window: WebviewWindow,
    channel: Channel<WindowFrame>,
    from: Option<Cursor>,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let label = window.label().to_owned();
    let call_id = window.url().ok().and_then(|url| {
        url.query_pairs()
            .find(|(key, value)| {
                key == "id"
                    && crate::window_labels::call_label_for(value).as_deref() == Some(&label)
            })
            .map(|(_, id)| id.into_owned())
    });
    let snapshot = || match (state.host.current(), from) {
        (Some(host), None) => standing_for(&host, &label),
        (Some(host), Some(from)) => resume_window(&host, &label, from, call_id.as_deref()),
        (None, None) => Vec::new(),
        (None, Some(_)) => vec![OutboundEnvelope::invalid_session()],
    };
    state
        .event_router
        .register(label.clone(), channel, snapshot);
    Ok(())
}
