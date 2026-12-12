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

/// `node`'s receipt rows to `peer` of `kind` (`DmAck`, `ReadUpTo`) not
/// yet sent: a row whose attempt left the device is settled and gone.
async fn unsent_receipts(node: &SimNode, peer: &str, kind: &str) -> usize {
    let owner = key(node);
    let stream = format!("friend_handshake:{peer}");
    let prefix = format!("{kind}:");
    let db = node
        .host
        .identity_stores()
        .db
        .current()
        .expect("the outbox DB");
    db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
        .await
        .expect("the receipt rows")
        .into_iter()
        .filter(|row| row.client_id.starts_with(&prefix))
        .count()
}

/// Whether `node` holds no unsent receipt to `peer`.
async fn receipts_settled(node: &SimNode, peer: &str) -> bool {
    unsent_receipts(node, peer, "DmAck").await == 0
        && unsent_receipts(node, peer, "ReadUpTo").await == 0
}

/// Alice and Bob befriended, Alice's read receipts on and Bob's as
/// `bob_receipts`, with one DM Bob already acknowledged (he imported
/// Alice's route).
async fn befriended(seed: u64, bob_receipts: bool) -> (rekindle_netsim::Netsim, Vec<SimNode>) {
    let (sim, mut nodes) = start(2, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Alice", "Bob"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[0], &nodes[1]).await;
    nodes[0]
        .ok(IpcRequest::SetReadReceiptsEnabled { enabled: true })
        .await;
    nodes[1]
        .ok(IpcRequest::SetReadReceiptsEnabled {
            enabled: bob_receipts,
        })
        .await;
    let bob_key = key(&nodes[1]);
    send(&nodes[0], &bob_key, "warm up").await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            &nodes[0],
            &bob_key,
            "warm up",
            SendState::Delivered
        ))
        .await,
        "Bob already imported Alice's route to return a receipt"
    );
    (sim, nodes)
}

/// Alice's General route stops delivering from outside (her own loopback
/// passes, so Veilid never tells her) until Bob's Veilid declares it dead.
/// An evicted import of a route that still works is imported again at once
/// (`an_evicted_import_of_a_live_route_carries_the_receipt_and_the_next_dm`),
/// so only a route that is really dead holds a receipt back.
async fn kill_alices_return_route(sim: &rekindle_netsim::Netsim, alice: &SimNode, bob: &SimNode) {
    let released = || {
        sim.trace()
            .of(bob.index)
            .filter(|e| *e == RELEASES_PEER_ROUTE)
            .count()
    };
    let before = released();
    sim.fault(Fault::OutsideDead {
        node: alice.index,
        class: RouteClass::General,
    });
    assert!(
        eventually(sim, LIMIT, || std::future::ready(released() > before)).await,
        "Bob's Veilid declared Alice's General route dead"
    );
}

/// Bob marks Alice's `body` read (rendered through it).
async fn mark_read(bob: &SimNode, alice_key: &str, body: &str) {
    let rendered_through = message(bob, alice_key, body)
        .await
        .expect("received DM")
        .message_id;
    assert!(
        rendered_through.is_some(),
        "the rendered message has a client id"
    );
    bob.ok(IpcRequest::DmMarkRead {
        peer_key: alice_key.to_owned(),
        rendered_through,
    })
    .await;
}

