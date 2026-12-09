//! Apply the Host's review presentation policy to native windows.

use std::sync::Arc;

use rekindle_calls::signaling::deps::ring_is_incoming;
use rekindle_node::host::review_focus::{ReviewFocus, Update};
use rekindle_types::subscription_events::SubscriptionEvent;
use tauri::{AppHandle, Manager, WindowEvent};

use super::reveal::reveal_when;
use crate::state::{AppState, SharedState};
use crate::window_labels::BUDDY_LIST;

pub(crate) fn follow(app: &AppHandle, state: &SharedState, update: Update) {
    on_main(app, state, move |app, state| match update {
        Update::RaiseBuddyList { hold_id, intent_id } => {
            raise(app, state, move |state| {
                state
                    .host
                    .current()
                    .is_some_and(|host| host.holds_review(hold_id, intent_id))
            });
        }
        Update::Reconcile => restore(app, state),
    });
}

/// The call signaling engine asks for attention after registering an incoming ring.
pub(crate) fn ring(app: &AppHandle, state: &SharedState, call_id: String, expires_at_ms: u64) {
    state
        .review_focus
        .lock()
        .ring(call_id.clone(), expires_at_ms);
    let remaining = expires_at_ms.saturating_sub(rekindle_utils::timestamp_ms());
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(remaining);
    let (handle, shared) = (app.clone(), Arc::clone(state));
    crate::state_helpers::spawn_in_login_with_token(
        state,
        "ring focus expiry",
        move |stop| async move {
            let wait = tokio::time::sleep_until(deadline);
            if stop.run_until_cancelled(wait).await.is_some() {
                follow(&handle, &shared, Update::Reconcile);
            }
        },
    );
    on_main(app, state, move |app, state| {
        raise(app, state, move |state| {
            state
                .review_focus
                .lock()
                .ring_pending(&call_id, rekindle_utils::timestamp_ms(), |id| {
                    incoming(state, id)
                })
        });
    });
}

fn incoming(state: &AppState, call_id: &str) -> bool {
    ring_is_incoming(
        state.active_calls.get(call_id).map(|call| call.status),
        state
            .group_calls
            .lock()
            .get(call_id)
            .map(|call| call.status),
    )
}

fn on_main(
    app: &AppHandle,
    state: &SharedState,
    run: impl FnOnce(&AppHandle, &SharedState) + Send + 'static,
) {
    let handle = app.clone();
    let state = Arc::clone(state);
    if let Err(error) = app.run_on_main_thread(move || run(&handle, &state)) {
        tracing::debug!(%error, "review focus dispatch failed");
    }
}

fn raise(
    app: &AppHandle,
    state: &SharedState,
    waiting: impl Fn(&AppState) -> bool + Send + 'static,
) {
    let Some(buddy) = app.get_webview_window(BUDDY_LIST) else {
        return;
    };
    if !waiting(state) {
        return;
    }
    let state = Arc::clone(state);
    let app = app.clone();
    let attention = buddy.clone();
    reveal_when(&buddy, move || {
        if !waiting(&state) {
            return false;
        }
        let displaced = app
            .webview_windows()
            .into_iter()
            .find_map(|(label, window)| {
                (label != BUDDY_LIST && window.is_focused().unwrap_or(false)).then_some(label)
            });
        state.review_focus.lock().raised(displaced);
        if let Err(error) =
            attention.request_user_attention(Some(tauri::UserAttentionType::Critical))
        {
            tracing::trace!(%error, "review attention request failed");
        }
        true
    });
}

fn review_waiting(state: &AppState) -> bool {
    let now = rekindle_utils::timestamp_ms();
    let ringing = state
        .review_focus
        .lock()
        .rings_waiting(now, |id| incoming(state, id));
    ringing || state.host.current().is_some_and(|host| {
        matches!(host.held_reviews(), SubscriptionEvent::HeldReviews(held) if !held.is_empty())
    })
}

fn restore(app: &AppHandle, state: &SharedState) {
    let Some(label) = state
        .review_focus
        .lock()
        .return_target(false)
        .map(str::to_owned)
    else {
        return;
    };
    if review_waiting(state) {
        return;
    }
    let Some(window) = app.get_webview_window(&label) else {
        state.review_focus.lock().closed(&label);
        return;
    };
    let state = Arc::clone(state);
    let buddy = app.get_webview_window(BUDDY_LIST);
    reveal_when(&window, move || {
        let waiting = review_waiting(&state);
        let buddy_focused = buddy
            .as_ref()
            .is_some_and(|window| window.is_focused().unwrap_or(false));
        finish_return(
            &mut state.review_focus.lock(),
            &label,
            waiting,
            buddy_focused,
        )
    });
}

pub(crate) fn window_event(window: &tauri::Window, event: &WindowEvent) {
    if matches!(
        event,
        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
    ) {
        if let Some(state) = window.app_handle().try_state::<SharedState>() {
            state.review_focus.lock().closed(window.label());
        }
    }
}

fn finish_return(focus: &mut ReviewFocus, label: &str, waiting: bool, buddy_focused: bool) -> bool {
    if !buddy_focused {
        focus.closed(label);
        return false;
    }
    focus.returning_to(label, waiting)
}

#[cfg(test)]
#[test]
fn queued_return_does_not_retake_focus_after_buddy_loses_it() {
    let mut focus = ReviewFocus::default();
    focus.raised(Some("chat".into()));
    assert!(!finish_return(&mut focus, "chat", false, false));
    assert_eq!(focus.return_target(false), None);

    focus.raised(Some("chat".into()));
    assert!(finish_return(&mut focus, "chat", false, true));
}
