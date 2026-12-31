//! Transitions on real Hosts with routed ring traffic.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{
    DirectBody, DmFrame, DmTypeId, GroupCallParticipantLeft,
};
use rekindle_ipc::protocol::{friend, group_calls, presence, GroupCallRequest, IpcRequest};
use rekindle_netsim::Fault;
use rekindle_transport::operations::dm::ring as transport;
use rekindle_types::dto::group_ring::{GroupCallControl, GroupRingLegState};
use rekindle_types::presence::SessionStatus;
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

use super::{held_group, is_ack, presentations, ring, status};
use crate::harness::{eventually, Events, SimNode, PASSPHRASE};
use crate::pair::{befriend, key};

fn ended(events: &Events, id: &str) -> bool {
    events.any(|event| {
        matches!(
            event, SubscriptionEvent::Call(CallEvent::Ended { call_id, .. }) if call_id == id
        )
    })
}

fn missed(events: &Events, id: &str, leg: u8) -> usize {
    events.matching(|event| matches!(
        event, SubscriptionEvent::Call(CallEvent::GroupRingNotReached { call_id, leg_ordinal, .. })
            if call_id == id && *leg_ordinal == leg
    ))
}

async fn control(node: &SimNode, id: &str) -> Option<GroupCallControl> {
    node.host
        .group_call_snapshot(Some(id), None)
        .await
        .and_then(|snapshot| snapshot.control)
}

