//! Group ring transaction regressions on real ratcheted delivery.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmFrame, DmTypeId, GroupCallMember};
use rekindle_ipc::protocol::{GroupCallRequest, IpcRequest};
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
    node.ok(IpcRequest::GroupCall(GroupCallRequest::Join {
        call_id: id.to_owned(),
    }))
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
    let caller = nodes[0].events().await;
    let bea = nodes[1].events().await;
    let cat = nodes[2].events().await;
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
    sim.fault(Fault::DropNextApp {
        from: 1,
        to: 0,
        matches: |bytes| has_kind(bytes, DmTypeId::GroupCallAccept),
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
        .ok(IpcRequest::GroupCall(GroupCallRequest::End {
            call_id: id.clone(),
        }))
        .await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            left(&caller, &id, &member) == 1 && left(&cat, &id, &member) == 1
        })
        .await
    );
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
    let caller = nodes[0].events().await;
    let bea = nodes[1].events().await;
    let cat = nodes[2].events().await;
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
        .ok(IpcRequest::GroupCall(GroupCallRequest::End {
            call_id: id.clone(),
        }))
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
            .ok(IpcRequest::FriendRemove {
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
    caller.ok(IpcRequest::Lock).await;
    tokio::time::sleep(Duration::from_secs(33)).await;
    caller
        .ok(IpcRequest::Unlock {
            identity: key(caller),
            passphrase: PASSPHRASE.into(),
        })
        .await;
    assert!(!caller.host.owns_group_ring(&id).await);
    assert!(
        eventually(&sim, Duration::from_secs(4), || async {
            count().await == 0
        })
        .await
    );
}
