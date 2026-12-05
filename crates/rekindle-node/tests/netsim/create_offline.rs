//! A community create while the network cannot take it (finding C-COM1):
//! the Host refuses it at once while detached, and bounds it at
//! `origin::CREATE_DEADLINE` while its DHT calls never return, so the
//! review always resolves; once connected, the same create succeeds.

use std::time::Duration;

use rekindle_governance_runtime::origin::CREATE_DEADLINE;
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest, LifecycleRequest};
use rekindle_netsim::{Fault, Records, Writes};
use rekindle_records::port::RouteClass;
use rekindle_types::dht_layout::{prekeys, profile};

use crate::harness::{eventually, start, SimNode};

/// How long a reattach may take to be ready again.
const REATTACH: Duration = Duration::from_secs(120);

fn create(name: &str) -> IpcRequest {
    IpcRequest::Community(CommunityRequest::Lifecycle(
        LifecycleRequest::CommunityCreate {
            name: name.into(),
            description: String::new(),
            approval_required: false,
            co_creators: Vec::new(),
        },
    ))
}

/// The communities the node holds.
async fn community_count(node: &SimNode) -> usize {
    let views = node
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityViews,
        )))
        .await;
    views.as_array().map_or(0, Vec::len)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_create_while_detached_is_refused_at_once_then_succeeds_attached() {
    let (sim, mut nodes) = start(1, 431).await;
    nodes[0].unlock_new_identity("Ada").await;
    sim.fault(Fault::Detach {
        node: 0,
        detached: true,
    });
    // The user acts once the detach reached the node (its status shows it).
    tokio::time::sleep(Duration::from_secs(5)).await;
    let refused = tokio::time::timeout(Duration::from_secs(1), nodes[0].call(create("Early")))
        .await
        .expect("a create while detached resolves at once")
        .expect_err("a create while detached is refused");
    assert!(
        refused.message.contains("Not connected to the network yet"),
        "the Host names why: {}",
        refused.message
    );
    assert_eq!(community_count(&nodes[0]).await, 0, "nothing was created");
    sim.fault(Fault::Detach {
        node: 0,
        detached: false,
    });
    assert!(
        eventually(&sim, REATTACH, || async {
            nodes[0].call(create("Later")).await.is_ok()
        })
        .await,
        "the create succeeds once attached"
    );
    assert_eq!(community_count(&nodes[0]).await, 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_create_whose_writes_never_return_resolves_at_its_deadline() {
    let (sim, mut nodes) = start(1, 433).await;
    nodes[0].unlock_new_identity("Bea").await;
    // Attached and ready, but every DHT call parks (Veilid's set gate
    // holding it, as live).
    sim.fault(Fault::Sleep {
        node: 0,
        asleep: true,
    });
    let answer = tokio::time::timeout(
        CREATE_DEADLINE + Duration::from_secs(10),
        nodes[0].call(create("Stuck")),
    )
    .await
    .expect("the create resolves within its deadline");
    let refused = answer.expect_err("a create past its deadline is an error");
    assert!(
        refused.message.contains("nothing was created"),
        "the Host names the deadline: {}",
        refused.message
    );
    let warnings = crate::logs::warned("community create failed");
    assert_eq!(warnings.len(), 1, "one warning for the failed create");
    assert!(warnings[0].contains("cause=CreateTimedOut"));
    assert!(!warnings[0].contains("Stuck"));
    sim.fault(Fault::Sleep {
        node: 0,
        asleep: false,
    });
    assert_eq!(community_count(&nodes[0]).await, 0, "nothing was kept");
    nodes[0].ok(create("Awake")).await;
    assert_eq!(community_count(&nodes[0]).await, 1);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn first_governance_publication_finishes_while_a_later_prekey_slot_is_stalled() {
    let (sim, mut nodes) = start(1, 435).await;
    let of = Writes::Subkey {
        subkey: 34,
        record: Some(Records::CreatedDflt(prekeys::SUBKEY_COUNT)),
    };
    sim.fault(Fault::WriteStalls {
        node: 0,
        of: of.clone(),
        stall: CREATE_DEADLINE * 3,
    });
    sim.fault(Fault::WritePartial {
        node: 0,
        of,
        accepting: 1,
    });
    let node = &mut nodes[0];
    node.unlock_new_identity("Prekey owner").await;
    let identity = node.ok(IpcRequest::IdentityShow).await;
    let profile_key = identity["profileDhtKey"].as_str().expect("profile key");
    assert!(
        eventually(&sim, CREATE_DEADLINE, || async {
            sim.network_get(profile_key, profile::PREKEY_RECORDS)
                .is_some()
        })
        .await,
        "the profile names the prekey record"
    );
    let list = sim
        .network_get(profile_key, profile::PREKEY_RECORDS)
        .expect("published prekey list");
    let list = rekindle_codec::capnp_codec::identity::decode_prekey_record_list(&list.data)
        .expect("decode prekey list");
    let prekey = &list.devices[0].record_key;
    assert!(
        eventually(&sim, CREATE_DEADLINE, || async {
            sim.is_setting(0, prekey, 34)
        })
        .await,
        "slot 34 entered its stalled set before create"
    );
    node.ok(create("Independent publication")).await;
    assert!(
        sim.is_setting(0, prekey, 34),
        "the prekey set is still in flight"
    );
    let pending = crate::logs::logged(0, &["governance op pending, queued on the outbox"]);
    assert_eq!(pending.len(), 0, "governance completed its first attempt");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn repeated_receive_route_test_failures_do_not_take_dht_writes_offline() {
    let (sim, mut nodes) = start(1, 437).await;
    let node = &mut nodes[0];
    node.unlock_new_identity("Route owner").await;
    assert!(eventually(&sim, REATTACH, || async { !sim.route_blobs(0).is_empty() }).await);
    sim.fault(Fault::AllocationTestFails {
        node: 0,
        class: RouteClass::General,
        failing: true,
    });
    sim.fault(Fault::RouteDeath { node: 0 });
    assert!(
        eventually(&sim, REATTACH, || async {
            crate::logs::logged(
                0,
                &["own route still down", "class=General", "failed_tests=3"],
            )
            .len()
                == 1
        })
        .await,
        "General's replacement loopback failed repeatedly"
    );

    node.ok(create("Healthy safety pool")).await;
    assert_eq!(community_count(node).await, 1);
    assert_eq!(sim.route_blobs(0).len(), 0, "General is still down");
}
