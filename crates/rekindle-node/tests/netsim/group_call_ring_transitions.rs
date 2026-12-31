//! Group ring transaction regressions on real ratcheted delivery.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmFrame, DmTypeId, GroupCallMember};
use rekindle_ipc::protocol::{friend, group_calls, GroupCallRequest, IpcRequest};
use rekindle_netsim::Fault;
use rekindle_transport::operations::dm::{self, ring as transport};
use rekindle_types::dto::group_ring::GroupRingLegState;
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

use super::{held_group, presentations, ring, status};
use crate::harness::{eventually, Events, SimNode, PASSPHRASE};
use crate::pair::key;

fn has_kind(bytes: &[u8], kind: DmTypeId) -> bool {
    dm::unwire(bytes)
        .and_then(|bytes| DmFrame::decode(bytes).ok())
        .is_some_and(|frame| frame.type_id == kind)
}

fn joined(events: &Events, id: &str, member: &str) -> usize {
    events.matching(|event| {
        matches!(event,
        SubscriptionEvent::Call(CallEvent::ParticipantJoined { call_id, participant_pubkey })
            if call_id == id && participant_pubkey == member)
    })
}

fn left(events: &Events, id: &str, member: &str) -> usize {
    events.matching(|event| {
        matches!(event,
        SubscriptionEvent::Call(CallEvent::ParticipantLeft { call_id, participant_pubkey, .. })
            if call_id == id && participant_pubkey == member)
    })
}

async fn join(node: &SimNode, id: &str) {
    node.ok(IpcRequest::GroupCall(GroupCallRequest::Join(
        group_calls::Join {
            call_id: id.to_owned(),
        },
    )))
    .await;
}

