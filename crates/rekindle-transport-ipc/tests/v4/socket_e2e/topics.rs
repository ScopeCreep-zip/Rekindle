//! Publish and subscribe over a real socket, at the public boundary.
//!
//! A subscriber is observed as an application observes it: what
//! `subscribe` returns and what its `Subscription` yields. A publisher is
//! observed by what `publish` says became of each event.

use rekindle_transport_ipc::v4::client::{Event, SubscribeError, Subscription};
use rekindle_transport_ipc::v4::router::ConnectionPhase;
use rekindle_transport_ipc::v4::topics::{Fanout, Published, Topic};
use rekindle_transport_ipc::v4::wire::failure::FailureCode;

use rekindle_transport_ipc::v4::wire::clearance::Clearance;

use super::harness::{
    connected_pair, connected_pair_with_config, eventually, phases, reached, IpcFixture, IpcFixtureConfig, LEVEL, TEST_TIMEOUT,
};

/// The client's subscription to `topics`, with no conditions.
async fn subscribed(f: &IpcFixture, topics: &[Topic]) -> Subscription {
    f.subscribe(topics, &[], TEST_TIMEOUT).await.expect("the listener registers the subscription")
}

/// The subscription's next event.
async fn next(subscription: &mut Subscription) -> Event {
    tokio::time::timeout(TEST_TIMEOUT, subscription.recv())
        .await
        .expect("an event arrives within the deadline")
        .expect("the session is live")
}

/// An event's sequence on its topic, and its payload.
fn sequence_and_payload(event: &Event) -> (u32, &[u8]) {
    (event.sequence, &event.payload[..])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn events_reach_the_subscription_that_asked_for_their_topic_in_order() {
    let f = connected_pair().await;
    let (door, window) = (Topic::named("door"), Topic::named("window"));

    assert_eq!(f.topics.publish(&door, LEVEL,b"nobody listens").expect("published"), Fanout::default(), "no session asked");

    let mut doors = subscribed(&f, std::slice::from_ref(&door)).await;
    assert_eq!(doors.topics(), [*door.hash()]);

    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout { sent: 1, missed: 0 });
    assert_eq!(f.topics.publish(&window, LEVEL,b"open").expect("published"), Fanout::default(), "a topic nobody asked for");
    assert_eq!(f.topics.publish(&door, LEVEL,b"shut").expect("published"), Fanout { sent: 1, missed: 0 });

    let (first, second) = (next(&mut doors).await, next(&mut doors).await);
    assert_eq!(sequence_and_payload(&first), (0, &b"open"[..]));
    assert_eq!(sequence_and_payload(&second), (1, &b"shut"[..]));
    assert_eq!((first.topic, first.missed, second.missed), (*door.hash(), 0, 0));
}

/// One event goes to a session once, and to every subscription of the
/// session that asked for its topic.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_subscriptions_to_one_topic_each_receive_its_events() {
    let f = connected_pair().await;
    let door = Topic::named("door");
    let mut first = subscribed(&f, std::slice::from_ref(&door)).await;
    let mut second = subscribed(&f, std::slice::from_ref(&door)).await;

    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout { sent: 1, missed: 0 }, "one session, one event sent");
    assert_eq!(sequence_and_payload(&next(&mut first).await), (0, &b"open"[..]));
    assert_eq!(sequence_and_payload(&next(&mut second).await), (0, &b"open"[..]));
}

