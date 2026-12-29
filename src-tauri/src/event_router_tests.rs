use tauri::ipc::Channel;

use super::{Audience, OutboundEnvelope, WebviewRouter, WindowFrame};
use crate::window_labels::WindowKind;

const NODE_NOW_MS: u64 = 1_700_000_000_000;

const RUN: u64 = 7;

struct Noon;

impl rekindle_utils::Clock for Noon {
    fn now_ms(&self) -> u64 {
        NODE_NOW_MS
    }
}

fn router() -> WebviewRouter {
    let router = WebviewRouter::default();
    router.begin_run(std::sync::Arc::new(rekindle_ipc::NodeClock::new(
        rekindle_types::epoch::Epoch::restored(RUN),
        std::sync::Arc::new(Noon),
    )));
    router
}

fn channel() -> Channel<WindowFrame> {
    Channel::new(|_| Ok(()))
}

#[test]
fn latest_register_wins_and_destroy_removes() {
    let router = router();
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

    let router = router();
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
    assert_eq!(
        envelope["now"]["wallMs"], NODE_NOW_MS,
        "a snapshot is stamped"
    );
    assert_eq!(envelope["now"]["epoch"], RUN, "in the epoch of this run");
    let envelope: serde_json::Value = serde_json::from_str(&received[1]).unwrap();
    assert_eq!(envelope["payload"]["intentPending"]["holdId"], "queued");
    assert_eq!(envelope["now"]["wallMs"], NODE_NOW_MS, "so is a live event");
    assert_eq!(envelope["now"]["epoch"], RUN);
}

#[cfg(feature = "webdriver-test")]
#[test]
fn native_ring_counts_follow_dedicated_windows_and_replay() {
    let router = router();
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

#[tokio::test]
async fn incoming_ring_requires_a_successful_send_to_an_eligible_window() {
    use rekindle_events::SessionJournal;
    use rekindle_types::epoch::Epoch;
    use rekindle_types::subscription_events::{CallEvent, StreamFrame, SubscriptionEvent};

    let journal = SessionJournal::starting(Epoch::restored(1));
    let mut stream = journal.connect_presenting(None);
    let router = router();
    let event = SubscriptionEvent::Call(CallEvent::Incoming {
        call_id: "ab".repeat(16),
        from: "cd".repeat(32),
        display_name: "Friend".into(),
        kind: "audio".into(),
        participants: Vec::new(),
        is_group: true,
        expires_at_ms: 42,
        group_id: Some("ef".repeat(16)),
    });

    for expected in [0, 0, 0, 1, 2] {
        let (reported, ()) = tokio::join!(journal.publish_to_live(event.clone()), async {
            let (StreamFrame::Event(sequenced), Some(receipt)) = stream.next().await.unwrap()
            else {
                panic!("the incoming ring has a delivery receipt");
            };
            receipt.deliver(|| {
                crate::event_dispatch::present_in_windows(
                    &router,
                    sequenced.event,
                    sequenced.cursor,
                )
            });
        });
        assert_eq!(reported, expected);
        match router.labels().len() {
            0 => router.register("settings".into(), channel(), Vec::new),
            1 => router.register(
                "buddy-list".into(),
                Channel::new(|_| {
                    Err(tauri::Error::Io(std::io::Error::from(
                        std::io::ErrorKind::BrokenPipe,
                    )))
                }),
                Vec::new,
            ),
            2 if expected == 0 => {
                router.register("buddy-list".into(), channel(), Vec::new);
            }
            2 => router.register("chat-0123456789abcdef".into(), channel(), Vec::new),
            _ => {}
        }
    }
}
