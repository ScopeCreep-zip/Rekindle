use tauri::ipc::Channel;

use super::{Audience, OutboundEnvelope, WebviewRouter};
use crate::window_labels::WindowKind;

fn channel() -> Channel<OutboundEnvelope> {
    Channel::new(|_| Ok(()))
}

#[test]
fn latest_register_wins_and_destroy_removes() {
    let router = WebviewRouter::default();
    router.register("chat-1".into(), channel(), Vec::new);
    router.register("chat-1".into(), channel(), Vec::new);
    router.register("buddy-list".into(), channel(), Vec::new);
    assert_eq!(
        router.labels(),
        vec!["buddy-list".to_owned(), "chat-1".to_owned()]
    );
    router.remove("chat-1");
    assert_eq!(router.labels(), vec!["buddy-list".to_owned()]);
}

#[test]
fn audience_matches_labels_and_kinds() {
    let audience =
        Audience::labels(["chat-0123456789abcdef".to_owned()]).with_kinds(&[WindowKind::Community]);
    assert!(audience.includes("chat-0123456789abcdef"));
    assert!(!audience.includes("chat-fedcba9876543210"));
    assert!(audience.includes("community-browser"));
    assert!(!audience.includes("login"));
    assert!(Audience::post_auth().includes("settings"));
    assert!(!Audience::post_auth().includes("login"));
}

#[test]
fn a_resolved_backend_review_cannot_follow_the_new_windows_empty_snapshot() {
    use std::cell::Cell;
    use std::sync::Arc;

    use parking_lot::Mutex;
    use tauri::ipc::InvokeResponseBody;

    let router = WebviewRouter::default();
    let still_held = Cell::new(true);
    let queued = OutboundEnvelope {
        cursor: None,
        channel: "intent-event",
        payload: serde_json::json!({"intentPending": {"holdId": "queued"}}),
        standing: false,
    };
    still_held.set(false);

    let seen = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&seen);
    let channel = Channel::new(move |body| {
        let InvokeResponseBody::Json(json) = body else {
            panic!("event envelope is JSON");
        };
        capture.lock().push(json);
        Ok(())
    });
    router.register("buddy-list".into(), channel, || {
        assert!(
            router.subs.try_read().is_none(),
            "snapshot is under the dispatch lock"
        );
        assert!(!still_held.get());
        vec![OutboundEnvelope {
            cursor: None,
            channel: "intent-event",
            payload: serde_json::json!({"heldReviews": []}),
            standing: true,
        }]
    });
    router.deliver_with(
        &Audience::post_auth(),
        || {
            assert!(
                router.subs.try_write().is_none(),
                "delivery checks under the dispatch lock"
            );
            still_held.get().then(|| queued.clone())
        },
        |_| panic!("a rejected event cannot run its delivery observer"),
    );

    router.deliver_with(
        &Audience::post_auth(),
        || Some(queued),
        |label| {
            assert_eq!(label, "buddy-list");
            assert_eq!(seen.lock().len(), 1, "observe before sending");
        },
    );

    let received = seen.lock();
    assert_eq!(received.len(), 2);
    let envelope: serde_json::Value = serde_json::from_str(&received[0]).unwrap();
    assert_eq!(envelope["payload"], serde_json::json!({"heldReviews": []}));
    let envelope: serde_json::Value = serde_json::from_str(&received[1]).unwrap();
    assert_eq!(envelope["payload"]["intentPending"]["holdId"], "queued");
}

#[cfg(feature = "webdriver-test")]
#[test]
fn native_ring_counts_follow_dedicated_windows_and_replay() {
    let router = WebviewRouter::default();
    let call = "call";
    let group_window = "chat-group";
    let call_window = "call-window";
    let notice = |leg| OutboundEnvelope {
        cursor: None,
        channel: "chat-event",
        payload: serde_json::json!({
            "call": { "groupRingConfirmed": { "callId": call, "legOrdinal": leg } },
        }),
        standing: false,
    };
    for label in [group_window, call_window] {
        router.register(label.into(), channel(), Vec::new);
    }
    router.deliver(
        notice(0),
        &Audience::labels([group_window.to_owned(), call_window.to_owned()]),
    );
    router.register(group_window.into(), channel(), || {
        vec![notice(0), notice(1)]
    });
    assert!(router.deliver_to(notice(1), call_window));
    router.remove(call_window);

    let counts = |label: &str| {
        serde_json::to_value(router.ring_events.counts(label.into(), call.into())).unwrap()
    };
    assert_eq!(
        counts(group_window)["confirmed"],
        serde_json::json!([0, 0, 1])
    );
    assert_eq!(counts(call_window)["confirmed"], serde_json::json!([0, 1]));
}