/// A read marker is a statement Alice consumes once: one sent into her
/// dead route is lost, and nothing of hers asks for it again. Her new
/// publication is the sign; Bob sends the position he already sent again
/// into the new route (`dm::read_replay`).
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_read_marker_lost_on_a_dead_route_is_sent_again_into_the_new_one() {
    let (sim, nodes) = befriended(183, true).await;
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));
    kill_alices_return_route(&sim, alice, bob).await;
    let lost = sim.messages_lost(bob.index);

    let body = "received while the return route is dead";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            message(bob, &alice_key, body).await.is_some()
        })
        .await,
        "Bob received the message with Alice's return route dead"
    );
    // Alice re-hints nothing from here: the DmAck has no other way back
    // than her re-hint, so only Bob's read marker can show the read.
    sim.fault(Fault::DropFrom {
        node: alice.index,
        per_mille: 1000,
    });
    mark_read(bob, &alice_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            sim.messages_lost(bob.index) >= lost + 2 && receipts_settled(bob, &alice_key).await
        })
        .await,
        "Bob's DmAck and read marker both left his device and were lost in the dead route"
    );
    tokio::time::sleep(Duration::from_millis(DM_ACK_DELAY_MAX_MS) + Duration::from_secs(5)).await;
    assert!(
        has_state(alice, &bob_key, body, SendState::Sent).await,
        "neither receipt landed over the dead route"
    );

    // Veilid tells Alice to replace her route, and her profile publishes
    // the new blob at a higher seq.
    sim.fault(Fault::RouteDeath { node: alice.index });
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Read
        ))
        .await,
        "Bob's read marker, sent before the recovery, reached Alice on her new route"
    );
}

/// A DmAck lost on a dead route needs no replay: Alice re-hints the entry
/// it names, and Bob commits and acknowledges it again, over her new route
/// once she publishes it. Bob's receipts are off, so no read marker can
/// stand in for the ack.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_delivery_ack_lost_on_a_dead_route_comes_back_through_the_senders_re_hint() {
    let (sim, nodes) = befriended(184, false).await;
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));
    kill_alices_return_route(&sim, alice, bob).await;

    let lost = sim.messages_lost(bob.index);
    let body = "acknowledged into the dead route";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            message(bob, &alice_key, body).await.is_some()
                && sim.messages_lost(bob.index) > lost
                && receipts_settled(bob, &alice_key).await
        })
        .await,
        "Bob received the message and his DmAck was lost in the dead route"
    );
    tokio::time::sleep(Duration::from_millis(DM_ACK_DELAY_MAX_MS) + Duration::from_secs(5)).await;
    assert!(
        has_state(alice, &bob_key, body, SendState::Sent).await,
        "the first DmAck could not land over the dead route"
    );

    sim.fault(Fault::RouteDeath { node: alice.index });
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Delivered
        ))
        .await,
        "Bob's DmAck to Alice's re-hint shows her entry Delivered once her new route is published"
    );
}

/// Bob reads with his receipts off, then turns them on. Alice's next
/// publication sends nothing: only a read position Bob already sent is
/// ever sent again.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_new_route_sends_no_read_position_that_was_never_sent() {
    let (sim, nodes) = befriended(185, false).await;
    let (alice, bob) = (&nodes[0], &nodes[1]);
    let (alice_key, bob_key) = (key(alice), key(bob));

    let body = "read with receipts off";
    send(alice, &bob_key, body).await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            alice,
            &bob_key,
            body,
            SendState::Delivered
        ))
        .await,
        "Bob received and acknowledged the message"
    );
    mark_read(bob, &alice_key, body).await;
    bob.ok(IpcRequest::SetReadReceiptsEnabled { enabled: true })
        .await;

    sim.fault(Fault::RouteDeath { node: alice.index });
    // Bob holds Alice's new route once a DM of his lands over it.
    let reply = "Bob's DM over Alice's new route";
    send(bob, &alice_key, reply).await;
    assert!(
        eventually(&sim, LIMIT, || has_state(
            bob,
            &alice_key,
            reply,
            SendState::Delivered
        ))
        .await,
        "Bob's DM reached Alice over her new route"
    );
    tokio::time::sleep(Duration::from_millis(DM_ACK_DELAY_MAX_MS) + Duration::from_secs(5)).await;
    assert!(
        has_state(alice, &bob_key, body, SendState::Delivered).await,
        "Alice never learns of a read made while Bob's receipts were off"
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
