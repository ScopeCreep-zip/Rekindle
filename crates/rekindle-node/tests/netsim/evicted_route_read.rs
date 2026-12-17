//! Defect 154: after Veilid evicts an import, the peer's next send reads
//! their profile before it imports (`PeerRegistry::peers_with_blobs`). The
//! read is the existing single-flight resolve, one per peer however many
//! sends wait on it; a read that cannot complete leaves the evicted blob
//! unused and the send to the outbox's retry, never into the held blob.

use std::time::Duration;

use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::{Fault, Netsim};
use rekindle_protocol::dht::profile::SUBKEY_ROUTE_BLOB;
use rekindle_records::port::RouteClass;
use rekindle_types::dto::dm::DmMessage;
use rekindle_types::message::SendState;

use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, send, LIMIT};

pub(crate) async fn delivered(node: &SimNode, peer: &str, body: &str) -> bool {
    let history: Vec<DmMessage> = serde_json::from_value(
        node.ok(IpcRequest::DmHistory {
            peer_key: peer.to_owned(),
            limit: 40,
            before: None,
        })
        .await,
    )
    .expect("DM history");
    history
        .into_iter()
        .any(|row| row.body == body && row.is_own && row.send_state == SendState::Delivered)
}

/// Alice and Bob are friends and Bob holds Alice's General route; Veilid
/// then evicts his import of it, the route still alive. Returns the
/// sim, the nodes, Alice's held blob and her profile key.
async fn evicted(seed: u64) -> (Netsim, Vec<SimNode>, Vec<u8>, String) {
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
    let tag = rekindle_transport::route_trace::blob_tag(&held);
    sim.fault(Fault::RemoteTestLost {
        importer: 1,
        owner: 0,
        class: RouteClass::General,
    });
    assert!(
        eventually(&sim, LIMIT, || std::future::ready(
            !crate::logs::logged(1, &["remote route import evicted", &tag]).is_empty()
        ))
        .await,
        "Veilid evicted Bob's import of Alice's route"
    );
    (sim, nodes, held, profile)
}

/// Five sends queued after one eviction wait on one read of the profile,
/// which names the same blob: every one lands over it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_burst_after_an_eviction_reads_the_profile_once() {
    let (sim, nodes, held, profile) = evicted(211).await;
    let alice_key = key(&nodes[0]);
    let reads = || sim.app_gets_at(1, &profile, SUBKEY_ROUTE_BLOB);
    let before = reads();
    let imports = sim.route_imports_of(1, &held);
    let bodies: Vec<String> = (0..5).map(|i| format!("burst {i}")).collect();
    futures::future::join_all(bodies.iter().map(|b| send(&nodes[1], &alice_key, b))).await;
    for body in &bodies {
        assert!(
            eventually(&sim, LIMIT, || delivered(&nodes[1], &alice_key, body)).await,
            "{body} landed over Alice's unchanged route"
        );
    }
    assert_eq!(reads(), before + 1, "one read for the whole burst");
    assert!(
        sim.route_imports_of(1, &held) > imports,
        "the read named the same blob and Bob imported it again"
    );
}

/// The read cannot complete (Bob's DHT is offline): nothing is sent into
/// the evicted blob and the DM waits for its retry; once the read can
/// run, it lands.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_read_that_cannot_complete_leaves_the_evicted_blob_unused() {
    let (sim, nodes, held, _) = evicted(212).await;
    let alice_key = key(&nodes[0]);
    let imports = sim.route_imports_of(1, &held);
    let lost = sim.messages_lost(1);
    sim.fault(Fault::DhtOffline {
        node: 1,
        offline: true,
    });
    let body = "sent while the profile cannot be read";
    send(&nodes[1], &alice_key, body).await;
    tokio::time::sleep(Duration::from_secs(90)).await;
    assert_eq!(
        sim.route_imports_of(1, &held),
        imports,
        "the evicted blob was not imported from memory"
    );
    assert_eq!(sim.messages_lost(1), lost, "nothing was sent into it");
    assert!(
        !delivered(&nodes[1], &alice_key, body).await,
        "the DM waits for a route"
    );
    sim.fault(Fault::DhtOffline {
        node: 1,
        offline: false,
    });
    assert!(
        eventually(&sim, LIMIT * 20, || delivered(&nodes[1], &alice_key, body)).await,
        "the retry read the profile and the DM landed"
    );
}