/// A subscription beyond what the publisher registers is refused by name,
/// with the reason, and the session and its other subscriptions go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_beyond_the_quota_is_refused_and_the_session_goes_on() {
    let config = IpcFixtureConfig { max_subscriptions: Some(1), ..IpcFixtureConfig::for_test() };
    let f = connected_pair_with_config(config).await;
    let (door, window) = (Topic::named("door"), Topic::named("window"));
    let mut doors = subscribed(&f, std::slice::from_ref(&door)).await;

    let refused = f.subscribe(std::slice::from_ref(&window), &[], TEST_TIMEOUT).await;
    assert!(matches!(refused, Err(SubscribeError::Refused(FailureCode::SubscriptionQuotaExhausted))), "{refused:?}");

    f.send_request(b"alive", TEST_TIMEOUT).await.expect("the session carries on");
    assert_eq!(f.topics.publish(&window, LEVEL,b"open").expect("published"), Fanout::default(), "nothing was registered for it");
    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout { sent: 1, missed: 0 });
    assert_eq!(sequence_and_payload(&next(&mut doors).await), (0, &b"open"[..]));

    // A subscription ended makes room for another.
    doors.unsubscribe(TEST_TIMEOUT).await.expect("the listener answers");
    let _windows = subscribed(&f, std::slice::from_ref(&window)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_ended_is_published_to_no_longer() {
    let f = connected_pair().await;
    let door = Topic::named("door");
    let doors = subscribed(&f, std::slice::from_ref(&door)).await;
    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout { sent: 1, missed: 0 });

    doors.unsubscribe(TEST_TIMEOUT).await.expect("the listener answers");
    assert_eq!(f.topics.publish(&door, LEVEL,b"shut").expect("published"), Fanout::default());
}

/// A subscription let go without a word is ended at the publisher too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_dropped_is_published_to_no_longer() {
    let f = connected_pair().await;
    let (door, window) = (Topic::named("door"), Topic::named("window"));
    drop(subscribed(&f, std::slice::from_ref(&door)).await);

    // The listener answers this one after it has taken the dropped
    // subscription's UNSUBSCRIBE, which was sent before it.
    let _windows = subscribed(&f, std::slice::from_ref(&window)).await;
    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout::default());
}

/// A subscription let go as its session closes: the listener's answer to
/// its UNSUBSCRIBE reaches a dialler that has already said GOODBYE. The
/// dialler takes the answer to what it sent before its GOODBYE, so neither
/// end refuses a frame of the other's, and the session closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_dropped_as_its_session_closes_has_no_frame_refused() {
    let mut f = connected_pair().await;
    let door = Topic::named("door");
    let doors = subscribed(&f, std::slice::from_ref(&door)).await;
    let client = f.take_client();

    drop(doors);
    client.shutdown().await;

    assert!(reached(&f.router, ConnectionPhase::Closed).await, "{:?}", phases(&f.router));
    assert_eq!(f.counters.snapshot().frames_refused, 0, "both ends count into the one set");
    assert_eq!(f.topics.publish(&door, LEVEL, b"open").expect("published"), Fanout::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_topic_left_is_published_no_longer_and_the_others_still_are() {
    let f = connected_pair().await;
    let (door, window) = (Topic::named("door"), Topic::named("window"));
    let mut both = subscribed(&f, &[door.clone(), window.clone()]).await;

    both.leave(std::slice::from_ref(&door), TEST_TIMEOUT).await.expect("the listener answers");
    assert_eq!(both.topics(), [*window.hash()]);
    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout::default());
    assert_eq!(f.topics.publish(&window, LEVEL,b"open").expect("published"), Fanout { sent: 1, missed: 0 });
    let event = next(&mut both).await;
    assert_eq!((event.topic, sequence_and_payload(&event)), (*window.hash(), (0, &b"open"[..])));

    // Its last topic left, the subscription is ended at the publisher.
    both.leave(std::slice::from_ref(&window), TEST_TIMEOUT).await.expect("the listener answers");
    assert_eq!(f.topics.publish(&window, LEVEL,b"shut").expect("published"), Fanout::default());
}

