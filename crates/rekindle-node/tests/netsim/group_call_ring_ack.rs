//! A presented ring's acknowledgement is resent until the caller's node
//! receives it (RFC 3262 §3), and stops when the ring is over for us.

use std::time::Duration;

use rekindle_ipc::protocol::{group_calls, GroupCallRequest, IpcRequest};
use rekindle_netsim::Fault;
use rekindle_records::port::RouteClass;
use rekindle_types::dto::group_ring::GroupRingLegState;
use rekindle_types::presence::SessionStatus;

use super::{eventually, held_group, is_ack, presentations, ring, status, LIMIT};

const DEADLINE: Duration = Duration::from_secs(40);

fn acks_lost(sim: &rekindle_netsim::Netsim) -> usize {
    sim.trace()
        .entries()
        .iter()
        .filter(|(node, entry)| *node == 1 && entry == "selected AppCall lost to 0")
        .count()
}

fn ack_lost(sim: &rekindle_netsim::Netsim) -> bool {
    acks_lost(sim) > 0
}

async fn leg(node: &crate::harness::SimNode, id: &str) -> GroupRingLegState {
    status(node, id).await.legs[0].state
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_lost_first_ack_is_resent_and_the_leg_confirms() {
    let (sim, nodes, group) = held_group(15670).await;
    let bea = nodes[1].frontend_events();
    sim.fault(Fault::DropNextApp {
        from: 1,
        to: 0,
        matches: is_ack,
    });
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(20), || async {
            leg(&nodes[0], &id).await == GroupRingLegState::Confirmed
        })
        .await
    );
    assert!(ack_lost(&sim));
    assert_eq!(presentations(&bea, &id), 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_status_change_mid_retry_stops_the_acks() {
    let (sim, nodes, group) = held_group(15671).await;
    let bea = nodes[1].frontend_events();
    sim.fault(Fault::DropNextApp {
        from: 1,
        to: 0,
        matches: is_ack,
    });
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(20), || std::future::ready(
            ack_lost(&sim)
        ))
        .await
    );
    nodes[1]
        .ask(rekindle_ipc::protocol::presence::Set {
            status: SessionStatus::Invisible,
        })
        .await;
    let calls = sim.app_calls(1);
    assert!(
        eventually(&sim, DEADLINE, || async {
            leg(&nodes[0], &id).await == GroupRingLegState::NotReached
        })
        .await
    );
    assert_eq!(presentations(&bea, &id), 1);
    // Invisible: no acknowledgement leaves the callee again.
    assert_eq!(sim.app_calls(1), calls);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn the_deadline_stops_the_acks() {
    let (sim, nodes, group) = held_group(15672).await;
    let bea = nodes[1].frontend_events();
    // Every acknowledgement Bea sends is lost: each goes unanswered.
    for _ in 0..64 {
        sim.fault(Fault::DropNextApp {
            from: 1,
            to: 0,
            matches: is_ack,
        });
    }
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, DEADLINE, || async {
            leg(&nodes[0], &id).await == GroupRingLegState::NotReached
        })
        .await
    );
    assert_eq!(presentations(&bea, &id), 1);
    let lost = acks_lost(&sim);
    // It was resent while the ring was live.
    assert!(lost >= 2);
    tokio::time::sleep(Duration::from_secs(30)).await;
    sim.quiesce().await;
    // None followed the deadline.
    assert_eq!(acks_lost(&sim), lost);
    nodes[0]
        .ok(IpcRequest::GroupCall(GroupCallRequest::End(
            group_calls::End {
                call_id: id.clone(),
            },
        )))
        .await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_evicted_import_is_read_once_and_the_leg_confirms() {
    let (sim, nodes, group) = held_group(15673).await;
    let cat = nodes[2].frontend_events();
    // Cat's Host runs in its daemon, whose route tests see the eviction.
    crate::pair::talk(&sim, &nodes[2], &nodes[0], "warm the route").await;
    let blob = nodes[0].routes.own_blob(RouteClass::General).unwrap();
    let tag = rekindle_transport::route_trace::blob_tag(&blob);
    sim.fault(Fault::RemoteTestLost {
        importer: 2,
        owner: 0,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || async {
            !crate::logs::logged(2, &["remote route import evicted", &tag]).is_empty()
        })
        .await
    );
    let profile = crate::watch_fallback::profile_key(&nodes[0]).await;
    let reads = || {
        sim.app_gets_at(
            2,
            &profile,
            rekindle_protocol::dht::profile::SUBKEY_ROUTE_BLOB,
        )
    };
    let before = reads();
    let id = ring(&nodes, &group).await;
    assert!(
        eventually(&sim, Duration::from_secs(20), || async {
            status(&nodes[0], &id).await.legs[1].state == GroupRingLegState::Confirmed
        })
        .await
    );
    assert_eq!(presentations(&cat, &id), 1);
    assert!(reads().saturating_sub(before) <= 1);
}
