//! Per-window event delivery.
//!
//! Each webview opens one [`tauri::ipc::Channel`] with `subscribe_events`;
//! the router keeps it under the window's label and sends each event only
//! to the windows in its [`Audience`]. Tauri's global `listen` delivered
//! every event to every webview regardless of `emit_to` (a JS `listen`
//! registers `EventTarget::Any`), so a chat window received another
//! peer's messages and every window ran its own copy of the call UI.
//!
//! A page reload keeps the label but not the channel, and Tauri cannot
//! tell the old channel is dead, so the latest `register` for a label
//! wins. `WindowEvent::Destroyed` removes the entry.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use rekindle_ipc::{NodeClock, Timestamp};
use serde::Serialize;
use tauri::ipc::Channel;

use crate::window_labels::WindowKind;

/// What a webview receives: the frontend channel name its handlers listen
/// on, the event payload, and, for an event the host journaled, its cursor
/// (plan D3.2: the window keeps the last one, replays from it after a
/// reload, and skips an event it has already seen).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboundEnvelope {
    pub cursor: Option<rekindle_types::subscription_events::Cursor>,
    pub channel: &'static str,
    pub payload: serde_json::Value,
    /// Part of a standing snapshot (`crate::event_snapshot`), not a live
    /// or replayed event.
    pub standing: bool,
}

/// The channel of the stream's own frames: `{"invalidSession": null}` (the
/// window reloads) and `{"resumed": cursor}`.
pub const STREAM_CHANNEL: &str = "event-stream";

impl OutboundEnvelope {
    /// The window's cursor cannot be served: it reloads.
    #[must_use]
    pub fn invalid_session() -> Self {
        Self {
            cursor: None,
            channel: STREAM_CHANNEL,
            payload: serde_json::json!({ "invalidSession": null }),
            standing: false,
        }
    }

    /// The replay is complete up to `cursor`.
    #[must_use]
    pub fn resumed(cursor: rekindle_types::subscription_events::Cursor) -> Self {
        Self {
            cursor: Some(cursor),
            channel: STREAM_CHANNEL,
            payload: serde_json::json!({ "resumed": cursor }),
            standing: false,
        }
    }

    /// This envelope as part of a standing snapshot.
    #[must_use]
    pub fn into_standing(self) -> Self {
        Self {
            standing: true,
            ..self
        }
    }
}

/// An envelope as it is sent: with the node's time, which every date, age
/// and countdown the window shows is counted from. Only the router makes one.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowFrame {
    now: Timestamp,
    #[serde(flatten)]
    pub(crate) envelope: OutboundEnvelope,
}

/// The windows an event is for: specific labels, plus every open window
/// of the listed kinds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audience {
    labels: Vec<String>,
    kinds: Vec<WindowKind>,
}

impl Audience {
    #[must_use]
    pub fn labels(labels: impl IntoIterator<Item = String>) -> Self {
        Self {
            labels: labels.into_iter().collect(),
            kinds: Vec::new(),
        }
    }

    #[must_use]
    pub fn kinds(kinds: &[WindowKind]) -> Self {
        Self {
            labels: Vec::new(),
            kinds: kinds.to_vec(),
        }
    }

    /// Every window shown after login.
    #[must_use]
    pub fn post_auth() -> Self {
        Self::kinds(
            &WindowKind::ALL
                .into_iter()
                .filter(|k| *k != WindowKind::Login)
                .collect::<Vec<_>>(),
        )
    }

    #[must_use]
    pub fn with_labels(mut self, labels: impl IntoIterator<Item = String>) -> Self {
        self.labels.extend(labels);
        self
    }

    #[must_use]
    pub fn with_kinds(mut self, kinds: &[WindowKind]) -> Self {
        self.kinds.extend_from_slice(kinds);
        self
    }

    #[must_use]
    pub fn includes(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
            || WindowKind::of_label(label).is_some_and(|k| self.kinds.contains(&k))
    }
}

/// Send an envelope to one window ([`WebviewRouter::send`]); the webdriver
/// build also counts the ring events each window was sent.
macro_rules! deliver {
    ($router:expr, $label:expr, $channel:expr, $envelope:expr, $replay:expr) => {{
        let frame = WindowFrame {
            now: $router.now(),
            envelope: $envelope,
        };
        #[cfg(feature = "webdriver-test")]
        {
            $router
                .ring_events
                .deliver($label, $channel, frame, $replay)
        }
        #[cfg(not(feature = "webdriver-test"))]
        {
            WebviewRouter::send($label, $channel, frame, $replay)
        }
    }};
}

