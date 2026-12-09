use std::time::Duration;

use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::{Fault, RELEASES_PEER_ROUTE};
use rekindle_records::port::RouteClass;
use rekindle_types::dto::dm::DmMessage;
use rekindle_types::message::{SendState, DM_ACK_DELAY_MAX_MS};

use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, send, LIMIT};

async fn message(node: &SimNode, peer: &str, body: &str) -> Option<DmMessage> {
    let history: Vec<DmMessage> = serde_json::from_value(
        node.ok(IpcRequest::DmHistory {
            peer_key: peer.to_owned(),
            limit: 20,
            before: None,
        })
        .await,
    )
    .expect("DM history");
    history.into_iter().find(|row| row.body == body)
}

async fn has_state(node: &SimNode, peer: &str, body: &str, state: SendState) -> bool {
    message(node, peer, body)
        .await
        .is_some_and(|row| row.is_own && row.send_state == state)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn receipt_and_hint_use_the_same_blob_immediately_after_a_failed_test() {
    let (sim, mut nodes) = start(2, 183).await;
    for (node, name) in nodes.iter_mut().zip(["Alice", "Bob"]) {
        node.unlock_new_identity(name).await;
    }
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));
    befriend(&sim, alice, bob).await;
    for node in &nodes {
        node.ok(IpcRequest::SetReadReceiptsEnabled { enabled: true })
            .await;
    }
    crate::pair::talk(&sim, alice, bob, "chain setup").await;
    send(alice, &bob_key, "warm up").await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            "warm up",
            SendState::Delivered
        ))
        .await,
        "Bob already imported Alice's route to return a receipt"
    );

    let released = || {
        sim.trace()
            .of(bob.index)
            .filter(|e| *e == RELEASES_PEER_ROUTE)
            .count()
    };
    let before = released();
    sim.fault(Fault::RemoteTestLost {
        importer: bob.index,
        owner: alice.index,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(released() > before)).await,
        "Bob's Veilid declared Alice's General route dead"
    );

    let held = alice.routes.own_blob(RouteClass::General);
    let imports = sim.route_imports(bob.index);
    let body = "received after the return import was evicted";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            message(bob, &alice_key, body).await.is_some()
        })
        .await,
        "Bob received the message with Alice's return route still held"
    );
    // The original hint already arrived. Drop any re-hints from Alice so
    // delivery after route recovery requires Bob to retry his own receipt.
    sim.fault(Fault::DropFrom {
        node: alice.index,
        per_mille: 1000,
    });
    let retry = retry_step(rekindle_outbox::StreamKind::FriendHandshake.policy(), 1);
    let receipt_bound = Duration::from_millis(DM_ACK_DELAY_MAX_MS) + retry;
    assert!(
        eventually(&sim, receipt_bound, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Delivered
        ))
        .await,
        "the next receipt uses the unchanged route within the ordinary retry"
    );
    assert_eq!(alice.routes.own_blob(RouteClass::General), held);
    assert_eq!(released(), before + 1);
    assert_eq!(
        sim.route_imports(bob.index),
        imports + 1,
        "the next send re-imported the blob once"
    );

    assert_eq!(
        crate::logs::logged(
            bob.index,
            &[
                "dispatch after re-importing peer route reported dead by Veilid",
                "succeeded=true"
            ],
        )
        .len(),
        1,
        "the receipt reported the outcome of its post-eviction dispatch"
    );

    let before_hint_release = released();
    sim.fault(Fault::RemoteTestLost {
        importer: bob.index,
        owner: alice.index,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || async { released() > before_hint_release }).await,
        "the import is independently evicted before the hint"
    );
    let imports_before_hint = sim.route_imports(bob.index);

    // Prevent Bob's DHT append so Alice can only see the next message via its hint.
    sim.fault(Fault::DhtOffline {
        node: bob.index,
        offline: true,
    });
    let hint = "hint over the re-imported route";
    send(bob, &alice_key, hint).await;
    let hint_bound = retry_step(rekindle_outbox::StreamKind::Dm.policy(), 1);
    assert!(
        eventually(&sim, hint_bound, || async {
            message(alice, &bob_key, hint).await.is_some()
        })
        .await,
        "the next DM hint arrives within the ordinary retry"
    );
    assert_eq!(
        sim.route_imports(bob.index),
        imports_before_hint + 1,
        "the hint independently re-imported the publication"
    );
    sim.fault(Fault::DhtOffline {
        node: bob.index,
        offline: false,
    });

    let rendered_through = message(bob, &alice_key, body)
        .await
        .expect("received DM")
        .message_id;
    assert!(
        rendered_through.is_some(),
        "the rendered message has a client id"
    );
    bob.ok(IpcRequest::DmMarkRead {
        peer_key: alice_key,
        rendered_through,
    })
    .await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Read
        ))
        .await,
        "Alice sees Read after Bob renders the message"
    );
}

