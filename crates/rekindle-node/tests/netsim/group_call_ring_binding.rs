//! A sealed ring confirmation stays bound to the session that authorized it.

use std::cell::RefCell;
use std::time::Duration;

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_crypto::Identity;
use rekindle_db::ratchet::{active_base_key, PeerAddress};
use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::Netsim;
use rekindle_transport::operations::{dm, friend::identity_rotation};
use rekindle_types::subscription_events::SubscriptionEvent;

use super::{held_group, presentations, ring};
use crate::harness::{eventually, SimNode};
use crate::pair::{is_accepted_friend, key};

thread_local! {
    static PARKED_ACK: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn is_parked_ack(datagram: &[u8]) -> bool {
    PARKED_ACK.with_borrow(|parked| parked == datagram)
}

async fn park_confirmation(
    sim: &Netsim,
    nodes: &[SimNode],
    group: &str,
) -> tokio::sync::oneshot::Sender<()> {
    let events = nodes[1].frontend_events();
    let (mut sealed, release) = nodes[1].host.hold_sealed_ring_ack();
    let call = ring(nodes, group).await;
    assert!(
        eventually(sim, Duration::from_secs(8), || {
            let ready = sealed.try_recv().is_ok_and(|datagram| {
                PARKED_ACK.with_borrow_mut(|parked| *parked = datagram);
                true
            });
            std::future::ready(ready)
        })
        .await
    );
    assert_eq!(presentations(&events, &call), 1);
    // A later attempt under the replacement session has different ciphertext.
    sim.hold_next_app_message(1, 0, is_parked_ack);
    release
}

async fn assert_revoked(sim: &Netsim, release: tokio::sync::oneshot::Sender<()>) {
    release.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    sim.quiesce().await;
    PARKED_ACK.with_borrow_mut(Vec::clear);
    assert!(!sim
        .trace()
        .entries()
        .iter()
        .any(|(node, entry)| { *node == 1 && entry == "selected AppMessage held to 0" }));
}

async fn active_binding(node: &SimNode, friend: &SimNode) -> [u8; 32] {
    let db = node.db.current().unwrap();
    let owner = hex::decode(key(node)).unwrap().try_into().unwrap();
    let peer = PeerAddress::sole_device(hex::decode(key(friend)).unwrap().try_into().unwrap());
    active_base_key(&db, &owner, &peer).await.unwrap().unwrap()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn accepting_identity_rotation_revokes_the_already_sealed_confirmation() {
    let (sim, nodes, group) = held_group(15651).await;
    let old = key(&nodes[0]);
    let peer = key(&nodes[1]);
    let events = nodes[1].frontend_events();
    let new = Identity::generate();
    let reviewed = hex::encode(new.public_key_bytes());
    let host = nodes[0].host.friend_host();
    let rotation = identity_rotation::rotation(
        &host.local_party().unwrap().identity,
        &new,
        &hex::decode(&peer).unwrap().try_into().unwrap(),
    );
    dm::send_to_peer(host.as_ref(), &peer, &DirectBody::IdentityRotated(rotation))
        .await
        .unwrap();
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            events.any(|event| matches!(event, SubscriptionEvent::IntentPending { .. }))
        })
        .await
    );
    let release = park_confirmation(&sim, &nodes, &group).await;
    nodes[1]
        .ok(IpcRequest::IdentityRotationAccept {
            public_key: old.clone(),
            new_key: reviewed.clone(),
        })
        .await;
    assert!(is_accepted_friend(&nodes[1], &reviewed).await);
    assert!(!is_accepted_friend(&nodes[1], &old).await);
    assert_revoked(&sim, release).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn committing_a_session_reset_revokes_the_sealed_confirmation_on_each_side() {
    use rekindle_types::intent::IntentKind;

    for requester in [0, 1] {
        let (sim, nodes, group) = held_group(15652 + requester as u64).await;
        let responder = 1 - requester;
        let events = nodes[responder].frontend_events();
        nodes[requester]
            .ok(IpcRequest::SessionResetStart {
                public_key: key(&nodes[responder]),
            })
            .await;
        assert!(
            eventually(&sim, Duration::from_secs(12), || async {
                events.any(|event| {
                    matches!(event, SubscriptionEvent::IntentPending { review, .. }
                if review.kind == IntentKind::AcceptSessionReset)
                })
            })
            .await
        );

        let release = park_confirmation(&sim, &nodes, &group).await;
        let before = active_binding(&nodes[1], &nodes[0]).await;
        nodes[responder]
            .call_held(IpcRequest::SessionResetAccept {
                public_key: key(&nodes[requester]),
            })
            .await
            .unwrap();
        assert!(
            eventually(&sim, Duration::from_secs(10), || async {
                active_binding(&nodes[1], &nodes[0]).await != before
            })
            .await
        );
        assert_revoked(&sim, release).await;
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn confirmation_retry_rechecks_the_binding_after_session_reset() {
    use rekindle_types::intent::IntentKind;

    let (sim, nodes, group) = held_group(15659).await;
    let events = nodes[1].frontend_events();
    nodes[0]
        .ok(IpcRequest::SessionResetStart {
            public_key: key(&nodes[1]),
        })
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(12), || async {
            events.any(|event| {
                matches!(event, SubscriptionEvent::IntentPending { review, .. }
                    if review.kind == IntentKind::AcceptSessionReset)
            })
        })
        .await
    );

    let (mut parked, retry) = sim.park_local_message_loss(1, 0, super::is_ack);
    let release = park_confirmation(&sim, &nodes, &group).await;
    release.send(()).unwrap();
    assert!(
        eventually(&sim, Duration::from_secs(3), || {
            std::future::ready(parked.try_recv().is_ok())
        })
        .await
    );
    let before = active_binding(&nodes[1], &nodes[0]).await;
    nodes[1]
        .call_held(IpcRequest::SessionResetAccept {
            public_key: key(&nodes[0]),
        })
        .await
        .unwrap();
    assert_ne!(active_binding(&nodes[1], &nodes[0]).await, before);
    assert_revoked(&sim, retry).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_fresh_friend_accept_revokes_the_sealed_confirmation_on_each_side() {
    use rekindle_transport::operations::prekeys::pick_bundle;

    for sender in [0, 1] {
        let (sim, nodes, group) = held_group(15657 + sender as u64).await;
        let receiver = 1 - sender;
        let from = nodes[sender].host.friend_host();
        let target = key(&nodes[receiver]);
        let profile = from.session().read().as_ref().unwrap().friends[&target]
            .dht_record_key
            .clone()
            .unwrap();
        let bundle = pick_bundle(from.as_ref(), &target, &profile).await.unwrap();
        let release = park_confirmation(&sim, &nodes, &group).await;
        let before = active_binding(&nodes[1], &nodes[0]).await;
        dm::send_friend_accept(from.as_ref(), &target, bundle)
            .await
            .unwrap();
        assert!(
            eventually(&sim, Duration::from_secs(10), || async {
                active_binding(&nodes[1], &nodes[0]).await != before
            })
            .await
        );
        assert_revoked(&sim, release).await;
    }
}
