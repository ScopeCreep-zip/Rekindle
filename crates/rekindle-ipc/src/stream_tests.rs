//! Each subscribed connection's stream from the host's journal, over a
//! real Noise bus (plan D3.2).

use std::sync::Arc;
use std::time::Duration;

use rekindle_events::SessionJournal;
use rekindle_types::epoch::Epoch;
use rekindle_types::subscription_events::{
    Cursor, NetworkEvent, StreamFrame, SubscriptionEvent, SubscriptionFilter,
};
use uuid::Uuid;

use super::message::SecurityLevel;
use super::noise_keys::generate_keypair;
use super::protocol::{AgentCapability, IpcRequest, IpcResponse};
use super::registry::ClearanceRegistry;
use super::server::BusServer;
use super::{AgentType, BusClient};

const WAIT: Duration = Duration::from_secs(5);

fn changed(key: &str) -> SubscriptionEvent {
    SubscriptionEvent::Network(NetworkEvent::ValueChanged {
        record_key: key.into(),
        changed_subkeys: vec![],
    })
}

struct Fixture {
    journal: Arc<SessionJournal>,
    client: BusClient,
    registry: Arc<tokio::sync::RwLock<ClearanceRegistry>>,
    _server: Arc<BusServer>,
    _dir: tempfile::TempDir,
}

/// A bus whose server reads `journal`, and a client registered at
/// `clearance`.
async fn fixture(journal: Arc<SessionJournal>, clearance: SecurityLevel) -> Fixture {
    let server_kp = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_kp.public().try_into().unwrap();
    let client_kp = generate_keypair().unwrap();
    let mut registry = ClearanceRegistry::new();
    registry.register(
        "tui".into(),
        client_kp.public().try_into().unwrap(),
        clearance,
        AgentType::System,
        vec![AgentCapability::EventsRead],
    );
    let registry = Arc::new(tokio::sync::RwLock::new(registry));
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("bus.sock");
    let server = Arc::new(
        BusServer::bind(
            &sock,
            server_kp.into_inner(),
            Arc::clone(&registry),
            super::NodeClock::of_test(),
        )
        .unwrap(),
    );
    server.start_event_delivery(Arc::clone(&journal));
    let accept = Arc::clone(&server);
    tokio::spawn(async move {
        let _ = accept.run().await;
    });
    let client = BusClient::connect(Uuid::now_v7(), &sock, &server_pub, client_kp.as_inner())
        .await
        .unwrap();
    Fixture {
        journal,
        client,
        registry,
        _server: server,
        _dir: dir,
    }
}

async fn subscribe(client: &BusClient, from: Option<Cursor>) -> IpcResponse {
    client
        .request(
            IpcRequest::Subscribe {
                filters: vec![SubscriptionFilter::all()],
                from,
            },
            SecurityLevel::Open,
            WAIT,
        )
        .await
        .unwrap()
}

fn seq(frame: &StreamFrame) -> Option<u64> {
    match frame {
        StreamFrame::Event(s) => Some(s.cursor.seq),
        _ => None,
    }
}

/// A client that comes back with its last cursor gets what it missed, in
/// order, then `Resumed`, then live events.
#[tokio::test]
async fn a_returning_client_resumes_from_its_cursor() {
    let journal = Arc::new(SessionJournal::starting(Epoch::restored(1)));
    let seen = journal.publish(changed("a"));
    journal.publish(changed("b"));
    journal.publish(changed("c"));
    let mut f = fixture(journal, SecurityLevel::Authenticated).await;
    let mut frames = f.client.take_event_receiver().unwrap();
    assert!(matches!(
        subscribe(&f.client, Some(seen)).await,
        IpcResponse::Ok { .. }
    ));
    f.journal.publish(changed("d"));
    let mut got = Vec::new();
    for _ in 0..4 {
        got.push(
            tokio::time::timeout(WAIT, frames.recv())
                .await
                .unwrap()
                .unwrap(),
        );
    }
    assert_eq!(seq(&got[0]), Some(2));
    assert_eq!(seq(&got[1]), Some(3));
    assert!(matches!(
        got[2],
        StreamFrame::Resumed(Cursor { seq: 3, .. })
    ));
    assert_eq!(seq(&got[3]), Some(4));
}

/// A cursor from another epoch cannot be served: `InvalidSession`.
#[tokio::test]
async fn a_stale_cursor_is_an_invalid_session() {
    let journal = Arc::new(SessionJournal::starting(Epoch::restored(1)));
    let stale = journal.publish(changed("a"));
    journal.begin(Epoch::restored(2));
    let mut f = fixture(journal, SecurityLevel::Authenticated).await;
    let mut frames = f.client.take_event_receiver().unwrap();
    assert!(matches!(
        subscribe(&f.client, Some(stale)).await,
        IpcResponse::Ok { .. }
    ));
    assert!(matches!(
        tokio::time::timeout(WAIT, frames.recv()).await.unwrap(),
        Some(StreamFrame::InvalidSession)
    ));
}

