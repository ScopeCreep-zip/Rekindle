//! Direct reply and ingress admission for group ring offers.

use std::time::Duration;

use rekindle_ipc::protocol::{friend, group_calls, GroupCallRequest, IpcRequest};

use super::{eventually, held_group, key, presentations};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn uniform_offer_reply_bytes() {
    use rekindle_calls::group_ring::{canonical_roster, RingStart};
    use rekindle_codec::capnp_codec::direct::{DirectBody, DmFrame, DmTypeId, RingBinding};
    use rekindle_records::port::RouteClass;
    use rekindle_transport::operations::dm::{unwire, wire};
    use rekindle_types::presence::SessionStatus;
    let (sim, nodes, group) = held_group(15607).await;
    let receiver = nodes[1].frontend_events();
    let caller_key = key(&nodes[0]);
    let callee_key = key(&nodes[1]);
    let group_id = hex::decode(&group).unwrap().try_into().unwrap();
    let lookup = (caller_key.clone(), group.clone());
    let roster = nodes[0]
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::group_dms::get(conn, &lookup.0, &lookup.1))
        .await
        .unwrap()
        .unwrap()
        .roster;
    let host = nodes[0].host.friend_host();
    let node = host.node().unwrap();
    let target = node
        .import_route(&nodes[1].routes.own_blob(RouteClass::General).unwrap())
        .unwrap();
    let caller = node.caller();
    let create = |nonce: u8, delta: i64| {
        RingStart {
            group: group_id,
            initiator: caller_key.clone(),
            nonce: [nonce; 16],
            expires: host.clock().now_ms_i64() + delta,
            kind: 0,
            invitees: vec![callee_key.clone()],
            roster: canonical_roster(&roster),
        }
        .offer(0)
        .unwrap()
    };
    let send = |datagram| caller.call_direct(&target, datagram);

    let first = create(1, 32_000);
    let first_id = first.binding.call_id.clone();
    let bytes = rekindle_transport::operations::dm::ring::seal(
        host.as_ref(),
        &callee_key,
        &DirectBody::RingOffer(first),
    )
    .await
    .unwrap();
    let mut wrong_kind = DmFrame::decode(unwire(&bytes).unwrap()).unwrap();
    wrong_kind.type_id = DmTypeId::RingCancel;
    assert_eq!(
        send(wire(&wrong_kind).unwrap()).await.unwrap(),
        Vec::<u8>::new()
    );
    assert_eq!(presentations(&receiver, &first_id), 0);
    let allowed = send(bytes.clone()).await.unwrap();
    assert_eq!(allowed, Vec::<u8>::new());
    assert_eq!(send(bytes).await.unwrap(), allowed);
    assert!(
        eventually(&sim, Duration::from_secs(6), || async {
            presentations(&receiver, &first_id) == 1
        })
        .await
    );

    for (nonce, delta) in [(2, -1), (3, 61_000), (4, 32_000), (5, 32_000)] {
        let mut denied = create(nonce, delta);
        if nonce == 4 {
            denied.binding.initiator_generation = [9; 16];
            denied
                .roster
                .iter_mut()
                .find(|member| member.identity == caller_key)
                .unwrap()
                .membership_generation = [9; 16];
        }
        if nonce == 5 {
            denied.binding.group_id = [8; 16];
            let b = &mut denied.binding;
            b.call_id = RingBinding::committed_call_id(
                &b.call_nonce,
                b.expires_at_ms,
                &b.group_id,
                &b.initiator,
            );
        }
        let id = denied.binding.call_id.clone();
        let bytes = rekindle_transport::operations::dm::ring::seal(
            host.as_ref(),
            &callee_key,
            &DirectBody::RingOffer(denied),
        )
        .await
        .unwrap();
        assert_eq!(send(bytes).await.unwrap(), allowed);
        assert_eq!(presentations(&receiver, &id), 0);
    }

    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Invisible,
        })
        .await;
    for nonce in [6, 7] {
        let offer = create(nonce, 32_000);
        let id = offer.binding.call_id.clone();
        let bytes = rekindle_transport::operations::dm::ring::seal(
            host.as_ref(),
            &callee_key,
            &DirectBody::RingOffer(offer),
        )
        .await
        .unwrap();
        assert_eq!(send(bytes).await.unwrap(), allowed);
        if nonce == 7 {
            assert_eq!(presentations(&receiver, &id), 0);
        }
    }
    nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::MuteCaller(
            group_calls::MuteCaller {
                peer: caller_key.clone(),
                duration_ms: 60_000,
            },
        )))
        .await;
    let muted = create(8, 32_000);
    let id = muted.binding.call_id.clone();
    let bytes = rekindle_transport::operations::dm::ring::seal(
        host.as_ref(),
        &callee_key,
        &DirectBody::RingOffer(muted),
    )
    .await
    .unwrap();
    assert_eq!(send(bytes).await.unwrap(), allowed);
    assert_eq!(presentations(&receiver, &id), 0);

    let blocked_peer = key(&nodes[2]);
    let blocked_events = nodes[2].frontend_events();
    let blocked_target = node
        .import_route(&nodes[2].routes.own_blob(RouteClass::General).unwrap())
        .unwrap();
    let blocked_offer = RingStart {
        group: group_id,
        initiator: caller_key.clone(),
        nonce: [9; 16],
        expires: host.clock().now_ms_i64() + 32_000,
        kind: 0,
        invitees: vec![blocked_peer.clone()],
        roster: canonical_roster(&roster),
    }
    .offer(0)
    .unwrap();
    let blocked_id = blocked_offer.binding.call_id.clone();
    let blocked_bytes = rekindle_transport::operations::dm::ring::seal(
        host.as_ref(),
        &blocked_peer,
        &DirectBody::RingOffer(blocked_offer),
    )
    .await
    .unwrap();
    nodes[2]
        .ask(friend::Block {
            public_key: caller_key,
        })
        .await;
    assert_eq!(
        caller
            .call_direct(&blocked_target, blocked_bytes)
            .await
            .unwrap(),
        allowed
    );
    assert_eq!(presentations(&blocked_events, &blocked_id), 0);
}
