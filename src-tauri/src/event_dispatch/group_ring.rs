//! Routing for caller-local ring outcomes.

use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};
use tauri::{AppHandle, Manager};

use super::WebviewEvent;
use crate::{event_router::Audience, window_labels};

pub(super) fn live(app: &AppHandle, event: &WebviewEvent) -> Option<Audience> {
    let (call, group) = scope(event)?;
    let group_window = window_labels::conversation_label(group);
    let call_window = window_labels::call_label_for(call).filter(|label| {
        app.get_webview_window(label)
            .and_then(|window| window.url().ok())
            .is_some_and(|url| {
                url.query_pairs()
                    .any(|(key, value)| key == "id" && value == call)
            })
    });
    Some(Audience::labels(
        group_window.into_iter().chain(call_window),
    ))
}

pub(crate) fn scope(event: &WebviewEvent) -> Option<(&str, &str)> {
    match event {
        WebviewEvent::Subscription(SubscriptionEvent::Call(
            CallEvent::GroupRingConfirmed {
                call_id, group_id, ..
            }
            | CallEvent::GroupRingWithdrawn {
                call_id, group_id, ..
            }
            | CallEvent::GroupRingNotReached {
                call_id, group_id, ..
            },
        )) => Some((call_id, group_id)),
        _ => None,
    }
}
