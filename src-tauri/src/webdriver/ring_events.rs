//! Native group ring channel sends, including sends during a reload.

use std::collections::HashMap;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::event_router::{OutboundEnvelope, WindowFrame};

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NativeRingCounts {
    incoming: usize,
    confirmed: Vec<u8>,
    not_reached: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct RingEvents(Mutex<HashMap<(String, String), NativeRingCounts>>);

enum RingEvent {
    Incoming,
    Confirmed(u8),
    NotReached(u8),
}

pub(crate) struct Delivery {
    call: String,
    event: RingEvent,
}

impl Delivery {
    pub(crate) fn from_envelope(envelope: &OutboundEnvelope) -> Option<Self> {
        if envelope.channel != "chat-event" {
            return None;
        }
        let call = envelope.payload.get("call")?;
        for (name, event) in [
            ("incoming", RingEvent::Incoming),
            ("groupRingConfirmed", RingEvent::Confirmed(0)),
            ("groupRingNotReached", RingEvent::NotReached(0)),
        ] {
            if let Some(payload) = call.get(name) {
                let ordinal = || u8::try_from(payload.get("legOrdinal")?.as_u64()?).ok();
                let event = match event {
                    RingEvent::Incoming => RingEvent::Incoming,
                    RingEvent::Confirmed(_) => RingEvent::Confirmed(ordinal()?),
                    RingEvent::NotReached(_) => RingEvent::NotReached(ordinal()?),
                };
                return Some(Self {
                    call: payload.get("callId")?.as_str()?.to_owned(),
                    event,
                });
            }
        }
        None
    }
}

impl RingEvents {
    /// Send `frame` to window `label` and count it when it is a ring
    /// event that was sent.
    pub(crate) fn deliver(
        &self,
        label: &str,
        channel: &tauri::ipc::Channel<WindowFrame>,
        frame: WindowFrame,
        replay: bool,
    ) -> bool {
        let delivery = Delivery::from_envelope(&frame.envelope);
        let sent = crate::event_router::WebviewRouter::send(label, channel, frame, replay);
        if let (true, Some(delivery)) = (sent, delivery) {
            self.record(label, delivery);
        }
        sent
    }

    fn record(&self, label: &str, delivery: Delivery) {
        let mut calls = self.0.lock();
        let counts = calls.entry((label.to_owned(), delivery.call)).or_default();
        match delivery.event {
            RingEvent::Incoming => counts.incoming += 1,
            RingEvent::Confirmed(leg) => counts.confirmed.push(leg),
            RingEvent::NotReached(leg) => counts.not_reached.push(leg),
        }
    }

    pub(crate) fn counts(&self, label: String, call: String) -> NativeRingCounts {
        let mut counts = self
            .0
            .lock()
            .get(&(label, call))
            .cloned()
            .unwrap_or_default();
        counts.confirmed.sort_unstable();
        counts.not_reached.sort_unstable();
        counts
    }
}

#[derive(Deserialize)]
pub(super) struct RingQuery {
    pub(super) label: String,
    pub(super) call: String,
}