/// The mechanism runs either way: the listener subscribes to the
/// dialler's topics through its connection handle, and hears the answer
/// and the events through its router.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listener_subscribes_to_the_diallers_events() {
    let f = connected_pair().await;
    let door = Topic::named("door");
    let handle = f.conn_handle.lock().clone().expect("the server holds the connection");
    let id = uuid::Uuid::now_v7();

    assert_eq!(f.publish(&door, b"nobody listens").expect("published"), Published::NoInterest);

    handle.subscribe(id, std::slice::from_ref(&door), &[]).expect("queued");
    eventually("the dialler registers the subscription", || !f.router.subscribed.lock().is_empty()).await;
    assert_eq!(*f.router.subscribed.lock(), [(id, vec![*door.hash()])]);

    assert_eq!(f.publish(&door, b"open").expect("published"), Published::Sent);
    eventually("the listener's application is given the event", || !f.router.publishes.lock().is_empty()).await;
    {
        let published = f.router.publishes.lock();
        assert_eq!((published[0].topic_hash, published[0].event_seq, &published[0].payload[..]), (*door.hash(), 0, &b"open"[..]));
    }

    handle.unsubscribe(id, &[]).expect("queued");
    eventually("the dialler answers the unsubscribe", || !f.router.unsubscribed.lock().is_empty()).await;
    assert_eq!(f.publish(&door, b"shut").expect("published"), Published::NoInterest);
}

/// A session's subscriptions end with it: the handle yields what it held,
/// then its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_ends_with_its_session() {
    let f = connected_pair().await;
    let door = Topic::named("door");
    let mut doors = subscribed(&f, std::slice::from_ref(&door)).await;
    assert_eq!(f.topics.publish(&door, LEVEL,b"open").expect("published"), Fanout { sent: 1, missed: 0 });
    assert_eq!(sequence_and_payload(&next(&mut doors).await), (0, &b"open"[..]));

    f.cancel.cancel();
    let ended = tokio::time::timeout(TEST_TIMEOUT, doors.recv()).await.expect("the subscription ends with the session");
    assert_eq!(ended, None);
    let after = f.subscribe(std::slice::from_ref(&door), &[], TEST_TIMEOUT).await;
    assert!(matches!(after, Err(SubscribeError::SessionEnded(Some(_)))), "{after:?}");
}

/// Subscribing to a topic does not entitle a peer to what is published on
/// it above the clearance its session agreed: the event is withheld from
/// it, it is not told there was one, and what is published at its level
/// reaches it with nothing counted missed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_published_above_a_sessions_clearance_does_not_reach_its_subscriber() {
    let f = connected_pair().await;
    let door = Topic::named("door");
    let mut doors = subscribed(&f, std::slice::from_ref(&door)).await;
    assert_eq!(f.agreed_clearance(), LEVEL);

    assert_eq!(f.topics.publish(&door, Clearance::Secret, b"sealed").expect("published"), Fanout::default(), "withheld");
    assert_eq!(f.topics.publish(&door, LEVEL, b"open").expect("published"), Fanout { sent: 1, missed: 0 });
    let event = next(&mut doors).await;
    assert_eq!((sequence_and_payload(&event), event.missed), ((0, &b"open"[..]), 0));
}

/// An event's level reaches the application of a listener it is
/// published to, which is what it carries the event on at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_listeners_application_is_given_the_level_an_event_was_published_at() {
    let f = connected_pair().await;
    let door = Topic::named("door");
    f.listener().subscribe(uuid::Uuid::now_v7(), std::slice::from_ref(&door), &[]).expect("queued");
    eventually("the dialler registers the subscription", || !f.router.subscribed.lock().is_empty()).await;

    assert_eq!(f.publish(&door, b"open").expect("published"), Published::Sent);
    eventually("the listener's application is given the event", || !f.router.publishes.lock().is_empty()).await;
    assert_eq!(f.router.publishes.lock()[0].sender_clearance, LEVEL);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_names_at_least_one_topic() {
    let f = connected_pair().await;
    let none = f.subscribe(&[], &[], TEST_TIMEOUT).await;
    assert!(matches!(none, Err(SubscribeError::NoTopic)), "{none:?}");
}
