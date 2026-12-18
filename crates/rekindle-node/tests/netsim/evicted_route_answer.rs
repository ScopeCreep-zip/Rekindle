//! Defect 171 (#134 pair run 3b): a read of the peer's profile that names
//! a blob Veilid evicted the import of is no proof its route delivers.
//! An outbox row (a DM, its hint) never goes on it before an answer over
//! it re-admits it: one probe per eviction, or a group ring sent on it as
//! its probe. A receipt keeps going on it once a read named it (lead ruling
//! C; the receipt lane's, defect 169). A differing publication is used at
//! once.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DmFrame, DmTypeId};
use rekindle_netsim::{Fault, Netsim};
use rekindle_protocol::dht::profile::SUBKEY_ROUTE_BLOB;
use rekindle_records::port::RouteClass;
use rekindle_transport::route_trace::blob_tag;

use crate::evicted_route_read::delivered;
use crate::group_call_ring::{held_group, ring};
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, send, LIMIT};

/// Alice and Bob are friends and Bob holds Alice's General route; then
/// `fault` makes Veilid evict his import of it. The sim, the nodes,
/// Alice's held blob and her profile key.
async fn evicted_by(seed: u64, fault: Fault) -> (Netsim, Vec<SimNode>, Vec<u8>, String) {
    let (sim, mut nodes) = start(2, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Alice", "Bob"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[0], &nodes[1]).await;
    let alice_key = key(&nodes[0]);
    send(&nodes[1], &alice_key, "warm up").await;
    assert!(
        eventually(&sim, LIMIT, || delivered(&nodes[1], &alice_key, "warm up")).await,
        "Bob holds Alice's route"
    );
    let held = nodes[0]
        .routes
        .own_blob(RouteClass::General)
        .expect("Alice's General route");
    let profile = crate::watch_fallback::profile_key(&nodes[0]).await;
    let tag = blob_tag(&held);
    sim.fault(fault);
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(
            !crate::logs::logged(1, &["remote route import evicted", &tag]).is_empty()
        ))
        .await,
        "Veilid evicted Bob's import of Alice's route"
    );
    (sim, nodes, held, profile)
}

/// Alice's route stops taking traffic from outside while she still
/// publishes it: Bob's read names the evicted blob again, but his DM is not
/// sent into it (trunk re-admitted it on that read and lost the frame); his
/// probe of it goes unanswered and the DM lands by his chain.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_dm_is_not_sent_into_an_evicted_route_its_read_names_again() {
    let (sim, nodes, held, profile) = evicted_by(
        213,
        Fault::OutsideDead {
            node: 0,
            class: RouteClass::General,
        },
    )
    .await;
    let alice_key = key(&nodes[0]);
    let reads = sim.app_gets_at(1, &profile, SUBKEY_ROUTE_BLOB);
    let lost = sim.messages_lost(1);
    let body = "not into the evicted route";
    send(&nodes[1], &alice_key, body).await;
    assert!(
        eventually(&sim, LIMIT * 20, || delivered(&nodes[1], &alice_key, body)).await,
        "the DM landed by Bob's chain"
    );
    assert!(
        sim.app_gets_at(1, &profile, SUBKEY_ROUTE_BLOB) > reads,
        "Bob's read named Alice's route"
    );
    assert_eq!(
        nodes[0].routes.own_blob(RouteClass::General).as_deref(),
        Some(held.as_slice()),
        "the same blob: Alice never heard her route was dead"
    );
    assert_eq!(sim.messages_lost(1), lost, "nothing was sent into it");
}

/// Alice's route lives (one remote test lost its answer): the probe of the
/// evicted blob answers, which re-admits it and brings the waiting DM
/// forward, so it lands within seconds over the same blob.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_dm_waits_for_the_probe_of_a_live_evicted_route_and_goes_on_its_answer() {
    let (sim, nodes, held, _) = evicted_by(
        214,
        Fault::RemoteTestLost {
            importer: 1,
            owner: 0,
            class: RouteClass::General,
        },
    )
    .await;
    let alice_key = key(&nodes[0]);
    let imports = sim.route_imports_of(1, &held);
    let body = "after the probe's answer";
    send(&nodes[1], &alice_key, body).await;
    assert!(
        eventually(&sim, Duration::from_secs(30), || delivered(
            &nodes[1], &alice_key, body
        ))
        .await,
        "the DM went on the answer, not at its backoff"
    );
    assert!(
        sim.route_imports_of(1, &held) > imports,
        "over Alice's same, re-admitted route"
    );
}

fn is_dm_text(datagram: &[u8]) -> bool {
    rekindle_transport::operations::dm::unwire(datagram)
        .and_then(|frame| DmFrame::decode(frame).ok())
        .is_some_and(|frame| frame.type_id == DmTypeId::DmText)
}

