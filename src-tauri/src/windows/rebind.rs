//! Windows bound to a friend's key follow their identity rotation (plan
//! audit R-5): on `FriendEvent::KeyChanged` the chat and profile windows
//! opened for the old key are closed and opened again for the new one, so
//! their label, route and event audience name the key the Host now uses.

use rekindle_types::key_format;
use rekindle_types::subscription_events::{CallEvent, FriendEvent, SubscriptionEvent, SystemEvent};
use tauri::{AppHandle, Manager};

use super::OpenMode;
use crate::state::SharedState;
use crate::window_labels as labels;

/// Rebind `old`'s chat and profile windows to `new`. Off the event loop:
/// a reopened window resolves its title from the database.
fn peer_key_changed(app: &AppHandle, state: &SharedState, old: &str, new: &str) {
    let (Ok(old), Ok(new)) = (
        key_format::public_key_hex(old),
        key_format::public_key_hex(new),
    ) else {
        tracing::warn!("key change names a malformed key; no window rebound");
        return;
    };
    let close = |label: String| {
        app.get_webview_window(&label)
            .map(|window| {
                if let Err(e) = window.close() {
                    tracing::warn!(error = %e, label, "closing a window for a rotated key failed");
                }
            })
            .is_some()
    };
    let chat = close(labels::chat_label(&old));
    let profile = close(labels::profile_label(&old));
    if !chat && !profile {
        return;
    }
    let scope = crate::state_helpers::login_scope_or_closed(state);
    let (app, state) = (app.clone(), state.clone());
    scope.spawn_or_drop("rebind rotated key's windows", async move {
        let Ok(db) = state.db.current() else {
            return;
        };
        let peer = new.as_str().to_owned();
        if chat {
            let target = super::ChatTarget::Peer(peer.clone());
            if let Err(e) =
                super::open_chat_window(&app, &state, &db, &target, OpenMode::Background).await
            {
                tracing::warn!(error = %e, "reopening the chat for a rotated key failed");
            }
        }
        if profile {
            if let Err(e) =
                super::open_profile_window(&app, &state, &db, &peer, OpenMode::Background).await
            {
                tracing::warn!(error = %e, "reopening the profile for a rotated key failed");
            }
        }
    });
}

/// The shell's own reactions to a Host event, before it reaches the
/// windows: a review the backend began is answered on the buddy list, so
/// it is brought forward (never recreated, which would drop the review);
/// a friend's rotated identity rebinds their windows (plan audit R-5); a
/// skin change delivers validated content to framed windows (ADR 0024) and
/// re-places or closes the open pack popups (plan SK2-A5).
pub fn follow_event(app: &AppHandle, state: &SharedState, event: &SubscriptionEvent) {
    retire_ended_call(event, |call| super::retire_call_window(app, call));
    match event {
        SubscriptionEvent::IntentPending { .. } => super::surface_buddy_list(app),
        SubscriptionEvent::Call(CallEvent::Incoming {
            group_id: Some(_), ..
        }) => {
            super::surface_buddy_list(app);
        }
        SubscriptionEvent::Call(CallEvent::GroupStarted {
            call_id,
            group_id: Some(_),
            ..
        }) => {
            if super::open_call_window(app, call_id, OpenMode::Background).is_err() {
                tracing::debug!(
                    operation = "call window",
                    outcome = "open failed",
                    "group ring"
                );
            }
        }
        SubscriptionEvent::Friend(FriendEvent::KeyChanged { peer_key, new_key }) => {
            peer_key_changed(app, state, peer_key, new_key);
        }
        SubscriptionEvent::System(SystemEvent::SkinChanged { skin }) => {
            super::shape::refresh(app, Some(skin.clone()));
            super::popup::skin_changed(app, state, &skin.shells);
        }
        _ => {}
    }
}

fn retire_ended_call(event: &SubscriptionEvent, retire: impl FnOnce(&str)) {
    if let SubscriptionEvent::Call(CallEvent::Ended { call_id, .. }) = event {
        retire(call_id);
    }
}

#[cfg(test)]
#[path = "rebind_tests.rs"]
mod tests;
