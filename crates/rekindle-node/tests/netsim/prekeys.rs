//! The prekey record over real Hosts (plan E2.4 Verify): what the status
//! reads, a session reset opened from the record, a record not signed by
//! the pinned identity, and a refill a crash lost.

use std::time::Duration;

use rekindle_codec::capnp_codec::identity::{
    decode_opk_slot, decode_prekey_record_list, encode_prekey_head,
};
use rekindle_ipc::protocol::{friend, IpcRequest};
use rekindle_netsim::{Fault, Netsim, Records, Writes};
use rekindle_records::port::RouteClass;
use rekindle_route::liveness::{FAILURE_CACHE, REFETCH_GAP};
use rekindle_transport::operations::dm::route;
use rekindle_types::dht_layout::prekeys::{slot_subkey, HEAD, SLOT_COUNT};
use rekindle_types::dht_layout::profile::{PREKEY_RECORDS, ROUTE_BLOB};
use rekindle_types::intent::IntentKind;
use rekindle_types::subscription_events::{
    CryptoEvent, FriendEvent, NotificationEvent, SubscriptionEvent,
};

use crate::harness::{eventually, start, SimNode, PASSPHRASE};
use crate::pair::{accept, befriend, is_accepted_friend, key, request, talk, LIMIT};
use crate::requester_route_replaced::published_route;

/// The node's prekey record key, once its unlock holds the record.
async fn record_key(node: &SimNode) -> String {
    node.prekey_status()
        .await
        .record_key
        .expect("a prekey record")
}

/// Every slot of `record` as the network holds it, in subkey order.
fn slots(sim: &Netsim, record: &str) -> Vec<Option<Vec<u8>>> {
    (0..SLOT_COUNT)
        .map(|index| sim.network_get(record, slot_subkey(index)).map(|v| v.data))
        .collect()
}

/// Whether the network holds `record`'s head and every slot: the unlock
/// writes the first-contact part before the profile and the later slots
/// after it, in bounded batches (plan E2.B), so a new identity's record
/// fills over a few set latencies.
fn published_in_full(sim: &Netsim, record: &str) -> bool {
    sim.network_get(record, HEAD).is_some() && slots(sim, record).iter().all(Option::is_some)
}

fn mismatch(event: &FriendEvent) -> Option<&str> {
    match event {
        FriendEvent::IdentityPinMismatch { peer_key, .. } => Some(peer_key),
        _ => None,
    }
}

/// Whether `node` holds a session reset request for its review.
async fn holds_review(sim: &Netsim, events: &crate::harness::Events) -> bool {
    eventually(sim, LIMIT, || async {
        events.any(|e| matches!(e, SubscriptionEvent::IntentPending { .. }))
    })
    .await
}

/// `rekindle keys prekeys status` and the debug `pqxdh_bundle_info` both
/// send `IpcRequest::PrekeyStatus`: on an unlocked host it reads a full
/// record — 100 fresh slots, the record the profile's device list names,
/// and this device's id.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn the_prekey_status_reads_the_record_the_profile_names() {
    let (sim, mut nodes) = start(1, 35).await;
    nodes[0].unlock_new_identity("Ann").await;
    assert!(
        eventually(&sim, LIMIT, || async {
            let status = nodes[0].prekey_status().await;
            status.fresh_slots == 100
                && status
                    .record_key
                    .is_some_and(|record| published_in_full(&sim, &record))
        })
        .await
    );
    let status = nodes[0].prekey_status().await;
    let record = status.record_key.clone().expect("a record key");
    let device = status.device_id.clone().expect("a device id");
    assert_eq!(hex::decode(&device).map(|d| d.len()), Ok(16));
    assert_eq!(status.consumed_slots, 0);
    assert!(status.spk_id.is_some() && status.pq_lr_id.is_some());
    let lens = status.component_lens.expect("the published head");
    assert_eq!(
        (lens.spk, lens.spk_sig, lens.pq_lr, lens.pq_lr_sig),
        (32, 64, 1184, 64)
    );

    assert!(sim.network_get(&record, HEAD).is_some());
    assert!(slots(&sim, &record).iter().all(Option::is_some));
    let shown: rekindle_types::dto::identity::IdentityShown = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Show))
            .await,
    )
    .expect("the identity");
    let list = sim
        .network_get(
            shown
                .profile_dht_key
                .as_deref()
                .expect("the profile is held"),
            PREKEY_RECORDS,
        )
        .expect("the profile's device list");
    let list = decode_prekey_record_list(&list.data).expect("a device list");
    assert_eq!(list.devices.len(), 1);
    assert_eq!(list.devices[0].record_key, record);
    assert_eq!(hex::encode(list.devices[0].device_id), device);
}

