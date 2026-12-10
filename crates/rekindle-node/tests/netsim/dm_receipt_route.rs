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
async fn a_receipt_lost_on_a_dead_route_lands_once_the_senders_route_recovers() {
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

    let released = || {
        sim.trace()
            .of(bob.index)
            .filter(|e| *e == RELEASES_PEER_ROUTE)
            .count()
    };
    let before = released();
    // Alice's General route stops delivering from outside (her own
    // loopback passes, so Veilid never tells her): Bob's remote test fails.
    // An evicted import of a route that still works is imported again at
    // once (`an_evicted_import_of_a_live_route_carries_the_receipt_and_the_next_dm`),
    // so only a route that is really dead holds the receipt back.
    sim.fault(Fault::OutsideDead {
        node: alice.index,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(released() > before)).await,
        "Bob's Veilid declared Alice's General route dead"
    );

    let body = "received while the return route is dead";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            message(bob, &alice_key, body).await.is_some()
        })
        .await,
        "Bob received the message with Alice's return route dead"
    );
    // The original hint already arrived. Drop any re-hints from Alice so
    // delivery after route recovery requires Bob to send his own receipts
    // again; DHT publication works independently of dropped hints.
    sim.fault(Fault::DropFrom {
        node: alice.index,
        per_mille: 1000,
    });
    // Bob renders the message while Alice's route is still dead: his read
    // marker leaves with the DmAck as app messages into the dead route,
    // where Veilid takes them locally and both are lost.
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
    tokio::time::sleep(Duration::from_millis(DM_ACK_DELAY_MAX_MS) + Duration::from_secs(5)).await;
    assert!(
        !has_state(alice, &bob_key, body, SendState::Delivered).await,
        "the first receipts could not land over the dead route"
    );

    // Veilid tells Alice to replace her route, and her profile publishes
    // the new blob. Bob's receipts sent into the old one go again into the
    // new one (`dm::sent_receipts`).
    sim.fault(Fault::RouteDeath { node: alice.index });
    // The read marker lands with the DmAck, so the row may pass Delivered
    // on its way to Read: either says the receipt arrived.
    assert!(
        eventually(&sim, LIMIT, || async {
            has_state(alice, &bob_key, body, SendState::Delivered).await
                || has_state(alice, &bob_key, body, SendState::Read).await
        })
        .await,
        "Bob's receipt reached Alice on the recovered route without Alice re-hinting"
    );
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Read
        ))
        .await,
        "Bob's read marker, sent before the recovery, reached Alice on the recovered route"
    );
}

/// Run 13 of the two-machine friend-DM proof (Linux, 2026-12-10): Bob's
/// Veilid declared Alice's General route dead after one failed remote test
/// while her own node held it alive (it died for her 54 s later), and Bob's
/// receipt for the DM he had just received waited "no usable route" past
/// the spec's wait. Veilid's verdict only evicts Bob's import; the import is
/// idempotent (0.5.8 `route_remote.rs:21-28`), so the next send imports the
/// same published blob again and the receipt and Bob's next DM land within
/// an ordinary retry, long before the 60 s re-test gap the old dead mark
/// waited for. A re-import gives the send a real attempt; it does not make
/// a failing route deliver.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_evicted_import_of_a_live_route_carries_the_receipt_and_the_next_dm() {
    let (sim, mut nodes) = start(2, 197).await;
    for (node, name) in nodes.iter_mut().zip(["Alice", "Bob"]) {
        node.unlock_new_identity(name).await;
    }
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));
    befriend(&sim, alice, bob).await;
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

    let held = alice
        .routes
        .own_blob(RouteClass::General)
        .expect("Alice's General route");
    let profile = crate::watch_fallback::profile_key(alice).await;
    let published = || {
        sim.network_get(&profile, rekindle_protocol::dht::profile::SUBKEY_ROUTE_BLOB)
            .map(|value| (value.seq, value.data))
    };
    let publication = published();
    assert_eq!(
        publication.as_ref().map(|(_, data)| data),
        Some(&held),
        "Alice's profile publishes the route Bob imported"
    );
    let evicted_tag = rekindle_transport::route_trace::blob_tag(&held);
    let evicted = || {
        !crate::logs::logged(bob.index, &["remote route import evicted", &evicted_tag]).is_empty()
    };
    assert!(!evicted(), "nothing evicted Alice's route on Bob yet");
    sim.fault(Fault::RemoteTestLost {
        importer: bob.index,
        owner: alice.index,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(evicted())).await,
        "Bob's eviction handler forgot his import of Alice's live General route"
    );
    let evicted_at = tokio::time::Instant::now();
    let imports = sim.route_imports_of(bob.index, &held);

    let body = "received after the return import was evicted";
    send(alice, &bob_key, body).await;
    let within = rekindle_route::liveness::REFETCH_GAP / 2;
    assert!(
        eventually(&sim, within, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Delivered
        ))
        .await,
        "Bob's receipt reached Alice over her unchanged route, imported again"
    );
    assert!(
        sim.route_imports_of(bob.index, &held) > imports,
        "Bob imported Alice's same published blob again before his own DM"
    );
    let reply = "Bob's DM over the re-imported route";
    send(bob, &alice_key, reply).await;
    assert!(
        eventually(&sim, within, || has_state(
            bob,
            &alice_key,
            reply,
            SendState::Delivered
        ))
        .await,
        "Bob's next DM landed and Alice's receipt came back"
    );
    assert!(
        evicted_at.elapsed() < rekindle_route::liveness::REFETCH_GAP,
        "both landed before the old dead mark's first re-test"
    );
    assert_eq!(
        alice.routes.own_blob(RouteClass::General).as_ref(),
        Some(&held),
        "Alice's own route never changed: only Bob's import was evicted"
    );
    assert_eq!(
        published(),
        publication,
        "Alice's published route and its seq never changed in the window"
    );
    assert!(
        crate::logs::logged(bob.index, &["DM receipt deferred: no usable route"]).is_empty(),
        "Bob's receipt never waited for a usable route"
    );
}
