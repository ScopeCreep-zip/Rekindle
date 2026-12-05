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
async fn delivery_receipt_retries_when_the_senders_route_recovers() {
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
    sim.fault(Fault::RemoteTestLost {
        importer: bob.index,
        owner: alice.index,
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
        "Bob received the message with Alice's return route still held"
    );
    // The original hint already arrived. Drop any re-hints from Alice so
    // delivery after route recovery requires Bob to retry his own receipt.
    sim.fault(Fault::DropFrom {
        node: alice.index,
        per_mille: 1000,
    });
    tokio::time::sleep(Duration::from_millis(DM_ACK_DELAY_MAX_MS) + Duration::from_secs(5)).await;
    assert!(
        !has_state(alice, &bob_key, body, SendState::Delivered).await,
        "the first receipt could not leave over the dead route"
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
