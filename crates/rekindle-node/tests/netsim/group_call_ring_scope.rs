//! Verified roster admission on the wire.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId};
use rekindle_transport::operations::dm::ring as transport;

use super::{held_group, presentations};
use crate::harness::eventually;
use crate::pair::{befriend, key};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn real_ratchet_ingress_refuses_an_authenticated_off_roster_caller() {
    use rekindle_calls::group_ring::{canonical_roster, RingStart};
    use rekindle_db::repo::group_dms;

    let (sim, nodes, group) = held_group(15641).await;
    befriend(&sim, &nodes[2], &nodes[1]).await;
    let receiver = &nodes[1];
    let forger = &nodes[2];
    let caller = key(forger);
    let peer = key(receiver);
    let db = receiver.db.current().unwrap();
    let original = db
        .call({
            let (group, peer) = (group.clone(), peer.clone());
            move |conn| group_dms::get(conn, &peer, &group)
        })
        .await
        .unwrap()
        .unwrap();
    let mut local = original.clone();
    local.roster.retain(|member| member.identity != caller);
    db.call({
        let peer = peer.clone();
        move |conn| {
            group_dms::update_roster_epoch(conn, &peer, &local.group_id, &local.roster, local.epoch)
        }
    })
    .await
    .unwrap();
    let owner_key = hex::decode(&peer).unwrap().try_into().unwrap();
    let address = rekindle_db::ratchet::PeerAddress::sole_device(
        hex::decode(&caller).unwrap().try_into().unwrap(),
    );
    let digest = || rekindle_db::ratchet::record_digest(&db, &owner_key, &address);
    let before = digest().await.unwrap();
    let sender = forger.host.friend_host();
    let body = DirectBody::RingOffer(
        RingStart {
            group: hex::decode(&group).unwrap().try_into().unwrap(),
            initiator: caller.clone(),
            nonce: [41; 16],
            expires: sender.clock().now_ms_i64() + 30_000,
            kind: 0,
            invitees: vec![peer.clone()],
            roster: canonical_roster(&original.roster),
        }
        .offer(0)
        .unwrap(),
    );
    let DirectBody::RingOffer(offer) = &body else {
        unreachable!()
    };
    let id = &offer.binding.call_id;
    let events = receiver.events().await;
    let sealed = transport::seal(sender.as_ref(), &peer, &body)
        .await
        .unwrap();
    let send = |bytes| {
        let (sender, peer) = (sender.clone(), peer.clone());
        async move {
            let route = transport::general_route(sender.as_ref(), &peer)
                .await
                .unwrap();
            assert_eq!(route.call(sender.as_ref(), bytes).await, "received");
        }
    };
    send(sealed.clone()).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            if digest().await.unwrap() == before {
                return false;
            }
            let (owner, sender) = (peer.clone(), caller.clone());
            db.call(move |conn| {
                rekindle_db::test_support::group_ring::count_unprocessed_offers(
                    conn,
                    &owner,
                    &sender,
                    DmTypeId::RingOffer.as_u16(),
                )
            })
            .await
            .unwrap()
                == 0
        })
        .await
    );
    assert_eq!(presentations(&events, id), 0);
    assert!(!receiver.host.owns_group_ring(id).await);

    // The rejected offer still consumed its authenticated ratchet message.
    db.call({
        let peer = peer.clone();
        move |conn| {
            group_dms::update_roster_epoch(
                conn,
                &peer,
                &original.group_id,
                &original.roster,
                original.epoch,
            )
        }
    })
    .await
    .unwrap();
    send(sealed).await;
    sim.quiesce().await;
    assert_eq!(presentations(&events, id), 0);
    assert!(!receiver.host.owns_group_ring(id).await);
    let resealed = transport::seal(sender.as_ref(), &peer, &body)
        .await
        .unwrap();
    send(resealed).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&events, id) == 1 && receiver.host.owns_group_ring(id).await
        })
        .await
    );
}