/// A reset opens its new session from the requester's record (B2, B11):
/// Ann asks, Bea's host holds the request for her review, her committed
/// accept is a PreKeyInit from a slot of Ann's record, and messages flow
/// both ways on the new session.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_session_reset_completes_from_the_record() {
    let (sim, mut nodes) = start(2, 32).await;
    nodes[0].unlock_new_identity("Ann").await;
    nodes[1].unlock_new_identity("Bea").await;
    befriend(&sim, &nodes[0], &nodes[1]).await;
    talk(&sim, &nodes[0], &nodes[1], "before the reset").await;
    let consumed = nodes[0].prekey_status().await.consumed_slots;

    let (ann_events, bea_events) = (nodes[0].events().await, nodes[1].events().await);
    nodes[0]
        .ask(friend::ResetStart {
            public_key: key(&nodes[1]),
        })
        .await;
    assert!(
        holds_review(&sim, &bea_events).await,
        "Bea reviews the reset"
    );
    nodes[1]
        .call_held(IpcRequest::from(friend::ResetAccept {
            public_key: key(&nodes[0]),
        }))
        .await
        .expect("Bea accepts the reset");

    // Bea's init consumed a slot of Ann's record, and Ann admitted it.
    assert!(
        eventually(&sim, LIMIT, || async {
            nodes[0].prekey_status().await.consumed_slots == consumed + 1
        })
        .await
    );
    assert!(
        eventually(&sim, LIMIT, || async {
            ann_events.any(|e| {
                matches!(e, SubscriptionEvent::Notification(NotificationEvent::SystemAlert { title, .. })
                    if title == "Secure session re-established")
            })
        })
        .await
    );
    talk(&sim, &nodes[0], &nodes[1], "after the reset").await;
}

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

/// B3: a friend's record whose head is signed by another identity — its
/// owner key is not their identity key, so a holder of that key can swap
/// in their own prekeys — opens nothing. Ann's accept of Rae's reset
/// raises `IdentityPinMismatch` and fails; no init reaches Rae, the safety
/// number is the same, the old session still carries messages, and Rae's
/// request is still pending for Ann to decline.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_record_signed_by_another_identity_opens_nothing() {
    let (sim, mut nodes) = start(2, 33).await;
    nodes[0].unlock_new_identity("Ann").await;
    nodes[1].unlock_new_identity("Rae").await;
    befriend(&sim, &nodes[1], &nodes[0]).await;
    talk(&sim, &nodes[0], &nodes[1], "before the swap").await;
    let rae = key(&nodes[1]);
    let safety = nodes[0]
        .ask(friend::SafetyNumber { peer: rae.clone() })
        .await;
    let consumed = nodes[1].prekey_status().await.consumed_slots;

    let record = record_key(&nodes[1]).await;
    let owner = sim.owner_keypair(&record).expect("its owner keypair");
    let mallory = rekindle_crypto::Identity::generate();
    let forged = rekindle_crypto::signal::prekey_record::mint_head(
        &mallory,
        &rekindle_utils::OsRandom,
        7,
        8,
        nodes[1].host.friend_host().clock().now_ms_i64(),
    );
    sim.forge_write(
        &record,
        HEAD,
        encode_prekey_head(&forged.record).unwrap(),
        &owner,
    )
    .expect("an owner write");

    let ann_events = nodes[0].events().await;
    nodes[1]
        .ask(friend::ResetStart {
            public_key: key(&nodes[0]),
        })
        .await;
    assert!(holds_review(&sim, &ann_events).await);
    let accepted = nodes[0]
        .call_held(IpcRequest::from(friend::ResetAccept {
            public_key: rae.clone(),
        }))
        .await;
    assert!(accepted.is_err(), "no session from a swapped record");
    sim.quiesce().await;
    assert_eq!(ann_events.count(&rae, mismatch), 1);
    assert_eq!(nodes[1].prekey_status().await.consumed_slots, consumed);
    assert_eq!(
        nodes[0]
            .ask(friend::SafetyNumber { peer: rae.clone() })
            .await,
        safety
    );
    assert!(is_accepted_friend(&nodes[0], &rae).await);
    talk(&sim, &nodes[0], &nodes[1], "after the swap").await;
    // Rae's request is still Ann's to answer.
    nodes[0]
        .call_held(IpcRequest::from(friend::ResetDecline { public_key: rae }))
        .await
        .expect("the reset is still pending");
}

