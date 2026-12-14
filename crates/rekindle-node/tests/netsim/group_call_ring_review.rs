//! Transitions on real Hosts with routed ring traffic.

use std::time::Duration;

use rekindle_ipc::protocol::{GroupCallRequest, IpcRequest};
use rekindle_types::dto::group_ring::GroupRingLegState;
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

use super::{held_group, is_ack, presentations, ring, status};
use crate::harness::{eventually, Events, SimNode, PASSPHRASE};
use crate::pair::key;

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

async fn copy_held_roster(nodes: &[SimNode], from: &str, group: [u8; 16]) -> String {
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
    let initiator = nodes[0].events().await;
    let bea = nodes[1].events().await;
    let cat = nodes[2].events().await;
    let second_group = copy_held_roster(&nodes, &first_group, [8; 16]).await;
    let own_group = copy_held_roster(&nodes, &first_group, [9; 16]).await;

    let own = nodes[1]
        .ok(IpcRequest::GroupCall(GroupCallRequest::Start {
            group_id: own_group,
            invitees: vec![key(&nodes[2])],
            video: false,
        }))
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
                    .any(|(node, entry)| *node == 1 && entry == "selected AppMessage held to 0")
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
        .ok(IpcRequest::GroupCall(GroupCallRequest::End {
            call_id: first.clone(),
        }))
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
    let caller = nodes[0].events().await;
    let _cat = nodes[2].events().await;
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
async fn a_suppressed_leg_recovered_on_unlock_reaches_its_original_deadline() {
    let (sim, nodes, group) = held_group(15614).await;
    nodes[0]
        .ok(IpcRequest::FriendRemove {
            public_key: key(&nodes[1]),
        })
        .await;
    let id = ring(&nodes, &group).await;
    let expires = status(&nodes[0], &id).await.expires_at_ms;
    nodes[0].ok(IpcRequest::Lock).await;
    let caller = nodes[0].events().await;
    nodes[0]
        .ok(IpcRequest::Unlock {
            identity: key(&nodes[0]),
            passphrase: PASSPHRASE.into(),
        })
        .await;
    let recovered = status(&nodes[0], &id).await;
    assert_eq!(recovered.expires_at_ms, expires);
    assert_eq!(recovered.legs.len(), 2);
    assert_eq!(recovered.legs[0].state, GroupRingLegState::Pending);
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
}