async fn seal_join(
    from: &SimNode,
    to: &SimNode,
    id: &str,
    participant: String,
    relay: bool,
) -> (transport::RingRoute, Vec<u8>) {
    let host = from.host.friend_host();
    let peer = key(to);
    let body = GroupCallMember {
        joined_at_ms: if relay { 0 } else { host.clock().now_ms_i64() },
        call_id: id.to_owned(),
        pubkey: participant,
        transition_seq: 1,
    };
    let body = if relay {
        DirectBody::GroupCallParticipantJoined(body)
    } else {
        DirectBody::GroupCallAccept(body)
    };
    let route = transport::general_route(host.as_ref(), &peer)
        .await
        .unwrap();
    let bytes = transport::seal(host.as_ref(), &peer, &body).await.unwrap();
    (route, bytes)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn authenticated_leave_before_accept_keeps_the_leg_left() {
    let (sim, nodes, group) = held_group(15642).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&bea, &id) == 1 && presentations(&cat, &id) == 1
        })
        .await
    );
    join(&nodes[2], &id).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            joined(&caller, &id, &key(&nodes[2])) == 1
        })
        .await
    );
    let member = key(&nodes[1]);
    let (accept_route, accept) = seal_join(&nodes[1], &nodes[0], &id, member.clone(), false).await;
    // Every Accept of Bea's is lost until she has left: her outbox sends it
    // again within half a second, and one that arrived would be a join the
    // caller rightly shows.
    sim.fault(Fault::DropApps {
        from: 1,
        to: 0,
        matches: Some(|bytes| has_kind(bytes, DmTypeId::GroupCallAccept)),
    });
    join(&nodes[1], &id).await;
    assert!(
        eventually(&sim, Duration::from_secs(6), || async {
            sim.trace()
                .entries()
                .iter()
                .any(|(node, line)| *node == 1 && line == "selected AppMessage lost to 0")
        })
        .await
    );
    nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            left(&caller, &id, &member) == 1 && left(&cat, &id, &member) == 1
        })
        .await
    );
    // Her leave discarded her Accept's work; the copy sealed above now
    // arrives late, after the leave.
    sim.fault(Fault::DropApps {
        from: 1,
        to: 0,
        matches: None,
    });
    let (relay_route, relay) = seal_join(&nodes[0], &nodes[2], &id, member.clone(), true).await;
    assert!(accept_route.statement(accept).await);
    assert!(relay_route.statement(relay).await);
    tokio::time::sleep(Duration::from_secs(2)).await;
    sim.quiesce().await;
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Withdrawn
    );
    for events in [&caller, &cat] {
        assert_eq!(joined(events, &id, &member), 0);
        assert_eq!(left(events, &id, &member), 1);
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn lost_participant_join_and_leave_notices_are_retried() {
    let (sim, nodes, group) = held_group(15643).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&bea, &id) == 1 && presentations(&cat, &id) == 1
        })
        .await
    );
    join(&nodes[2], &id).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            joined(&caller, &id, &key(&nodes[2])) == 1
        })
        .await
    );

    let before = sim.trace().len();
    sim.fault(Fault::DropNextApp {
        from: 0,
        to: 2,
        matches: |bytes| has_kind(bytes, DmTypeId::GroupCallParticipantJoined),
    });
    let member = key(&nodes[1]);
    join(&nodes[1], &id).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            joined(&cat, &id, &member) == 1
        })
        .await
    );
    assert!(sim.trace().entries()[before..]
        .iter()
        .any(|(node, line)| { *node == 0 && line == "selected AppMessage lost to 2" }));

    let before = sim.trace().len();
    sim.fault(Fault::DropNextApp {
        from: 0,
        to: 2,
        matches: |bytes| has_kind(bytes, DmTypeId::GroupCallParticipantLeft),
    });
    nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            left(&cat, &id, &member) == 1
        })
        .await
    );
    assert!(sim.trace().entries()[before..]
        .iter()
        .any(|(node, line)| { *node == 0 && line == "selected AppMessage lost to 2" }));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn unlock_sweeps_suppressed_legs_that_expired_while_locked() {
    let (sim, nodes, group) = held_group(15644).await;
    let caller = &nodes[0];
    for member in &nodes[1..] {
        caller
            .ask(friend::Remove {
                public_key: key(member),
            })
            .await;
    }
    let id = ring(&nodes, &group).await;
    let count = || {
        let db = caller.db.current().unwrap();
        let (owner, id) = (key(caller), id.clone());
        async move {
            db.call(move |conn| {
                rekindle_db::test_support::group_ring::count_suppressed(conn, &owner, &id)
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(count().await, 2);
    caller
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    tokio::time::sleep(Duration::from_secs(33)).await;
    caller
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
            identity: key(caller),
            proof: rekindle_types::unlock::UnlockProof::Passphrase(PASSPHRASE.into()),
        }))
        .await;
    assert!(!caller.host.owns_group_ring(&id).await);
    assert!(
        eventually(&sim, Duration::from_secs(4), || async {
            count().await == 0
        })
        .await
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn accept_after_expiry_uses_the_callers_retry_grace() {
    use rekindle_types::presence::SessionStatus;

    let (sim, nodes, group) = held_group(15648).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    for node in &nodes[1..] {
        node.ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Invisible,
        })
        .await;
    }
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&bea, &id) == 1 && presentations(&cat, &id) == 1
        })
        .await
    );
    let expiry = status(&nodes[0], &id).await.expires_at_ms;
    let clock = nodes[0].host.friend_host();
    tokio::time::sleep(Duration::from_millis(
        (expiry - clock.clock().now_ms_i64() - 3_000)
            .try_into()
            .unwrap(),
    ))
    .await;
    sim.fault(Fault::MessageDelays {
        node: 0,
        extra: Some(Duration::from_secs(5)),
    });
    join(&nodes[1], &id).await;
    // Let the pump deliver on its own so observing a boundary does not
    // also drain messages scheduled for later in the grace window.
    let poll = Duration::from_millis(25);
    tokio::time::timeout(Duration::from_secs(4), async {
        while !caller.any(|event| {
            matches!(event, SubscriptionEvent::Call(CallEvent::GroupRingNotReached {
            call_id, leg_ordinal: 0, ..
        }) if call_id == &id)
        }) {
            tokio::time::sleep(poll).await;
        }
    })
    .await
    .expect("the first leg reached the ring deadline");
    assert!(nodes[2]
        .call(IpcRequest::GroupCall(GroupCallRequest::Join(
            group_calls::Join {
                call_id: id.clone(),
            }
        )))
        .await
        .is_err());

    sim.fault(Fault::MessageDelays {
        node: 0,
        extra: None,
    });
    let grace = i64::try_from(rekindle_outbox::SIGNALING_T2.as_millis()).unwrap();
    let grace_end = expiry + grace;
    let remaining = grace_end - clock.clock().now_ms_i64();
    let bea_key = key(&nodes[1]);
    tokio::time::timeout(
        Duration::from_millis(remaining.try_into().unwrap()),
        async {
            while joined(&caller, &id, &bea_key) != 1 {
                tokio::time::sleep(poll).await;
            }
        },
    )
    .await
    .expect("the caller honored the first Accept within its retry grace");
    assert!(clock.clock().now_ms_i64() < grace_end);
    let after_grace = expiry + grace + 1;
    let remaining = after_grace
        .saturating_sub(clock.clock().now_ms_i64())
        .max(0);
    tokio::time::sleep(Duration::from_millis(remaining.try_into().unwrap())).await;
    assert!(clock.clock().now_ms_i64() > expiry + grace);
    let host = nodes[2].host.friend_host();
    let owner = key(&nodes[0]);
    let peer = key(&nodes[2]);
    let db = nodes[0].db.current().unwrap();
    let owner_key = hex::decode(&owner).unwrap().try_into().unwrap();
    let address = rekindle_db::ratchet::PeerAddress::sole_device(
        hex::decode(&peer).unwrap().try_into().unwrap(),
    );
    let digest = || rekindle_db::ratchet::record_digest(&db, &owner_key, &address);
    for joined_at_ms in [expiry - 1, after_grace] {
        let before = digest().await.unwrap();
        let accept = DirectBody::GroupCallAccept(GroupCallMember {
            joined_at_ms,
            call_id: id.clone(),
            pubkey: peer.clone(),
            transition_seq: 1,
        });
        let route = transport::general_route(host.as_ref(), &owner)
            .await
            .unwrap();
        let bytes = transport::seal(host.as_ref(), &owner, &accept)
            .await
            .unwrap();
        assert!(route.statement(bytes).await);
        assert!(
            eventually(&sim, Duration::from_secs(4), || async {
                if digest().await.unwrap() == before {
                    return false;
                }
                let (owner, peer) = (owner.clone(), peer.clone());
                db.call(move |conn| {
                    rekindle_db::test_support::group_ring::count_unprocessed_offers(
                        conn,
                        &owner,
                        &peer,
                        DmTypeId::GroupCallAccept.as_u16(),
                    )
                })
                .await
                .unwrap()
                    == 0
            })
            .await
        );
    }
    assert_eq!(joined(&caller, &id, &key(&nodes[2])), 0);
    let leg_states = status(&nodes[0], &id).await.legs;
    assert_eq!(leg_states[0].state, GroupRingLegState::Confirmed);
    assert_eq!(leg_states[1].state, GroupRingLegState::NotReached);

    nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            bea.any(|event| {
                matches!(event, SubscriptionEvent::Call(CallEvent::Ended {
            call_id, ..
        }) if call_id == &id)
            })
        })
        .await
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn participant_notice_retry_rechecks_the_call_after_end() {
    let (sim, nodes, group) = held_group(15660).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&bea, &id) == 1 && presentations(&cat, &id) == 1
        })
        .await
    );
    join(&nodes[1], &id).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            joined(&caller, &id, &key(&nodes[1])) == 1
        })
        .await
    );
    let is_join = |bytes: &[u8]| has_kind(bytes, DmTypeId::GroupCallParticipantJoined);
    let (mut parked, retry) = sim.park_local_message_loss(0, 1, is_join);
    sim.hold_next_app_message(0, 1, is_join);
    join(&nodes[2], &id).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || {
            std::future::ready(parked.try_recv().is_ok())
        })
        .await
    );
    nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
    assert!(!nodes[0].host.owns_group_ring(&id).await);
    retry.send(()).unwrap();
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            bea.any(|event| {
                matches!(event, SubscriptionEvent::Call(CallEvent::Ended { call_id, .. })
                    if call_id == &id)
            })
        })
        .await
    );
    assert!(!sim
        .trace()
        .entries()
        .iter()
        .any(|(node, entry)| *node == 0 && entry == "selected AppMessage held to 1"));
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ending_or_invalidating_a_call_retires_all_pending_participant_controls() {
    use rekindle_ipc::protocol::group_dm;

    for invalidate in [false, true] {
        let (sim, nodes, group) = held_group(15649 + u64::from(invalidate)).await;
        let caller = nodes[0].frontend_events();
        let bea = nodes[1].frontend_events();
        let cat = nodes[2].frontend_events();
        let id = ring(&nodes, &group).await;
        assert!(
            eventually(&sim, Duration::from_secs(8), || async {
                presentations(&bea, &id) == 1 && presentations(&cat, &id) == 1
            })
            .await
        );
        for node in &nodes[1..] {
            join(node, &id).await;
        }
        assert!(
            eventually(&sim, Duration::from_secs(8), || async {
                joined(&caller, &id, &key(&nodes[1])) == 1
                    && joined(&caller, &id, &key(&nodes[2])) == 1
            })
            .await
        );
        let controls = || {
            let (db, owner, scope) = (
                nodes[0].db.current().unwrap(),
                key(&nodes[0]),
                format!("signaling:{id}:"),
            );
            async move {
                db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &scope))
                    .await
                    .unwrap()
                    .into_iter()
                    .filter_map(|row| {
                        row.client_id
                            .starts_with("ring:control:")
                            .then_some(row.client_id)
                    })
                    .collect::<Vec<_>>()
            }
        };
        let pending = controls().await;
        assert_eq!(pending.len(), 2);
        assert!(pending.iter().all(|row| row.ends_with(":1")));
        if invalidate {
            nodes[1]
                .ask(group_dm::Leave {
                    group_id: group.clone(),
                })
                .await;
            assert!(
                eventually(&sim, Duration::from_secs(12), || async {
                    crate::group_dm::view(&nodes[0], &group)
                        .await
                        .is_some_and(|view| {
                            !view
                                .members
                                .iter()
                                .any(|member| member.key == key(&nodes[1]))
                        })
                })
                .await
            );
            assert_eq!(controls().await.len(), 0);
        } else {
            nodes[0]
                .ok(IpcRequest::GroupCall(GroupCallRequest::End(
                    group_calls::End {
                        call_id: id.clone(),
                    },
                )))
                .await;
            let terminal = controls().await;
            assert_eq!(terminal.len(), 2);
            assert!(terminal.iter().all(|row| row.ends_with(":2")));
        }
        let before = sim.trace().entries().len();
        for peer in [1, 2] {
            sim.hold_next_app_message(0, peer, |bytes| {
                has_kind(bytes, DmTypeId::GroupCallParticipantJoined)
            });
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
        sim.quiesce().await;
        assert!(!sim.trace().entries()[before..].iter().any(|(node, line)| {
            *node == 0
                && (line == "selected AppMessage held to 1"
                    || line == "selected AppMessage held to 2")
        }));
    }
}