/// What a revoked automation waits for never comes, so its stream ends; a
/// person's client only hears nothing until the next unlock.
#[tokio::test]
async fn a_revoked_automation_is_told_and_a_locked_client_is_not() {
    for (clearance, told) in [(SecurityLevel::Agent, true), (SecurityLevel::Admin, false)] {
        let journal = Arc::new(SessionJournal::starting(Epoch::restored(1)));
        let mut f = fixture(journal, clearance).await;
        let mut frames = f.client.take_event_receiver().unwrap();
        assert!(matches!(
            subscribe(&f.client, None).await,
            IpcResponse::Ok { .. }
        ));
        f.journal.publish(changed("before"));
        let before = tokio::time::timeout(WAIT, frames.recv()).await.unwrap();
        assert!(matches!(before, Some(StreamFrame::Event(_))), "{before:?}");

        // Nothing else happens on this bus that could wake the stream.
        f.registry.write().await.revoke_by_name("tui");
        if told {
            let after = tokio::time::timeout(WAIT, frames.recv()).await.unwrap();
            assert!(
                matches!(after, Some(StreamFrame::InvalidSession)),
                "{after:?}"
            );
            f.journal.publish(changed("after"));
            let quiet = tokio::time::timeout(Duration::from_millis(200), frames.recv()).await;
            assert!(quiet.is_err(), "nothing follows it: {quiet:?}");
        } else {
            f.journal.publish(changed("after"));
            let quiet = tokio::time::timeout(Duration::from_millis(200), frames.recv()).await;
            assert!(quiet.is_err(), "{quiet:?}");
        }
    }
}

/// A client without `Authenticated` clearance cannot subscribe.
#[tokio::test]
async fn an_unauthenticated_client_cannot_subscribe() {
    let f = fixture(
        Arc::new(SessionJournal::starting(Epoch::restored(1))),
        SecurityLevel::Open,
    )
    .await;
    assert!(matches!(
        subscribe(&f.client, None).await,
        IpcResponse::Error { code: 403, .. }
    ));
}

/// A security alert the host raised standing before any client connected
/// (an unlock's memory-lock notice) is the first frame a client that
/// subscribes later with no cursor receives, then live events (plan E7.1).
#[tokio::test]
async fn a_standing_alert_raised_before_a_client_subscribed_reaches_it() {
    let journal = Arc::new(SessionJournal::starting(Epoch::restored(1)));
    journal.begin(Epoch::restored(2));
    let alert = journal.publish_standing(changed("alert"));
    journal.publish(changed("news"));
    let mut f = fixture(journal, SecurityLevel::Authenticated).await;
    let mut frames = f.client.take_event_receiver().unwrap();
    assert!(matches!(
        subscribe(&f.client, None).await,
        IpcResponse::Ok { .. }
    ));
    let live = f.journal.publish(changed("live"));
    let first = tokio::time::timeout(WAIT, frames.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(&first, StreamFrame::Event(s) if s.cursor == alert),
        "the standing alert first: {first:?}"
    );
    let next = tokio::time::timeout(WAIT, frames.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(seq(&next), Some(live.seq));
}

#[tokio::test]
async fn ring_publication_counts_only_clients_whose_subscription_accepts_it() {
    use rekindle_types::subscription_events::{CallEvent, EventCategory};

    let journal = Arc::new(SessionJournal::starting(Epoch::restored(1)));
    let mut f = fixture(journal, SecurityLevel::Authenticated).await;
    let mut frames = f.client.take_event_receiver().unwrap();
    let event = SubscriptionEvent::Call(CallEvent::Incoming {
        call_id: "08".repeat(16),
        from: "09".repeat(32),
        display_name: "Friend".into(),
        kind: "audio".into(),
        is_group: true,
        participants: Vec::new(),
        expires_at_ms: 42,
        group_id: Some("10".repeat(16)),
    });
    let subscribe_filter = |filter| {
        f.client.request(
            IpcRequest::Subscribe {
                filters: vec![filter],
                from: None,
            },
            SecurityLevel::Open,
            WAIT,
        )
    };
    assert!(matches!(
        subscribe_filter(SubscriptionFilter::categories(vec![EventCategory::Friend]))
            .await
            .unwrap(),
        IpcResponse::Ok { .. }
    ));
    assert_eq!(f.journal.publish_to_live(event.clone()).await, 0);
    assert!(frames.try_recv().is_err());

    assert!(matches!(
        subscribe_filter(SubscriptionFilter::all()).await.unwrap(),
        IpcResponse::Ok { .. }
    ));
    assert_eq!(f.journal.publish_to_live(event.clone()).await, 1);
    assert!(matches!(
        tokio::time::timeout(WAIT, frames.recv()).await.unwrap(),
        Some(StreamFrame::Event(received)) if matches!(&received.event,
            SubscriptionEvent::Call(CallEvent::Incoming { call_id, .. }) if *call_id == "08".repeat(16))
    ));
    assert!(frames.try_recv().is_err());
}
