//! Verified rings through the daemon and the held-group Host.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DmFrame, DmTypeId};
use rekindle_ipc::protocol::{friend, group_calls, group_dm, GroupCallRequest, IpcRequest};
use rekindle_netsim::{Fault, Netsim};
use rekindle_types::dto::group_ring::{GroupRingLegState, GroupRingStatus};
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

use crate::group_dm::view;
use crate::harness::{eventually, start_with, Events, SimNode};
use crate::pair::{befriend, key, LIMIT};
use crate::shell_node::SimMode;

impl SimNode {
    /// The direct frontend accepts every handoff, including incoming rings.
    pub fn frontend_events(&self) -> Events {
        crate::harness::collect_events(self.host.simulated_frontend_events())
    }
}

async fn held_group(seed: u64) -> (Netsim, Vec<SimNode>, String) {
    let (sim, mut nodes) = start_with(3, seed, &|index| {
        (
            if index == 1 {
                SimMode::Shell
            } else {
                SimMode::Daemon
            },
            None,
        )
    })
    .await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let group = nodes[0]
        .ask(group_dm::Create {
            name: "Raid".into(),
            members: vec![key(&nodes[1]), key(&nodes[2])],
            origin_peer: None,
        })
        .await;
    for node in &nodes[1..] {
        assert!(
            eventually(&sim, LIMIT, || async {
                view(node, &group).await.is_some_and(|v| v.pending)
            })
            .await
        );
        node.ask(group_dm::Accept {
            group_id: group.clone(),
        })
        .await;
    }
    (sim, nodes, group)
}

async fn ring(nodes: &[SimNode], group: &str) -> String {
    nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::Start(
            group_calls::Start {
                group_id: group.to_owned(),
                invitees: vec![key(&nodes[1]), key(&nodes[2])],
                video: false,
            },
        )))
        .await
        .as_str()
        .unwrap()
        .to_owned()
}

async fn status(node: &SimNode, call_id: &str) -> GroupRingStatus {
    let data = node
        .ok(IpcRequest::GroupCall(GroupCallRequest::Status(
            group_calls::Status {
                call_id: call_id.to_owned(),
            },
        )))
        .await;
    serde_json::from_value(data).unwrap()
}

fn presentations(events: &Events, id: &str) -> usize {
    events.matching(|event| {
        matches!(
            event, SubscriptionEvent::Call(CallEvent::Incoming { call_id, .. }) if call_id == id
        )
    })
}

fn is_offer(datagram: &[u8]) -> bool {
    rekindle_transport::operations::dm::unwire(datagram).and_then(DmFrame::declared_ring_kind)
        == Some(DmTypeId::RingOffer)
}

fn is_ack(datagram: &[u8]) -> bool {
    rekindle_transport::operations::dm::unwire(datagram).and_then(DmFrame::declared_ring_kind)
        == Some(DmTypeId::RingAck)
}