pub(super) async fn copy_held_roster(nodes: &[SimNode], from: &str, group: [u8; 16]) -> String {
    use rekindle_db::repo::group_dms;

    let group = hex::encode(group);
    for node in nodes {
        let from = from.to_owned();
        let to = group.clone();
        let owner = key(node);
        node.db
            .current()
            .unwrap()
            .call(move |conn| {
                let mut held = group_dms::get(conn, &owner, &from)?.unwrap();
                held.group_id = to;
                group_dms::insert(conn, &owner, &held)
            })
            .await
            .unwrap();
    }
    group
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn stalled_ack_egress_does_not_hold_ingress_or_deadlines() {
    let (sim, nodes, first_group) = held_group(15612).await;
    let initiator = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    let second_group = copy_held_roster(&nodes, &first_group, [8; 16]).await;
    let own_group = copy_held_roster(&nodes, &first_group, [9; 16]).await;

    let own = nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::Start(
            group_calls::Start {
                group_id: own_group,
                invitees: vec![key(&nodes[2])],
                video: false,
            },
        )))
        .await
        .as_str()
        .unwrap()
        .to_owned();
    tokio::time::sleep(Duration::from_secs(2)).await;

    sim.hold_next_app_message(1, 0, is_ack);
    let first = ring(&nodes, &first_group).await;
    assert!(
        eventually(&sim, Duration::from_secs(12), || async {
            presentations(&bea, &first) == 1
                && presentations(&cat, &first) == 1
                && sim
                    .trace()
                    .entries()
                    .iter()
                    .any(|(node, entry)| *node == 1 && entry == "selected AppCall held to 0")
        })
        .await
    );
    sim.quiesce().await;
    let second = ring(&nodes, &second_group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&bea, &second) == 1
        })
        .await
    );

    nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: first.clone(),
            },
        )))
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            ended(&initiator, &first) && ended(&bea, &first) && ended(&cat, &first)
        })
        .await
    );
    assert!(
        eventually(&sim, Duration::from_secs(32), || async {
            missed(&bea, &own, 0) == 1
        })
        .await
    );
    assert_eq!(
        status(&nodes[1], &own).await.legs[0].state,
        GroupRingLegState::NotReached
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn no_ring_subscriber_leaves_the_callers_leg_unconfirmed() {
    let (sim, nodes, group) = held_group(15613).await;
    let caller = nodes[0].frontend_events();
    let _cat = nodes[2].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(35), || async {
            missed(&caller, &id, 0) == 1
        })
        .await
    );
    assert!(!nodes[1].host.owns_group_ring(&id).await);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::NotReached
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_reoffer_presents_and_acknowledges_after_a_subscriber_attaches() {
    let (sim, nodes, group) = held_group(15617).await;
    let caller = nodes[0].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            let owner = key(&nodes[1]);
            nodes[1]
                .db
                .current()
                .unwrap()
                .call(move |conn| rekindle_db::repo::group_ring::next_prune(conn, &owner, 60_000))
                .await
                .unwrap()
                .is_some()
        })
        .await
    );
    assert!(!nodes[1].host.owns_group_ring(&id).await);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Pending
    );

    let callee = nodes[1].frontend_events();
    assert!(
        eventually(&sim, Duration::from_secs(20), || async {
            status(&nodes[0], &id).await.legs[0].state == GroupRingLegState::Confirmed
        })
        .await
    );
    sim.quiesce().await;
    assert_eq!(presentations(&callee, &id), 1);
    assert_eq!(caller.matching(|event| matches!(
        event, SubscriptionEvent::Call(CallEvent::GroupRingConfirmed { call_id, leg_ordinal: 0, .. })
            if call_id == &id
    )), 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_suppressed_leg_recovered_on_unlock_reaches_its_original_deadline() {
    let (sim, nodes, group) = held_group(15614).await;
    nodes[0]
        .ask(friend::Remove {
            public_key: key(&nodes[1]),
        })
        .await;
    let id = ring(&nodes, &group).await;
    let expires = status(&nodes[0], &id).await.expires_at_ms;
    nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    let caller = nodes[0].frontend_events();
    nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
            identity: key(&nodes[0]),
            proof: rekindle_types::unlock::UnlockProof::Passphrase(PASSPHRASE.into()),
        }))
        .await;
    let recovered = status(&nodes[0], &id).await;
    assert_eq!(recovered.expires_at_ms, expires);
    assert_eq!(recovered.legs.len(), 2);
    assert_eq!(recovered.legs[0].state, GroupRingLegState::Pending);
    let stored = || {
        let db = nodes[0].db.current().unwrap();
        let (owner, call) = (key(&nodes[0]), id.clone());
        async move {
            db.call(move |conn| {
                rekindle_db::test_support::group_ring::count_suppressed(conn, &owner, &call)
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(stored().await, 1);
    assert!(
        eventually(&sim, Duration::from_secs(35), || async {
            missed(&caller, &id, 0) == 1
        })
        .await
    );
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::NotReached
    );
    assert!(
        eventually(&sim, Duration::from_secs(3), || async {
            stored().await == 0
        })
        .await
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn deliberate_join_confirms_and_announces_both_ways_and_leave_is_relayed() {
    let (sim, nodes, group) = held_group(15615).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Invisible,
        })
        .await;
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(10), || async {
            presentations(&bea, &id) == 1 && presentations(&cat, &id) == 1
        })
        .await
    );
    assert_eq!(
        control(&nodes[0], &id).await,
        Some(GroupCallControl::Cancel)
    );
    assert_eq!(control(&nodes[1], &id).await, Some(GroupCallControl::Join));
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Pending
    );

    for node in &nodes[1..] {
        node.ok(IpcRequest::GroupCall(GroupCallRequest::Join(
            group_calls::Join {
                call_id: id.clone(),
            },
        )))
        .await;
    }
    let joined = |events: &Events, peer: &str| {
        events.matching(|event| matches!(
        event, SubscriptionEvent::Call(CallEvent::ParticipantJoined { call_id, participant_pubkey })
            if call_id == &id && participant_pubkey == peer
    ))
    };
    assert!(
        eventually(&sim, Duration::from_secs(10), || async {
            joined(&bea, &key(&nodes[2])) == 1 && joined(&cat, &key(&nodes[1])) == 1
        })
        .await
    );
    assert_eq!(control(&nodes[0], &id).await, Some(GroupCallControl::Leave));
    assert_eq!(control(&nodes[1], &id).await, Some(GroupCallControl::Leave));
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Confirmed
    );

    tokio::time::sleep(Duration::from_secs(32)).await;
    assert_eq!(missed(&caller, &id, 0), 0);
    nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
    for events in [&caller, &cat] {
        assert!(eventually(&sim, Duration::from_secs(10), || async {
            events.any(|event| matches!(
                event, SubscriptionEvent::Call(CallEvent::ParticipantLeft { call_id, participant_pubkey, .. })
                    if call_id == &id && participant_pubkey == &key(&nodes[1])
            ))
        }).await);
    }
    assert!(nodes[0].host.owns_group_ring(&id).await);
    sim.fault(Fault::DropNextApp {
        from: 0,
        to: 1,
        matches: |datagram| {
            rekindle_transport::operations::dm::unwire(datagram)
                .and_then(|bytes| DmFrame::decode(bytes).ok())
                .is_some_and(|frame| frame.type_id == DmTypeId::GroupCallParticipantLeft)
        },
    });
    nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(10), || async {
            ended(&cat, &id)
                && sim
                    .trace()
                    .entries()
                    .iter()
                    .any(|(_, entry)| entry == "selected AppMessage lost to 1")
        })
        .await
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn decline_updates_the_leg_strip_and_a_forged_end_does_not_close_a_ring() {
    let (sim, nodes, group) = held_group(15616).await;
    befriend(&sim, &nodes[2], &nodes[1]).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    let _cat = nodes[2].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(10), || async {
            presentations(&bea, &id) == 1
        })
        .await
    );

    let sender = nodes[2].host.friend_host();
    let peer = key(&nodes[1]);
    let forged = DirectBody::GroupCallParticipantLeft(GroupCallParticipantLeft {
        transition_seq: 2,
        call_id: id.clone(),
        participant_pubkey: key(&nodes[0]),
        reason: String::new(),
    });
    let route = transport::general_route(sender.as_ref(), &peer)
        .await
        .unwrap();
    let datagram = transport::seal(sender.as_ref(), &peer, &forged)
        .await
        .unwrap();
    assert!(route.statement(datagram).await);
    tokio::time::sleep(Duration::from_secs(1)).await;
    sim.quiesce().await;
    assert!(nodes[1].host.owns_group_ring(&id).await);
    assert!(!ended(&bea, &id));

    nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::Decline(
            group_calls::Decline {
                call_id: id.clone(),
            },
        )))
        .await;
    assert!(eventually(&sim, Duration::from_secs(10), || async {
        caller.any(|event| matches!(
            event, SubscriptionEvent::Call(CallEvent::GroupRingWithdrawn { call_id, leg_ordinal: 0, .. })
                if call_id == &id
        ))
    }).await);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Withdrawn
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn committed_revocations_stop_a_sealed_ack_before_dispatch() {
    use rekindle_ipc::protocol::group_dm;

    for (seed, change) in ["status", "mute", "block", "roster", "cancel", "end"]
        .into_iter()
        .enumerate()
    {
        let (sim, nodes, group) = held_group(15630 + seed as u64).await;
        let callee = nodes[1].frontend_events();
        let (mut sealed, release) = nodes[1].host.hold_sealed_ring_ack();
        let id = ring(&nodes, &group).await;
        assert!(
            eventually(&sim, Duration::from_secs(10), || std::future::ready(
                sealed.try_recv().is_ok()
            ))
            .await,
            "{change}: the ack was never sealed"
        );
        assert_eq!(presentations(&callee, &id), 1);
        sim.hold_next_app_message(1, 0, is_ack);

        let (target, request) = match change {
            "status" => (
                1,
                IpcRequest::from(presence::Set {
                    status: SessionStatus::Invisible,
                }),
            ),
            "mute" => (
                1,
                IpcRequest::GroupCall(GroupCallRequest::MuteCaller(group_calls::MuteCaller {
                    peer: key(&nodes[0]),
                    duration_ms: 60_000,
                })),
            ),
            "block" => (
                1,
                IpcRequest::from(friend::Block {
                    public_key: key(&nodes[0]),
                }),
            ),
            "roster" => (
                2,
                IpcRequest::from(group_dm::Leave {
                    group_id: group.clone(),
                }),
            ),
            "cancel" => (
                0,
                IpcRequest::GroupCall(GroupCallRequest::End(group_calls::End {
                    call_id: id.clone(),
                })),
            ),
            "end" => (
                1,
                IpcRequest::GroupCall(GroupCallRequest::End(group_calls::End {
                    call_id: id.clone(),
                })),
            ),
            _ => unreachable!(),
        };
        nodes[target].ok(request).await;
        if change == "cancel" {
            assert!(
                eventually(&sim, Duration::from_secs(8), || async {
                    ended(&callee, &id)
                })
                .await
            );
        }
        if change == "roster" {
            assert!(
                eventually(&sim, Duration::from_secs(10), || async {
                    crate::group_dm::view(&nodes[1], &group)
                        .await
                        .is_some_and(|view| {
                            !view
                                .members
                                .iter()
                                .any(|member| member.key == key(&nodes[2]))
                        })
                })
                .await
            );
        }
        release.send(()).unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        sim.quiesce().await;
        assert!(
            !sim.trace()
                .entries()
                .iter()
                .any(|(node, entry)| { *node == 1 && entry == "selected AppCall held to 0" }),
            "{change}: the revoked ack reached dispatch"
        );
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn visibility_flush_cannot_dispatch_before_the_presentation_commit() {
    use rekindle_db::test_support::group_ring::{
        is_presented, reject_presentation, restore_presentation,
    };

    let (sim, nodes, group) = held_group(15646).await;
    let callee = nodes[1].frontend_events();
    let db = nodes[1].db.current().unwrap();
    db.call(|conn| reject_presentation(conn)).await.unwrap();
    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Invisible,
        })
        .await;
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&callee, &id) == 1 && nodes[1].host.owns_group_ring(&id).await
        })
        .await
    );

    let (mut sealed, release) = nodes[1].host.hold_sealed_ring_ack();
    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Online,
        })
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    sim.quiesce().await;
    assert!(matches!(
        sealed.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
    ));

    db.call(|conn| restore_presentation(conn)).await.unwrap();
    assert!(
        eventually(&sim, Duration::from_secs(15), || std::future::ready(
            sealed.try_recv().is_ok()
        ))
        .await
    );
    let (owner, call) = (key(&nodes[1]), id.clone());
    assert!(db
        .call(move |conn| is_presented(conn, &owner, &call))
        .await
        .unwrap());
    release.send(()).unwrap();
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            status(&nodes[0], &id).await.legs[0].state == GroupRingLegState::Confirmed
        })
        .await
    );
    assert_eq!(presentations(&callee, &id), 1);
}
