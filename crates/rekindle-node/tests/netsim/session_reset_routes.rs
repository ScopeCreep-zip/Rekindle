//! A session reset request reaches the peer whatever happens to the route it
//! was sent over: a route that died, one replaced while the request was in
//! flight, and one the caller alone lost.

use std::time::Duration;

use rekindle_ipc::protocol::friend;
use rekindle_netsim::{Fault, Netsim, Records, Writes};
use rekindle_records::port::RouteClass;
use rekindle_route::liveness::{FAILURE_CACHE, REFETCH_GAP};
use rekindle_transport::operations::dm::route;
use rekindle_types::dht_layout::profile::ROUTE_BLOB;
use rekindle_types::intent::IntentKind;
use rekindle_types::subscription_events::SubscriptionEvent;

use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, talk, LIMIT};
use crate::requester_route_replaced::published_route;

/// The first reset request goes into the receiver's dead route. Hold its
/// replacement off the network until that attempt finishes, so landing
/// requires another outbox attempt.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_session_reset_request_retries_after_route_death() {
    let (sim, mut nodes) = start(2, 32).await;
    nodes[0].unlock_new_identity("Dee").await;
    nodes[1].unlock_new_identity("Bea").await;
    let (dee, bea) = (&nodes[0], &nodes[1]);
    befriend(&sim, dee, bea).await;
    talk(&sim, dee, bea, "before route death").await;
    let events = bea.events().await;
    let (profile, old_route) = published_route(&sim, bea).await;
    assert!(old_route.is_some(), "Bea published the route Dee used");
    sim.fault(Fault::WriteFails {
        node: bea.index,
        of: Writes::Subkey {
            subkey: ROUTE_BLOB,
            record: Some(Records::Key(profile.clone())),
        },
    });
    sim.fault(Fault::RouteDeath { node: bea.index });
    dee.ask(friend::ResetStart {
        public_key: key(bea),
    })
    .await;

    let holds_reset = || {
        events.any(|event| {
            matches!(event, SubscriptionEvent::IntentPending { review, .. }
            if review.kind == IntentKind::AcceptSessionReset)
        })
    };
    let owner = key(dee);
    let stream = format!("friend_handshake:{}", key(bea));
    let db = dee.db.current().expect("Dee's database");
    assert!(
        eventually(&sim, LIMIT, || async {
            let (owner, stream) = (owner.clone(), stream.clone());
            db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
                .await
                .expect("Dee's handshake rows")
                .iter()
                .filter(|row| row.client_id.starts_with("SessionResetRequest:"))
                .all(|row| row.attempts > 0)
        })
        .await,
        "the first reset attempt finished"
    );
    assert!(!holds_reset(), "Bea received nothing on the dead route");
    assert_eq!(
        sim.network_get(&profile, ROUTE_BLOB).map(|v| v.data),
        old_route
    );

    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT, || async { holds_reset() }).await,
        "Dee's outbox retried the reset and Bea holds AcceptSessionReset"
    );
    assert_ne!(
        sim.network_get(&profile, ROUTE_BLOB).map(|v| v.data),
        old_route
    );
}

/// A profile watch sees the replacement route while the reset is in
/// flight. Drop both calls of that attempt, including its inline reroute,
/// so only a new outbox attempt can deliver the reset.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_session_reset_request_keeps_the_route_wake_while_in_flight() {
    let (sim, mut nodes) = start(2, 32).await;
    nodes[0].unlock_new_identity("Dee").await;
    nodes[1].unlock_new_identity("Bea").await;
    let (dee, bea) = (&nodes[0], &nodes[1]);
    befriend(&sim, dee, bea).await;
    drain_friendship_streams(&sim, dee, bea).await;
    let (profile, old_route) = published_route(&sim, bea).await;
    let transport = dee.host.friend_host().node().expect("Dee's transport");
    let peer = key(bea);
    assert!(
        eventually(&sim, LIMIT, || async {
            old_route.is_some() && route::cached(&transport, &peer) == old_route
        })
        .await,
        "Dee cached Bea's original route"
    );
    let events = bea.events().await;
    let reset_reviews = || {
        events.matching(|event| {
            matches!(event, SubscriptionEvent::IntentPending { review, .. }
            if review.kind == IntentKind::AcceptSessionReset)
        })
    };
    let owner = key(dee);
    let stream = format!("friend_handshake:{peer}");
    let db = dee.db.current().expect("Dee's database");
    let reset_row = || async {
        let (owner, stream) = (owner.clone(), stream.clone());
        db.call(move |conn| rekindle_db::repo::outbox::stream_rows(conn, &owner, &stream))
            .await
            .expect("Dee's handshake rows")
            .into_iter()
            .find(|row| row.client_id.starts_with("SessionResetRequest:"))
    };
    let calls_before = sim.app_calls(dee.index);
    sim.fault(Fault::DropFrom {
        node: dee.index,
        per_mille: 1000,
    });
    dee.ask(friend::ResetStart {
        public_key: peer.clone(),
    })
    .await;
    assert!(
        eventually(&sim, LIMIT, || async {
            sim.app_calls(dee.index) > calls_before
        })
        .await,
        "the reset called the original route"
    );
    let first = reset_row().await.expect("the in-flight reset row");
    assert_eq!(first.attempts, 0);

    bea.routes.replace_own_class(RouteClass::General);
    assert!(
        eventually(&sim, Duration::from_secs(4), || async {
            let published = sim.network_get(&profile, ROUTE_BLOB).map(|v| v.data);
            published.is_some()
                && published != old_route
                && route::cached(&transport, &peer) == published
        })
        .await,
        "Dee's profile watch cached the new route before the old call timed out"
    );
    assert_eq!(sim.app_calls(dee.index), calls_before + 1);
    assert!(
        eventually(&sim, LIMIT, || async {
            sim.app_calls(dee.index) > calls_before + 1
        })
        .await,
        "the inline call on the replacement route was also dropped"
    );
    sim.fault(Fault::DropFrom {
        node: dee.index,
        per_mille: 0,
    });
    assert_eq!(reset_reviews(), 0);
    assert!(
        eventually(&sim, LIMIT, || async {
            reset_row()
                .await
                .is_none_or(|row| row.client_id == first.client_id && row.attempts == 1)
        })
        .await,
        "the first attempt deferred, or the same row already reached Bea"
    );
    assert!(
        eventually(&sim, Duration::from_secs(2), || async {
            reset_reviews() == 1 && reset_row().await.is_none()
        })
        .await,
        "the in-flight route wake retried the reset before its backoff"
    );
}