async fn route_budget(node: &SimNode) -> rekindle_db::repo::route_budget::BudgetRow {
    use rekindle_db::repo::route_budget::{load, BudgetKind};
    let owner = key(node);
    node.db
        .current()
        .unwrap()
        .call(move |conn| load(conn, &owner, BudgetKind::Routes))
        .await
        .unwrap()
        .expect("the identity's saved route budget")
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn retries_recover_first_offer_first_ack_and_both_after_import_eviction() {
    use rekindle_records::port::RouteClass;
    for (seed, offer, ack, evict) in [
        (15611, true, false, false),
        (15612, false, true, false),
        (15613, true, true, true),
    ] {
        let (sim, nodes, group) = held_group(seed).await;
        let bea = nodes[1].frontend_events();
        let cat = nodes[2].frontend_events();
        if evict {
            crate::pair::talk(&sim, &nodes[0], &nodes[1], "warm the route").await;
            let blob = nodes[1].routes.own_blob(RouteClass::General).unwrap();
            let tag = rekindle_transport::route_trace::blob_tag(&blob);
            sim.fault(Fault::RemoteTestLost {
                importer: 0,
                owner: 1,
                class: RouteClass::General,
            });
            assert!(
                eventually(&sim, LIMIT, || async {
                    !crate::logs::logged(0, &["remote route import evicted", &tag]).is_empty()
                })
                .await
            );
        }
        let profile = crate::watch_fallback::profile_key(&nodes[1]).await;
        let count_reads = || {
            sim.app_gets_at(
                0,
                &profile,
                rekindle_protocol::dht::profile::SUBKEY_ROUTE_BLOB,
            )
        };
        let route_reads = count_reads();
        let from_trace = sim.trace().len();
        if offer {
            sim.fault(Fault::DropNextApp {
                from: 0,
                to: 1,
                matches: is_offer,
            });
        }
        if ack {
            sim.fault(Fault::DropNextApp {
                from: 1,
                to: 0,
                matches: is_ack,
            });
        }
        let id = ring(&nodes, &group).await;
        let deadline = Duration::from_secs(20);
        assert!(
            eventually(&sim, deadline, || async {
                status(&nodes[0], &id)
                    .await
                    .legs
                    .iter()
                    .all(|leg| leg.state == GroupRingLegState::Confirmed)
            })
            .await
        );
        assert_eq!(presentations(&bea, &id), 1);
        assert_eq!(presentations(&cat, &id), 1);
        let trace = sim.trace();
        let entries = &trace.entries()[from_trace..];
        assert_eq!(
            entries
                .iter()
                .any(|(_, e)| e == "selected AppCall lost to 1"),
            offer
        );
        assert_eq!(
            entries
                .iter()
                .any(|(_, e)| e == "selected AppCall lost to 0"),
            ack
        );
        assert!(count_reads().saturating_sub(route_reads) <= 1);
        assert!(!entries.iter().any(
            |(_, event)| event.starts_with("own route allocation starts")
                && event.contains("Media")
        ));
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_unanswered_leg_does_not_delay_the_other_or_present_twice() {
    let (sim, nodes, group) = held_group(15601).await;
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    let id = ring(&nodes, &group).await;
    let limit = Duration::from_secs(20);
    assert!(
        eventually(&sim, limit, || async {
            let s = status(&nodes[0], &id).await;
            s.legs[0].state == GroupRingLegState::Pending
                && s.legs[1].state == GroupRingLegState::Confirmed
                && presentations(&bea, &id) == 1
        })
        .await
    );
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 0,
    });
    assert!(
        eventually(&sim, limit, || async {
            status(&nodes[0], &id)
                .await
                .legs
                .iter()
                .all(|leg| leg.state == GroupRingLegState::Confirmed)
        })
        .await
    );
    assert_eq!(presentations(&bea, &id), 1);
    assert_eq!(presentations(&cat, &id), 1);
    for callee in [&bea, &cat] {
        assert_eq!(
            callee.matching(|event| matches!(
                event,
                SubscriptionEvent::Call(
                    CallEvent::GroupRingConfirmed { .. } | CallEvent::GroupRingNotReached { .. }
                )
            )),
            0
        );
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn timeout_only_on_budget_and_join_is_closed_at_expiry() {
    let (sim, nodes, group) = held_group(15602).await;
    let caller = nodes[0].frontend_events();
    let bea = nodes[1].frontend_events();
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    let id = ring(&nodes, &group).await;
    let missed = || {
        caller.matching(|event| matches!(
        event, SubscriptionEvent::Call(CallEvent::GroupRingNotReached { call_id, leg_ordinal: 0, .. }) if call_id == &id
    ))
    };
    assert!(
        eventually(&sim, Duration::from_secs(12), || async {
            presentations(&bea, &id) == 1
        })
        .await
    );
    assert_eq!(missed(), 0);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Pending
    );
    assert!(eventually(&sim, Duration::from_secs(35), || async { missed() == 1 }).await);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::NotReached
    );
    assert!(nodes[1]
        .call(IpcRequest::GroupCall(GroupCallRequest::Join(
            group_calls::Join {
                call_id: id.clone()
            }
        )))
        .await
        .is_err());
    assert_eq!(missed(), 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_group_ring_transport_reply_cannot_confirm_a_leg() {
    use rekindle_codec::capnp_codec::direct::{FrameBody, RatchetBody, RatchetHeader};

    let (sim, nodes, group) = held_group(15608).await;
    nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::MuteCaller(
            group_calls::MuteCaller {
                peer: key(&nodes[0]),
                duration_ms: 60_000,
            },
        )))
        .await;
    let wire = rekindle_transport::operations::dm::wire(&DmFrame {
        type_id: DmTypeId::RingAck,
        sender: hex::decode(key(&nodes[1])).unwrap().try_into().unwrap(),
        body: FrameBody::Ratchet(RatchetBody {
            header: RatchetHeader {
                dh: [0; 32],
                pn: 0,
                n: 0,
            },
            ciphertext: vec![0; 32],
        }),
    })
    .unwrap();
    sim.fault(Fault::ReplaceNextAppReply {
        from: 0,
        to: 1,
        matches: is_offer,
        reply: wire,
    });
    let caller = nodes[0].frontend_events();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(12), || async {
            sim.trace()
                .entries()
                .iter()
                .any(|(_, event)| event == "selected AppCall reply replaced from 1")
        })
        .await
    );
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Pending
    );
    let missed = || {
        caller.matching(|event| matches!(
            event, SubscriptionEvent::Call(CallEvent::GroupRingNotReached { call_id, leg_ordinal: 0, .. }) if call_id == &id
        ))
    };
    assert_eq!(missed(), 0);
    assert!(eventually(&sim, Duration::from_secs(35), || async { missed() == 1 }).await);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::NotReached
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn locally_suppressed_group_ring_uses_the_shared_deadline() {
    let (sim, nodes, group) = held_group(15609).await;
    let caller = nodes[0].frontend_events();
    let suppressed = nodes[1].frontend_events();
    let _cat = nodes[2].frontend_events();
    nodes[0]
        .ask(friend::Remove {
            public_key: key(&nodes[1]),
        })
        .await;
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(12), || async {
            let s = status(&nodes[0], &id).await;
            s.legs[0].state == GroupRingLegState::Pending
                && s.legs[1].state == GroupRingLegState::Confirmed
        })
        .await
    );
    let missed = || {
        caller.matching(|event| matches!(
            event, SubscriptionEvent::Call(CallEvent::GroupRingNotReached { call_id, leg_ordinal: 0, .. }) if call_id == &id
        ))
    };
    assert_eq!(missed(), 0);
    assert!(eventually(&sim, Duration::from_secs(35), || async { missed() == 1 }).await);
    assert_eq!(presentations(&suppressed, &id), 0);
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::NotReached
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ack_only_after_incoming_and_only_while_the_ring_is_live() {
    use rekindle_types::presence::SessionStatus;
    let (sim, nodes, group) = held_group(15603).await;
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Invisible,
        })
        .await;
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(15), || async {
            presentations(&bea, &id) == 1
                && presentations(&cat, &id) == 1
                && status(&nodes[0], &id).await.legs[1].state == GroupRingLegState::Confirmed
        })
        .await
    );
    assert_eq!(
        status(&nodes[0], &id).await.legs[0].state,
        GroupRingLegState::Pending
    );
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 1000,
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    sim.quiesce().await;
    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Online,
        })
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(15), || async {
            status(&nodes[0], &id).await.legs[0].state == GroupRingLegState::Confirmed
        })
        .await
    );
    assert_eq!(presentations(&bea, &id), 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn ingress_gate_parity_for_muted_group_rings() {
    let (sim, nodes, group) = held_group(15604).await;
    let bea = nodes[1].frontend_events();
    let cat = nodes[2].frontend_events();
    for node in &nodes[1..] {
        node.ok(IpcRequest::GroupCall(GroupCallRequest::MuteCaller(
            group_calls::MuteCaller {
                peer: key(&nodes[0]),
                duration_ms: 60_000,
            },
        )))
        .await;
    }
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(35), || async {
            status(&nodes[0], &id)
                .await
                .legs
                .iter()
                .all(|leg| leg.state == GroupRingLegState::NotReached)
        })
        .await
    );
    assert_eq!(presentations(&bea, &id), 0);
    assert_eq!(presentations(&cat, &id), 0);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn simultaneous_group_ring_converges_on_the_larger_handle() {
    let (sim, nodes, group) = held_group(15605).await;
    let _first = nodes[0].frontend_events();
    let _second = nodes[1].frontend_events();
    befriend(&sim, &nodes[1], &nodes[2]).await;
    let start = |index: usize, invitees: Vec<String>| {
        nodes[index].ok(IpcRequest::GroupCall(GroupCallRequest::Start(
            group_calls::Start {
                group_id: group.clone(),
                invitees,
                video: false,
            },
        )))
    };
    let (a, b) = tokio::join!(
        start(0, vec![key(&nodes[1]), key(&nodes[2])]),
        start(1, vec![key(&nodes[0]), key(&nodes[2])]),
    );
    let a = a.as_str().unwrap();
    let b = b.as_str().unwrap();
    assert_ne!(a, b);
    let (winner, loser) = if a > b {
        ((0, a), (1, b))
    } else {
        ((1, b), (0, a))
    };
    assert!(
        eventually(&sim, Duration::from_secs(20), || async {
            nodes[loser.0]
                .host
                .group_ring_status(Some(loser.1), None)
                .await
                .is_none()
                && nodes[winner.0]
                    .host
                    .group_ring_status(Some(winner.1), None)
                    .await
                    .is_some()
                && nodes[loser.0].host.owns_group_ring(winner.1).await
        })
        .await
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn reoffer_is_not_route_death_evidence() {
    use rekindle_codec::capnp_codec::direct::DirectBody;
    use rekindle_records::port::RouteClass;
    use rekindle_transport::operations::dm::ring::seal;
    let (sim, nodes, group) = held_group(15606).await;
    let bea = nodes[1].frontend_events();
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    let id = ring(&nodes, &group).await;
    let owner = key(&nodes[0]);
    let peer = key(&nodes[1]);
    let stream = format!("signaling:{id}:{peer}");
    let rows = nodes[0]
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
        .await
        .unwrap();
    let (_, body) = rekindle_outbox::unpack_signaling(&rows[0].payload).unwrap();
    let offer = DirectBody::decode(DmTypeId::RingOffer, &body[2..]).unwrap();
    let host = nodes[0].host.friend_host();
    let node = host.node().unwrap();
    let blob = nodes[1].routes.own_blob(RouteClass::General).unwrap();
    let target = node.import_route(&blob).unwrap();
    let first = seal(host.as_ref(), &peer, &offer).await.unwrap();
    let fresh = seal(host.as_ref(), &peer, &offer).await.unwrap();
    let before = sim.trace().len();
    let budget = route_budget(&nodes[1]).await;
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 0,
    });
    for bytes in [first.clone(), first, fresh] {
        let reply = node.caller().call_direct(&target, bytes).await.unwrap();
        assert_eq!(reply, Vec::<u8>::new());
    }
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            presentations(&bea, &id) == 1
        })
        .await
    );
    assert!(!sim.trace().entries()[before..]
        .iter()
        .any(|(node, event)| { *node == 1 && event.starts_with("own route allocation starts") }));
    assert_eq!(route_budget(&nodes[1]).await, budget);
}

#[path = "group_call_ring_uniform.rs"]
mod uniform;

#[path = "group_call_ring_review.rs"]
mod review;

#[path = "group_call_ring_transitions.rs"]
mod transitions;

#[path = "group_call_ring_scope.rs"]
mod scope;

#[path = "group_call_ring_binding.rs"]
mod binding;

#[path = "group_call_ring_ack.rs"]
mod ack;