/// A kill -9 between the B8 commit and the slot write: the refilled slot's
/// write is lost with the process, nothing re-pushes it, and the next
/// unlock's reconciliation publishes it from the rows.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_refill_lost_in_a_crash_is_published_at_the_next_unlock() {
    let (sim, mut nodes) = start(2, 34).await;
    nodes[0].unlock_new_identity("Rae").await;
    nodes[1].unlock_new_identity("Ann").await;
    let (rae, ann) = (key(&nodes[0]), key(&nodes[1]));
    request(&sim, &nodes[0], &nodes[1]).await;
    let record = record_key(&nodes[0]).await;
    assert!(eventually(&sim, LIMIT, || async { published_in_full(&sim, &record) }).await);
    let before = slots(&sim, &record);

    let rae_events = nodes[0].events().await;
    sim.fault(Fault::DhtOffline {
        node: 0,
        offline: true,
    });
    accept(&nodes[1], &nodes[0]).await;
    // The commit consumed the slot; its refill's write is held.
    assert!(
        eventually(&sim, LIMIT, || async {
            rae_events.any(|e| {
                matches!(
                    e,
                    SubscriptionEvent::Crypto(CryptoEvent::PrekeyRecordPublished { slots, .. })
                        if !slots.is_empty()
                )
            })
        })
        .await
    );
    assert_eq!(nodes[0].prekey_status().await.consumed_slots, 1);
    sim.lose_held(0);
    sim.fault(Fault::Heal);
    sim.quiesce().await;
    assert_eq!(
        slots(&sim, &record),
        before,
        "nothing re-pushed the lost write"
    );

    nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
            identity: rae,
            proof: rekindle_types::unlock::UnlockProof::Passphrase(PASSPHRASE.into()),
        }))
        .await;
    assert!(
        eventually(&sim, LIMIT, || async { slots(&sim, &record) != before }).await,
        "the unlock reconciles the record"
    );
    let after = slots(&sim, &record);
    let changed: Vec<usize> = (0..before.len())
        .filter(|i| before[*i] != after[*i])
        .collect();
    assert_eq!(changed.len(), 1, "only the consumed slot moved");
    let slot = |bytes: &Option<Vec<u8>>| {
        decode_opk_slot(bytes.as_deref().expect("a slot")).expect("a signed slot")
    };
    let (old, new) = (slot(&before[changed[0]]), slot(&after[changed[0]]));
    assert_ne!(old.opk_id, new.opk_id, "the refill holds fresh keys");
    assert!(eventually(&sim, LIMIT, || is_accepted_friend(&nodes[0], &ann)).await);
}