/// Let the friendship's chain traffic finish. Unanswered DM hints
/// could independently probe or rotate a route during the reset.
async fn drain_friendship_streams(sim: &Netsim, dee: &SimNode, bea: &SimNode) {
    for (sender, recipient) in [(dee, bea), (bea, dee)] {
        let db = sender.db.current().expect("sender's database");
        let stream = format!("dm:{}", key(recipient));
        let owner = key(sender);
        assert!(
            eventually(sim, LIMIT, || async {
                let (owner, stream) = (owner.clone(), stream.clone());
                db.call(move |conn| rekindle_db::repo::outbox::stream_rows(conn, &owner, &stream))
                    .await
                    .expect("the DM stream")
                    .is_empty()
            })
            .await,
            "the friendship's DM stream drained"
        );
    }
}

/// A lost question and a lost remote test can leave a live General route
/// declared dead only on the caller: Veilid evicts the caller's import.
/// The unchanged published blob is imported again by the next attempt and
/// the reset lands, well inside the bound the earlier dead mark allowed.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_session_reset_request_reimports_a_route_evicted_only_by_the_caller() {
    let (sim, mut nodes) = start(2, 132).await;
    nodes[0].unlock_new_identity("Dee").await;
    nodes[1].unlock_new_identity("Bea").await;
    let (dee, bea) = (&nodes[0], &nodes[1]);
    befriend(&sim, dee, bea).await;
    drain_friendship_streams(&sim, dee, bea).await;
    let (profile, old_route) = published_route(&sim, bea).await;
    bea.routes.replace_own_class(RouteClass::General);
    let published = || sim.network_get(&profile, ROUTE_BLOB).map(|v| v.data);
    assert!(
        eventually(&sim, LIMIT, || async {
            published().is_some_and(|blob| Some(blob) != old_route)
        })
        .await,
        "Bea published a fresh General route"
    );
    let fresh = published().expect("the replacement route");
    let transport = dee.host.friend_host().node().expect("Dee's transport");
    let peer = key(bea);
    assert!(
        eventually(&sim, LIMIT, || async {
            route::cached(&transport, &peer).as_deref() == Some(fresh.as_slice())
        })
        .await,
        "Dee's profile watch picked up the fresh route"
    );
    let events = bea.events().await;
    let holds_reset = || {
        events.any(|event| {
            matches!(event, SubscriptionEvent::IntentPending { review, .. }
            if review.kind == IntentKind::AcceptSessionReset)
        })
    };
    let calls_before = sim.app_calls(dee.index);
    sim.fault(Fault::DropFrom {
        node: dee.index,
        per_mille: 1000,
    });
    dee.ask(friend::ResetStart {
        public_key: key(bea),
    })
    .await;

    let owner = key(dee);
    let stream = format!("friend_handshake:{}", key(bea));
    let db = dee.db.current().expect("Dee's database");
    let reset_attempts = || async {
        let (owner, stream) = (owner.clone(), stream.clone());
        db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
            .await
            .expect("Dee's handshake rows")
            .iter()
            .find(|row| row.client_id.starts_with("SessionResetRequest:"))
            .map(|row| row.attempts)
    };
    assert!(
        eventually(&sim, Duration::from_secs(20), || async {
            reset_attempts().await.is_some_and(|attempts| attempts > 0)
        })
        .await,
        "the lost reset call exhausted its answer wait and was deferred"
    );
    assert!(sim.app_calls(dee.index) > calls_before, "Dee called Bea");
    let released = || {
        sim.trace()
            .of(dee.index)
            .filter(|event| *event == rekindle_netsim::RELEASES_PEER_ROUTE)
            .count()
    };
    let previous_releases = released();
    sim.fault(Fault::RemoteTestLost {
        importer: dee.index,
        owner: bea.index,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, Duration::from_secs(40), || async {
            released() > previous_releases
        })
        .await,
        "Veilid on Dee released Bea's fresh route after its remote test lost the answer"
    );
    assert!(!holds_reset(), "no reset reached Bea during the loss");
    assert_eq!(
        bea.routes.own_blob(RouteClass::General),
        Some(fresh.clone())
    );
    sim.fault(Fault::DropFrom {
        node: dee.index,
        per_mille: 0,
    });

    // The outbox backoff step after the loss ends, inside the bound the old
    // probe needed (one probe gap plus the backoff step that crossed it).
    let bound = REFETCH_GAP + Duration::from_secs(45);
    assert!(bound < FAILURE_CACHE);
    assert!(
        eventually(&sim, bound, || async {
            holds_reset() && reset_attempts().await.is_none()
        })
        .await,
        "Dee imported the unchanged route again and Bea holds AcceptSessionReset"
    );
    assert_eq!(published(), Some(fresh.clone()));
    assert_eq!(bea.routes.own_blob(RouteClass::General), Some(fresh));
}