/// Live channels by window label.
#[derive(Default)]
pub struct WebviewRouter {
    /// The node's time in this run, set once its data root is claimed.
    clock: OnceLock<Arc<NodeClock>>,
    subs: parking_lot::RwLock<HashMap<String, Channel<WindowFrame>>>,
    #[cfg(feature = "webdriver-test")]
    pub(crate) ring_events: crate::webdriver::ring_events::RingEvents,
}

impl WebviewRouter {
    /// Stamp what is sent from `run`, the node's time in this run. Called once,
    /// before the first window opens.
    pub fn begin_run(&self, run: Arc<NodeClock>) {
        if self.clock.set(run).is_err() {
            tracing::error!("the run's clock was already set");
        }
    }

    /// The node's time, as stamped on a frame sent now.
    ///
    /// # Panics
    /// Before [`Self::begin_run`]. Only a window asks, and none is open then.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        self.clock
            .get()
            .expect("the data root is claimed before the first window opens")
            .now()
    }

    /// Register `channel` for `label`, replacing any earlier one. Send its
    /// snapshot before live delivery can reach the replacement channel.
    pub fn register(
        &self,
        label: String,
        channel: Channel<WindowFrame>,
        snapshot: impl FnOnce() -> Vec<OutboundEnvelope>,
    ) {
        let mut subs = self.subs.write();
        for envelope in snapshot() {
            deliver!(self, &label, &channel, envelope, true);
        }
        subs.insert(label, channel);
    }

    /// Forget a destroyed window.
    pub fn remove(&self, label: &str) {
        self.subs.write().remove(label);
    }

    /// Send `envelope` to every registered window.
    pub fn deliver_all(&self, envelope: &OutboundEnvelope) {
        for (label, channel) in self.subs.read().iter() {
            deliver!(self, label, channel, envelope.clone(), false);
        }
    }

    /// Send `envelope` to every registered window in `audience`.
    pub fn deliver(&self, envelope: OutboundEnvelope, audience: &Audience) {
        self.deliver_with(audience, || Some(envelope), |_| ());
    }

    /// Send a presentation to the registered channel for this window.
    pub fn deliver_to(&self, envelope: OutboundEnvelope, label: &str) -> bool {
        let subs = self.subs.read();
        subs.get(label)
            .is_some_and(|channel| deliver!(self, label, channel, envelope, false))
    }

    /// Prepare a live envelope under the lock that orders subscriber snapshots.
    /// The preparation may recheck a queued event or read fresh state. For each
    /// matching subscriber, run the observer before its callback can run.
    pub fn deliver_with(
        &self,
        audience: &Audience,
        prepare: impl FnOnce() -> Option<OutboundEnvelope>,
        mut before_send: impl FnMut(&str),
    ) -> usize {
        let subs = self.subs.read();
        let Some(envelope) = prepare() else {
            return 0;
        };
        let mut sent = 0;
        for (label, channel) in subs.iter() {
            if audience.includes(label) {
                before_send(label);
                sent += usize::from(deliver!(self, label, channel, envelope.clone(), false));
            }
        }
        sent
    }

    pub(crate) fn send(
        label: &str,
        channel: &Channel<WindowFrame>,
        frame: WindowFrame,
        replay: bool,
    ) -> bool {
        let call = frame.envelope.payload.get("call").is_some();
        match channel.send(frame) {
            Ok(()) => true,
            Err(error) => {
                if call {
                    let operation = if replay {
                        "call event replay"
                    } else {
                        "call event"
                    };
                    tracing::debug!(operation, outcome = "send failed");
                } else {
                    tracing::debug!(window = crate::windows::diagnostic_label(label), %error, replay, "event send failed");
                }
                false
            }
        }
    }

    #[cfg(test)]
    fn labels(&self) -> Vec<String> {
        let mut labels: Vec<_> = self.subs.read().keys().cloned().collect();
        labels.sort();
        labels
    }
}

#[cfg(test)]
#[path = "event_router_tests.rs"]
mod tests;
