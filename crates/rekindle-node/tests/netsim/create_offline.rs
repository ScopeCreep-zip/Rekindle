//! A community create while the network cannot take it (finding C-COM1):
//! the Host refuses it at once while detached, and bounds it at
//! `origin::CREATE_DEADLINE` while its DHT calls never return, so the
//! review always resolves; once connected, the same create succeeds.

use std::time::Duration;

use rekindle_governance_runtime::origin::CREATE_DEADLINE;
use rekindle_ipc::protocol::{
    community::lifecycle, CommunityRequest, IpcRequest, LifecycleRequest,
};
use rekindle_netsim::{Fault, Records, Writes};
use rekindle_records::port::RouteClass;
use rekindle_types::dht_layout::{prekeys, profile};

use crate::harness::{eventually, start, SimNode};

/// How long a reattach may take to be ready again.
const REATTACH: Duration = Duration::from_secs(120);

fn create(name: &str) -> IpcRequest {
    IpcRequest::Community(CommunityRequest::Lifecycle(
        LifecycleRequest::CommunityCreate(lifecycle::CommunityCreate {
            name: name.into(),
            description: String::new(),
            approval_required: false,
            co_creators: Vec::new(),
        }),
    ))
}

/// The communities the node holds.
async fn community_count(node: &SimNode) -> usize {
    let views = node
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityViews(lifecycle::CommunityViews),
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
    let identity = node
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Show))
        .await;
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

/// Let genesis and the registry land, then intercept the first card set.
async fn intercept_first_card(sim: &rekindle_netsim::Netsim) -> (String, String) {
    use rekindle_types::dht_layout::member_record::{CARD, SUBKEY_COUNT};

    sim.fault(Fault::WriteStalls {
        node: 0,
        of: Writes::Subkey {
            subkey: CARD,
            record: Some(Records::CreatedDflt(SUBKEY_COUNT)),
        },
        stall: Duration::from_secs(3),
    });
    let mut keys = None;
    assert!(
        eventually(sim, CREATE_DEADLINE, || {
            keys = sim
                .single_subkey_values()
                .into_iter()
                .find_map(|(anchor, bytes)| {
                    let cert =
                        rekindle_codec::governance_op::genesis::decode_genesis(&bytes).ok()?;
                    let member = cert.signed.cert.creator_member_record;
                    sim.is_setting(0, &member, CARD).then_some((anchor, member))
                });
            std::future::ready(keys.is_some())
        })
        .await,
        "the first member card set reached the network adapter"
    );
    let (anchor, member) = keys.expect("the genesis and member record keys");
    assert_eq!(sim.app_sets_at(0, &member, CARD), 1);
    sim.fault(Fault::TryAgain {
        node: 0,
        calls: u32::MAX,
    });
    assert!(
        eventually(sim, Duration::from_secs(5), || async {
            !sim.is_setting(0, &member, CARD)
        })
        .await,
        "the faulted set returned"
    );
    assert_eq!(sim.app_sets_at(0, &member, CARD), 1);
    assert!(sim.network_get(&member, CARD).is_none());
    (anchor, member)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn community_create_recovers_from_first_card_offline_and_a_peer_joins() {
    use rekindle_types::dht_layout::member_record::CARD;

    let (sim, mut nodes) = start(2, 439).await;
    nodes[0].unlock_new_identity("Creator").await;
    nodes[1].unlock_new_identity("Joiner").await;
    let (result, (anchor, member)) = tokio::join!(nodes[0].call(create("Netsim")), async {
        let keys = intercept_first_card(&sim).await;
        sim.fault(Fault::TryAgain { node: 0, calls: 0 });
        keys
    });
    let created = result.expect("create survives the first Offline card set");
    assert_eq!(created["anchor"].as_str(), Some(anchor.as_str()));
    assert!(sim.app_sets_at(0, &member, CARD) >= 2);
    assert!(sim.network_get(&member, CARD).is_some());
    let held = crate::logs::warned("initial record write held");
    assert!(held
        .iter()
        .any(|line| line.contains(&member) && line.contains("subkey=0")));
    let mut community = crate::community::Community {
        sim,
        nodes,
        anchor,
        link: String::new(),
    };
    community.join(1).await;
}

async fn stored_community_ids(node: &SimNode) -> Vec<String> {
    let db = node.db.current().expect("unlocked database");
    let owner = node.public_key.clone().expect("unlocked identity");
    db.call(move |conn| rekindle_db::repo::communities::load_all(conn, &owner))
        .await
        .expect("community rows")
        .into_iter()
        .map(|row| row.id)
        .collect()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn community_create_offline_through_deadline_discards_local_genesis() {
    use rekindle_types::dht_layout::member_record::CARD;

    let (sim, mut nodes) = start(1, 441).await;
    let node = &mut nodes[0];
    node.unlock_new_identity("Creator").await;
    let began = tokio::time::Instant::now();
    let (result, (_, member)) = tokio::join!(
        tokio::time::timeout(
            CREATE_DEADLINE + Duration::from_secs(10),
            node.call(create("Stuck card"))
        ),
        async {
            let keys = intercept_first_card(&sim).await;
            assert_eq!(stored_community_ids(node).await, [keys.0.as_str()]);
            sim.fault(Fault::DhtOffline {
                node: 0,
                offline: true,
            });
            sim.fault(Fault::TryAgain { node: 0, calls: 0 });
            keys
        }
    );
    let error = result
        .expect("create resolves at its deadline")
        .expect_err("create times out");
    let typed = rekindle_governance_runtime::GovernanceRuntimeError::CreateTimedOut(
        CREATE_DEADLINE.as_secs(),
    );
    assert_eq!(error.message, format!("community create failed: {typed}"));
    assert!(began.elapsed() >= CREATE_DEADLINE);
    assert!(sim.app_sets_at(0, &member, CARD) >= 2);
    assert_eq!(community_count(node).await, 0, "Host has no community");
    let listed = node
        .ok(IpcRequest::Community(CommunityRequest::Lifecycle(
            LifecycleRequest::CommunityList(lifecycle::CommunityList),
        )))
        .await;
    assert_eq!(
        listed.as_array().map(Vec::len),
        Some(0),
        "session has no community"
    );
    assert_eq!(crate::logs::warned("community create failed").len(), 1);
    assert_eq!(
        stored_community_ids(node).await,
        [] as [String; 0],
        "the database has no community"
    );
    sim.fault(Fault::DhtOffline {
        node: 0,
        offline: false,
    });
    tokio::time::sleep(CREATE_DEADLINE * 2).await;
    assert!(
        sim.network_get(&member, CARD).is_none(),
        "aborted card was never re-pushed"
    );
}