/// Upper end of the ordinary equal-jitter retry step.
pub(super) fn retry_step(policy: rekindle_outbox::OutboxRetry, attempts: u32) -> Duration {
    let rekindle_outbox::OutboxRetry::Backoff { base, cap, floor } = policy;
    floor + base.saturating_mul(1 << (attempts - 1)).min(cap)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unanswered_calls_to_an_unchanged_dead_route_follow_outbox_backoff() {
    use rekindle_netsim::{Records, Writes};
    use rekindle_transport::operations::dm::route;
    use rekindle_types::dht_layout::profile::ROUTE_BLOB;

    let (sim, mut nodes) = start(2, 133).await;
    nodes[0].unlock_new_identity("Dee").await;
    nodes[1].unlock_new_identity("Bea").await;
    let (dee, bea) = (&nodes[0], &nodes[1]);
    befriend(&sim, dee, bea).await;
    super::prekeys::drain_friendship_streams(&sim, dee, bea).await;

    let (profile, published) = super::requester_route_replaced::published_route(&sim, bea).await;
    let transport = dee.host.friend_host().node().unwrap();
    let peer = key(bea);
    let blob = published.expect("published route");
    assert!(
        eventually(&sim, LIMIT, || async {
            route::cached(&transport, &peer).as_ref() == Some(&blob)
        })
        .await
    );
    transport.import_route(&blob).unwrap();
    sim.fault(Fault::OutsideDead {
        node: bea.index,
        class: RouteClass::General,
    });
    sim.fault(Fault::WriteFails {
        node: bea.index,
        of: Writes::Subkey {
            subkey: ROUTE_BLOB,
            record: Some(Records::Key(profile.clone())),
        },
    });
    let calls = sim.app_calls(dee.index);
    let imports = sim.route_imports(dee.index);
    dee.ok(IpcRequest::SessionResetStart {
        public_key: peer.clone(),
    })
    .await;

    let db = dee.db.current().unwrap();
    let owner = key(dee);
    let stream = format!("friend_handshake:{peer}");
    let attempts = || async {
        let (owner, stream) = (owner.clone(), stream.clone());
        db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
            .await
            .unwrap()
            .into_iter()
            .find(|row| row.client_id.starts_with("SessionResetRequest:"))
            .map_or(0, |row| row.attempts)
    };
    let policy = rekindle_outbox::StreamKind::FriendHandshake.unanswered_retry();
    let round = rekindle_transport::broadcast::deadline::app_call_deadline();
    assert!(
        eventually(&sim, round, || async { attempts().await == 1 }).await,
        "the first call was attempted and deferred"
    );
    for prior in 1..=2 {
        let upper = retry_step(policy, prior);
        let rekindle_outbox::OutboxRetry::Backoff { floor, .. } = policy;
        let lower = floor + upper.checked_sub(floor).expect("retry includes its floor") / 2;
        // The attempt observer samples every 250 ms. Check dispatch has
        // not started one sample before the earliest permitted retry.
        tokio::time::sleep(lower.saturating_sub(Duration::from_millis(250))).await;
        assert_eq!(sim.app_calls(dee.index) - calls, u64::from(prior));
        assert!(
            eventually(&sim, upper + round, || async {
                attempts().await == prior + 1
            })
            .await,
            "the outbox retried after the configured backoff"
        );
        assert_eq!(attempts().await, prior + 1);
        assert_eq!(sim.app_calls(dee.index) - calls, u64::from(prior + 1));
    }
    assert_eq!(attempts().await, 3);
    assert_eq!(
        sim.app_calls(dee.index) - calls,
        3,
        "one call per outbox attempt"
    );
    assert!(
        sim.route_imports(dee.index) - imports <= 3,
        "local imports stay bounded by the attempts"
    );
    assert_eq!(sim.network_get(&profile, ROUTE_BLOB).unwrap().data, blob);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_rejected_receipt_does_not_remain_queued_for_another_attempt() {
    let (sim, mut nodes) = start(2, 183).await;
    for (node, name) in nodes.iter_mut().zip(["Alice", "Bob"]) {
        node.unlock_new_identity(name).await;
    }
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));
    befriend(&sim, alice, bob).await;
    crate::pair::talk(&sim, alice, bob, "warm routes").await;
    super::prekeys::drain_friendship_streams(&sim, alice, bob).await;
    sim.fault(Fault::RejectAppMessages { node: bob.index });
    let body = "the receipt is permanently rejected";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(
            !crate::logs::logged(bob.index, &["DM receipt", "attempt failed", "DmAck"]).is_empty()
                || !crate::logs::logged(bob.index, &["DM receipt", "dispatch rejected", "DmAck"])
                    .is_empty()
        ))
        .await,
        "Bob attempted a receipt and dispatch rejected it"
    );
    let db = bob.db.current().unwrap();
    let stream = format!("friend_handshake:{alice_key}");
    assert!(
        eventually(&sim, Duration::from_secs(2), || async {
            let (owner, stream) = (bob_key.clone(), stream.clone());
            db.call(move |conn| rekindle_db::repo::outbox::stream_rows(conn, &owner, &stream))
                .await
                .unwrap()
                .iter()
                .all(|row| !row.client_id.starts_with("DmAck:"))
        })
        .await,
        "the rejected receipt was settled instead of deferred"
    );
    assert!(!has_state(alice, &bob_key, body, SendState::Delivered).await);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn delivery_receipt_stays_queued_after_a_retryable_dispatch_failure() {
    let (sim, mut nodes) = start(2, 183).await;
    for (node, name) in nodes.iter_mut().zip(["Alice", "Bob"]) {
        node.unlock_new_identity(name).await;
    }
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));
    befriend(&sim, alice, bob).await;
    for node in &nodes {
        node.ok(IpcRequest::SetReadReceiptsEnabled { enabled: true })
            .await;
    }
    send(alice, &bob_key, "warm up").await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            "warm up",
            SendState::Delivered
        ))
        .await,
        "Bob already imported Alice's route to return a receipt"
    );

    let body = "received before a transient receipt failure";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            message(bob, &alice_key, body).await.is_some()
        })
        .await,
        "Bob received the message with Alice's return route still held"
    );
    // The original hint already arrived. Drop any re-hints from Alice so
    // delivery after route recovery requires Bob to retry his own receipt.
    sim.fault(Fault::DropFrom {
        node: alice.index,
        per_mille: 1000,
    });
    sim.fault(Fault::SendTryAgainOnce { node: bob.index });
    assert!(
        eventually(
            &sim,
            Duration::from_millis(DM_ACK_DELAY_MAX_MS) + Duration::from_secs(5),
            || async {
                !crate::logs::logged(
                    bob.index,
                    &["DM receipt deferred: no usable route", "DmAck"],
                )
                .is_empty()
            }
        )
        .await,
        "Bob's initial dispatch failure defers the receipt"
    );
    assert!(
        !has_state(alice, &bob_key, body, SendState::Delivered).await,
        "the first receipt was not delivered after TryAgain"
    );
    let db = bob.db.current().expect("Bob's unlocked database");
    let owner = bob_key.clone();
    let stream = format!("friend_handshake:{alice_key}");
    let pending = db
        .call(move |conn| rekindle_db::repo::outbox::stream_rows(conn, &owner, &stream))
        .await
        .expect("Bob's outbox rows");

    // Veilid tells Alice to replace her route, and her profile publishes
    // the new blob. DHT publication works independently of dropped hints.
    sim.fault(Fault::RouteDeath { node: alice.index });
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Delivered
        ))
        .await,
        "Bob's pending receipt reached Alice on the recovered route without Alice re-hinting"
    );
    assert!(
        pending.iter().any(|row| {
            row.client_id.starts_with("DmAck:")
                && row.state == SendState::Queued
                && row.attempts > 0
        }),
        "Bob's outbox persisted the deferred receipt"
    );
    assert!(
        !crate::logs::logged(
            bob.index,
            &["DM receipt deferred: no usable route", "DmAck"]
        )
        .is_empty(),
        "Bob logged the deferred DmAck at INFO or higher"
    );

    let rendered_through = message(bob, &alice_key, body)
        .await
        .expect("received DM")
        .message_id;
    assert!(
        rendered_through.is_some(),
        "the rendered message has a client id"
    );
    bob.ok(IpcRequest::DmMarkRead {
        peer_key: alice_key,
        rendered_through,
    })
    .await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Read
        ))
        .await,
        "Alice sees Read after Bob renders the message"
    );
}