/// #138 pair run 2: the evicted route held the DM's hint back, its entry
/// went to the chain, and the probe's answer re-admitted the route while
/// the row was landing; the row's landing set its first re-ask (about
/// 42 s), so nothing sent the hint and the peer had the message by the
/// chain, seconds late. The held hint is owed and leaves on the answer:
/// Bob dispatches it to Alice within seconds of the send. (The fault drops
/// that one dispatch so it is counted; the DM still lands by the chain.)
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_hint_held_by_an_evicted_route_leaves_on_the_probes_answer() {
    let (sim, nodes, _, _) = evicted_by(
        216,
        Fault::RemoteTestLost {
            importer: 1,
            owner: 0,
            class: RouteClass::General,
        },
    )
    .await;
    let alice_key = key(&nodes[0]);
    sim.fault(Fault::DropNextApp {
        from: 1,
        to: 0,
        matches: is_dm_text,
    });
    let from_trace = sim.trace().len();
    let dispatched = || {
        sim.trace().entries()[from_trace..]
            .iter()
            .any(|(_, event)| event == "selected AppMessage lost to 0")
    };
    let body = "its hint leaves on the answer";
    send(&nodes[1], &alice_key, body).await;
    assert!(
        eventually(&sim, Duration::from_secs(5), || std::future::ready(
            dispatched()
        ))
        .await,
        "the held hint left on the probe's answer, not at its first re-ask"
    );
    assert!(
        eventually(&sim, LIMIT, || delivered(&nodes[1], &alice_key, body)).await,
        "the DM landed"
    );
}

/// After the eviction Alice publishes a new route: Bob's read finds the
/// differing blob and his DM goes on it at once; the evicted one is never
/// imported again.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_differing_publication_after_an_eviction_is_used_at_once() {
    let (sim, nodes, held, profile) = evicted_by(
        215,
        Fault::RemoteTestLost {
            importer: 1,
            owner: 0,
            class: RouteClass::General,
        },
    )
    .await;
    let published = sim.network_get(&profile, SUBKEY_ROUTE_BLOB);
    let id = nodes[0]
        .routes
        .own_id(RouteClass::General)
        .expect("Alice's General route id");
    sim.fault(Fault::RouteDead { node: 0, id });
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(
            sim.network_get(&profile, SUBKEY_ROUTE_BLOB) != published
        ))
        .await,
        "Alice published a new route"
    );
    let alice_key = key(&nodes[0]);
    let imports = sim.route_imports_of(1, &held);
    let body = "on the new route";
    send(&nodes[1], &alice_key, body).await;
    assert!(
        eventually(&sim, Duration::from_secs(30), || delivered(
            &nodes[1], &alice_key, body
        ))
        .await,
        "the DM went on the new route at once"
    );
    assert_eq!(
        sim.route_imports_of(1, &held),
        imports,
        "the evicted blob was not imported again"
    );
}

/// Ann's import of Cat's route is evicted while Cat's route takes no
/// traffic from outside. Ann's ring re-reads Cat's profile, which names the
/// evicted blob, and is sent on it as its probe; a DM Ann queues right
/// after does not go on that blob, since no answer came (trunk re-admitted
/// the blob on the ring's read and lost the DM's frame); it goes on the
/// route Cat rotates to. The warm-up's
/// receipts have gone before the fault, so any frame lost is the DM's.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_dm_after_a_ring_read_of_an_evicted_route_waits_for_an_answer() {
    let (sim, nodes, group) = held_group(15614).await;
    let (ann, cat) = (&nodes[0], &nodes[2]);
    crate::pair::talk(&sim, ann, cat, "warm the route").await;
    // Past the 2 to 10 s hold of Ann's delivery ack for Cat's warm-up.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let blob = cat.routes.own_blob(RouteClass::General).unwrap();
    let tag = blob_tag(&blob);
    sim.fault(Fault::OutsideDead {
        node: 2,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(
            !crate::logs::logged(0, &["remote route import evicted", &tag]).is_empty()
        ))
        .await,
        "Veilid evicted Ann's import of Cat's route"
    );
    let profile = crate::watch_fallback::profile_key(cat).await;
    let reads = || sim.app_gets_at(0, &profile, SUBKEY_ROUTE_BLOB);
    let before = reads();
    let lost = sim.messages_lost(0);
    ring(&nodes, &group).await;
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(reads() > before)).await,
        "the ring re-read Cat's profile"
    );
    let (body, cat_key) = ("queued after the ring", key(cat));
    assert_eq!(
        cat.routes.own_blob(RouteClass::General).as_deref(),
        Some(blob.as_slice()),
        "the DM is queued while Cat still publishes the evicted blob"
    );
    send(ann, &cat_key, body).await;
    // Cat rotates on the evidence of the unanswered probe; the DM goes on
    // the new route, never on the evicted one.
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(sim.messages_lost(0), lost, "nothing was sent into it");
    assert!(
        eventually(&sim, LIMIT * 20, || delivered(ann, &cat_key, body)).await,
        "the DM landed by Ann's chain"
    );
}
