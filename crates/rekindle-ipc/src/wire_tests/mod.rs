//! Coverage for the cleartext frame codec used inside Noise.

use std::collections::{BTreeMap, HashSet};

use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::{HistoryCursor, HistoryPlace};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::intent::{IntentId, IntentKind, Reversibility, UndoOffer};
use rekindle_types::subscription_events::{
    Cursor, EventCategory, Sequenced, StopReason, StreamFrame, SubscriptionEvent,
};
use rekindle_types::video::{Codec, MediaFrame};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::framing::{decode_frame, encode_frame};
use crate::message::{Message, MessageContext, SecurityLevel};
use crate::protocol::{BusPayload, IpcResponse};

/// One sample of each variant of an enum of domains: a row that names a
/// domain's samples expands to one per request, and any other is a request
/// of its own. Each row is an arm of an exhaustive match too.
macro_rules! samples {
    ($name:ident { $($(#[$attr:meta])* $variant:ident $( { $($field:ident: $value:expr),* $(,)? } )? $(=> $nested:ident)?),* $(,)? }) => {{
        let variant_name = |sample: &$name| match sample {
            $($(#[$attr])* $name::$variant $( { $($field: _,)* } )? $( (samples!(@ignore $nested)) )? => stringify!($variant),)*
        };
        let rows = [
            $($(#[$attr])* samples!(@row $name::$variant $( { $($field: $value),* } )? $(=> $nested)?),)*
        ];
        let count = rows.len();
        let values: Vec<_> = rows.into_iter().flatten().collect();
        let seen: std::collections::HashSet<_> = values.iter().map(variant_name).collect();
        assert_eq!(seen.len(), count, "one row per {} variant", stringify!($name));
        values
    }};
    (@ignore $nested:ident) => { _ };
    (@row $name:ident::$variant:ident => $nested:ident) => {
        $nested().into_iter().map($name::$variant).collect::<Vec<_>>()
    };
    (@row $value:expr) => {
        vec![$value]
    };
}

/// One sample of each request of a domain, each a type of the module named:
/// `requests!(PinRequest in community::pins { ChannelPins { … }, … })`. A
/// request with no row fails, as one with two does.
macro_rules! requests {
    ($domain:ident in $($module:ident)::+ {
        $($request:ident $( { $($field:ident: $value:expr),* $(,)? } )?),* $(,)?
    }) => {{
        use crate::protocol::$($module)::+::*;
        let rows: Vec<crate::protocol::$domain> =
            vec![$($request $( { $($field: $value),* } )? .into()),*];
        crate::wire_tests::typed::one_of_each(
            rows,
            crate::protocol::$domain::NAMES,
            crate::protocol::$domain::name,
        )
    }};
}

mod community;
mod own;
mod requests;
mod typed;

fn history_cursor() -> HistoryCursor {
    let epoch = Epoch::restored(11);
    HistoryCursor {
        epoch,
        place: HistoryPlace {
            time: HybridTime {
                wall_ms: 7,
                tick: 2,
            },
            author: "author".into(),
            stream_place: Some(StreamPlace { epoch, seq: 5 }),
            row: 9,
        },
    }
}

fn event_cursor() -> Cursor {
    Cursor {
        epoch: Epoch::restored(11),
        seq: 42,
    }
}

fn round_trip(name: &str, payload: BusPayload, correlated: bool) -> BusPayload {
    let family = match &payload {
        BusPayload::Request(_) => "request",
        BusPayload::Response(_) => "response",
        BusPayload::Event(_) => "event",
        BusPayload::Media(_) => "media",
    };
    let expected = serde_json::to_value(&payload).expect("JSON sample");
    let mut frame = Message::new(
        &MessageContext::new(Uuid::nil()),
        payload,
        SecurityLevel::Authenticated,
    );
    if correlated {
        frame = frame.with_correlation(Uuid::from_u128(1));
    }
    let bytes = encode_frame(&frame).unwrap_or_else(|e| panic!("{family} {name}: {e}"));
    let decoded: Message<BusPayload> =
        decode_frame(&bytes).unwrap_or_else(|e| panic!("{family} {name}: {e}"));
    assert_eq!(decoded.msg_id, frame.msg_id, "{name}");
    assert_eq!(decoded.correlation_id, frame.correlation_id, "{name}");
    assert_eq!(
        serde_json::to_value(&decoded.payload).unwrap(),
        expected,
        "{name}"
    );
    assert_eq!(encode_frame(&decoded).unwrap(), bytes, "{name}");
    decoded.payload
}

#[test]
fn every_request_crosses_the_bus() {
    for request in requests::request_samples() {
        let name = request.name();
        round_trip(name, BusPayload::Request(Box::new(request)), false);
    }
}

fn golden_events() -> BTreeMap<String, Value> {
    serde_json::from_str(include_str!(
        "../../../rekindle-types/tests/golden/subscription_events.json"
    ))
    .expect("subscription event goldens")
}

#[test]
fn every_golden_event_crosses_the_bus() {
    let cursor = event_cursor();
    let mut categories = HashSet::new();
    for (name, json) in golden_events() {
        // The golden corpus also pins JSON for standalone intent vocabulary.
        if name.starts_with("intent.") {
            continue;
        }
        let event: SubscriptionEvent =
            serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        categories.insert(event.category());
        let decoded = round_trip(
            &name,
            BusPayload::Event(StreamFrame::Event(Box::new(Sequenced { cursor, event }))),
            false,
        );
        let BusPayload::Event(StreamFrame::Event(event)) = decoded else {
            panic!("{name}: expected a journaled event");
        };
        assert_eq!(serde_json::to_value(event.event).unwrap(), json, "{name}");
    }
    assert_eq!(categories, EventCategory::ALL.into_iter().collect());
}

#[test]
fn skin_reflow_presentation_crosses_the_bus() {
    let mut skin = golden_events().remove("system.skinChanged").unwrap();
    skin["system"]["skinChanged"]["skin"]["shells"] = json!([{
        "window": "main",
        "root": [{ "id": "Title", "role": { "kind": "viewTitle", "key": "friends" } }],
        "reflow": {
            "nodes": [{ "id": "Title", "section": "tabs", "show": "text", "label": "Friends" }],
            "tight": false
        },
        "menus": { "menus": [] },
        "minWidth": 320,
        "minHeight": 500,
        "floorWidth": 320,
        "floorHeight": 500,
        "images": []
    }]);
    let event: SubscriptionEvent = serde_json::from_value(skin.clone()).unwrap();
    let cursor = event_cursor();
    let decoded = round_trip(
        "skin with a compact layout",
        BusPayload::Event(StreamFrame::Event(Box::new(Sequenced { cursor, event }))),
        false,
    );
    let BusPayload::Event(StreamFrame::Event(event)) = decoded else {
        panic!("expected a journaled skin change");
    };
    assert_eq!(serde_json::to_value(event.event).unwrap(), skin);
}

#[test]
fn stream_control_frames_cross_the_bus() {
    let frame_name = |frame: &StreamFrame| match frame {
        StreamFrame::Event(_) => "event",
        StreamFrame::Resumed(_) => "resumed",
        StreamFrame::InvalidSession => "invalid session",
        StreamFrame::HostStopping { .. } => "host stopping",
    };
    for frame in [
        StreamFrame::Resumed(event_cursor()),
        StreamFrame::InvalidSession,
        StreamFrame::HostStopping {
            reason: StopReason::DataWiped,
        },
    ] {
        round_trip(frame_name(&frame), BusPayload::Event(frame), false);
    }
}

#[test]
fn every_response_crosses_the_bus() {
    let response_name = |response: &IpcResponse| match response {
        IpcResponse::Ok { .. } => "ok",
        IpcResponse::IntentRequired(_) => "intent required",
        IpcResponse::Error { .. } => "error",
    };
    let pending = golden_events()
        .remove("intentPending.intentPending")
        .unwrap();
    let SubscriptionEvent::IntentPending { review, .. } = serde_json::from_value(pending).unwrap()
    else {
        panic!("expected the intent review golden");
    };
    for response in [
        IpcResponse::Ok {
            data: json!({"nested": [true, null, {"message": "ok"}]}),
            reversibility: Some(Reversibility::ReversibleByInverse(
                IntentKind::JoinCommunity,
            )),
            undo: Some(UndoOffer {
                id: IntentId::v7(1_000, [7; 10]),
                inverse: IntentKind::JoinCommunity,
                expires_at_ms: 100,
            }),
        },
        IpcResponse::IntentRequired(review),
        IpcResponse::error_with_remediation(403, "unlock required", "unlock"),
        IpcResponse::ok(&rekindle_types::dto::group_ring::GroupRingStatus {
            call_id: "03".repeat(16),
            group_id: "01".repeat(16),
            kind: "audio".into(),
            expires_at_ms: 32_000,
            legs: vec![rekindle_types::dto::group_ring::GroupRingLeg {
                ordinal: 0,
                display_name: "Ada".into(),
                state: rekindle_types::dto::group_ring::GroupRingLegState::Confirmed,
            }],
        }),
    ] {
        let expected = serde_json::to_value(&response).unwrap();
        let bytes = serde_json::to_vec(&response).unwrap();
        let BusPayload::Response(decoded) =
            round_trip(response_name(&response), BusPayload::Response(bytes), true)
        else {
            panic!("expected a response");
        };
        let response: IpcResponse = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(serde_json::to_value(response).unwrap(), expected);
    }
}

#[test]
fn media_crosses_the_bus() {
    round_trip(
        "media",
        BusPayload::Media(MediaFrame {
            stream_id: "stream".into(),
            sequence: 7,
            keyframe: true,
            codec: Codec::Vp9,
            payload: vec![0, 1, 255],
            timestamp_ms: 100,
        }),
        false,
    );
}
