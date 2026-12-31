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
    let events = receiver.frontend_events();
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn real_start_and_ingress_keep_the_selected_group_and_prefer_the_own_profile() {
    use rekindle_db::repo::group_dms;
    use rekindle_ipc::protocol::{friend, group_calls, GroupCallRequest, IpcRequest};
    use rekindle_types::subscription_events::{CallEvent, CallParticipant, SubscriptionEvent};

    let (sim, nodes, primary) = held_group(15655).await;
    let selected = super::review::copy_held_roster(&nodes, &primary, [37; 16]).await;
    let (caller, callee) = (key(&nodes[0]), key(&nodes[1]));
    let caller_host = nodes[0].host.friend_host();
    {
        let mut session = caller_host.session().write();
        let session = session.as_mut().unwrap();
        session.identity.display_name = "Caller profile".into();
        let mut conflicting = session.friends[&callee].clone();
        conflicting.public_key.clone_from(&caller);
        conflicting.nickname = Some("Conflicting self alias".into());
        session.friends.insert(caller.clone(), conflicting);
        let fingerprint =
            rekindle_crypto::identity::key_fingerprint(&hex::decode(&callee).unwrap());
        session.friends.get_mut(&callee).unwrap().nickname = Some(fingerprint);
    }
    nodes[1]
        .ask(friend::SetNickname {
            public_key: caller.clone(),
            nickname: Some("Caller's local alias".into()),
        })
        .await;
    let roster_name = "Callee in the selected roster";
    let (group, owner, peer) = (selected.clone(), caller.clone(), callee.clone());
    nodes[0]
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            let mut held = group_dms::get(conn, &owner, &group)?.unwrap();
            let member = held
                .roster
                .iter_mut()
                .find(|row| row.identity == peer)
                .unwrap();
            member.display_name = roster_name.into();
            group_dms::update_roster_epoch(conn, &owner, &group, &held.roster, held.epoch)
        })
        .await
        .unwrap();

    let (sending, receiving) = (nodes[0].frontend_events(), nodes[1].frontend_events());
    let call = nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::Start(
            group_calls::Start {
                group_id: selected.clone(),
                invitees: vec![callee.clone()],
                video: false,
            },
        )))
        .await
        .as_str()
        .unwrap()
        .to_owned();
    let row = |public_key: &str, display_name: &str, is_self| CallParticipant {
        public_key: public_key.into(),
        display_name: display_name.into(),
        is_self,
    };
    let started = [
        row(&caller, "Caller profile", true),
        row(&callee, roster_name, false),
    ];
    let incoming = [
        row(&caller, "Caller's local alias", false),
        row(&callee, "Bea", true),
    ];
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            sending.matching(|event| {
                matches!(event, SubscriptionEvent::Call(CallEvent::GroupStarted {
            call_id, group_id: Some(group), participants, ..
        }) if call_id == &call && group == &selected && participants == &started)
            }) == 1
                && receiving.matching(|event| {
                    matches!(event, SubscriptionEvent::Call(CallEvent::Incoming {
            call_id, group_id: Some(group), from, display_name, participants, ..
        }) if call_id == &call && group == &selected && from == &caller
            && display_name == "Caller's local alias" && participants == &incoming)
                }) == 1
        })
        .await
    );
    assert_eq!(presentations(&receiving, &call), 1);
    assert!(!nodes[2].host.owns_group_ring(&call).await);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn starting_on_a_conflicting_roster_cannot_ring_through_real_ingress() {
    use rekindle_db::repo::group_dms;
    use rekindle_ipc::protocol::{group_calls, GroupCallRequest, IpcRequest};

    let (sim, nodes, group) = held_group(15659).await;
    let (caller, recipient) = (key(&nodes[0]), key(&nodes[1]));
    let db = nodes[1].db.current().unwrap();
    let (owner, sender, selected) = (recipient.clone(), caller.clone(), group.clone());
    assert!(db
        .call(move |conn| {
            let mut local = group_dms::get(conn, &owner, &selected)?.unwrap();
            local.roster.retain(|member| member.identity != sender);
            group_dms::update_roster_epoch(conn, &owner, &selected, &local.roster, local.epoch)
        })
        .await
        .unwrap());
    let owner = hex::decode(&recipient).unwrap().try_into().unwrap();
    let peer = rekindle_db::ratchet::PeerAddress::sole_device(
        hex::decode(&caller).unwrap().try_into().unwrap(),
    );
    let digest = || rekindle_db::ratchet::record_digest(&db, &owner, &peer);
    let before = digest().await.unwrap();
    let events = nodes[1].frontend_events();
    let started = nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::Start(
            group_calls::Start {
                group_id: group,
                invitees: vec![recipient.clone()],
                video: false,
            },
        )))
        .await;
    let id = started.as_str().unwrap();
    assert!(
        eventually(&sim, Duration::from_secs(10), || async {
            if digest().await.unwrap() == before {
                return false;
            }
            let (owner, sender) = (recipient.clone(), caller.clone());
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
    assert!(!nodes[1].host.owns_group_ring(id).await);
}
