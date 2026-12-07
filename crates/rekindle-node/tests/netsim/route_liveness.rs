//! Route liveness (plan RH1r-c, live finding 75, research batch 12).
//! An owner replaces a General route that stops delivering. A sender
//! whose fast-path sends go unanswered re-reads the peer's profile at a
//! bounded rate and probes the same published route when eligible.

use std::time::Duration;

use rekindle_netsim::{Fault, Netsim, Records, Writes};
use rekindle_records::port::RouteClass;
use rekindle_route::liveness::{FAILURE_CACHE, REFETCH_GAP};
use rekindle_transport::operations::dm::route;
use rekindle_types::dht_layout::profile::ROUTE_BLOB;
use rekindle_types::message::{SendState, CALL_TIMEOUT_MS, DM_ACK_DELAY_MAX_MS};
use tokio::time::{sleep, sleep_until, Instant};

use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, send, talk};
use crate::watch_fallback::profile_key;

pub(crate) async fn delivered(node: &SimNode, peer: &str, body: &str) -> bool {
    let history: Vec<rekindle_types::dto::dm::DmMessage> = serde_json::from_value(
        node.ok(rekindle_ipc::protocol::IpcRequest::DmHistory {
            peer_key: peer.to_string(),
            limit: 100,
            before: None,
        })
        .await,
    )
    .expect("the history");
    history
        .iter()
        .any(|m| m.is_own && m.body == body && m.send_state == SendState::Delivered)
}

/// Bo's app calls to others: every app call he makes (plan RV1: no route
/// of his is self-tested by an app call; Veilid's keepalive tests them; a
/// suspect round's probe of Ada's route is a call to her).
fn calls_to_others(sim: &Netsim) -> u64 {
    sim.app_calls(1)
}

async fn friends(seed: u64) -> (Netsim, Vec<SimNode>) {
    let (sim, mut nodes) = start(2, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Ada", "Bo"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[0], &nodes[1]).await;
    talk(&sim, &nodes[0], &nodes[1], "hello").await;
    (sim, nodes)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_silently_dead_inbound_route_is_found_and_replaced_and_the_acks_arrive() {
    let (sim, nodes) = friends(121).await;
    let bo = key(&nodes[1]);
    sim.fault(Fault::RouteSilentDeath {
        node: 0,
        class: RouteClass::General,
    });
    // Bo's acks of these go into Ada's dead route until she replaces it.
    for i in 0..3 {
        send(&nodes[0], &bo, &format!("into the dark {i}")).await;
    }
    for i in 0..3 {
        let body = format!("into the dark {i}");
        assert!(
            eventually(&sim, Duration::from_secs(200), || delivered(
                &nodes[0], &bo, &body
            ))
            .await,
            "{body} was acked within about 3 minutes"
        );
    }
}

async fn settled_friends() -> (Netsim, Vec<SimNode>) {
    let (sim, nodes) = friends(123).await;
    // Bo's chain is announced and its `StreamRecord` settled first: that
    // record goes as an app call until Ada receipts it (L-DM1), so with it
    // pending every call counted below would not be a probe.
    talk(&sim, &nodes[1], &nodes[0], "first").await;
    sleep(Duration::from_millis(DM_ACK_DELAY_MAX_MS + CALL_TIMEOUT_MS)).await;
    (sim, nodes)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn eight_unanswered_sends_make_bo_suspect_adas_route_at_most_once_a_minute() {
    let (sim, nodes) = settled_friends().await;
    let ada = key(&nodes[0]);
    let profile = profile_key(&nodes[0]).await;
    // Suppress Ada's authenticated replies (S5) while her route still
    // passes Veilid's remote test. A declared-dead blob would have to wait
    // for RV1g's shared re-test slot before S2 could probe it.
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 1000,
    });
    let reads = || sim.app_gets_at(1, &profile, ROUTE_BLOB);
    let before_reads = reads();
    let calls = calls_to_others(&sim);
    for i in 0..9 {
        send(&nodes[1], &ada, &format!("unanswered {i}")).await;
    }
    // The round runs before Bo's next attempt to Ada once eight sends went
    // unanswered: the next of these rows' re-hints, within their re-ask
    // wait (and inside the 55 s ack deadline of a route not yet proven).
    assert!(
        eventually(&sim, REFETCH_GAP, || {
            let now = calls_to_others(&sim);
            async move { now > calls }
        })
        .await,
        "eight unanswered sends made Bo probe Ada's route"
    );
    assert_eq!(reads(), before_reads + 1, "the round re-read Ada's route");
    assert_eq!(calls_to_others(&sim), calls + 1, "one call probed it");
    for i in 0..9 {
        send(&nodes[1], &ada, &format!("still unanswered {i}")).await;
        sleep(REFETCH_GAP / 12).await;
    }
    assert_eq!(
        reads(),
        before_reads + 1,
        "no second profile read within the first round's re-fetch gap"
    );
    assert_eq!(
        calls_to_others(&sim),
        calls + 1,
        "no second probe within the first round's re-fetch gap"
    );
}

/// Drive the same suspect round with Veilid also declaring Ada's route dead.
async fn suspect_declared_dead_route(sim: &Netsim, nodes: &[SimNode], profile: &str) -> Instant {
    let ada = key(&nodes[0]);
    let bo = nodes[1].host.friend_host().node().expect("Bo's transport");
    let old = sim.network_get(profile, ROUTE_BLOB).expect("Ada's route");
    assert!(!bo.liveness().route_declared_dead(&old.data));
    let reads = || sim.app_gets_at(1, profile, ROUTE_BLOB);
    let before_reads = reads();
    let before_calls = calls_to_others(sim);
    let fault_at = Instant::now();
    sim.fault(Fault::RouteSilentDeath {
        node: 0,
        class: RouteClass::General,
    });
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 1000,
    });
    for i in 0..8 {
        send(&nodes[1], &ada, &format!("unanswered {i}")).await;
    }
    assert!(
        eventually(
            sim,
            REFETCH_GAP.saturating_sub(fault_at.elapsed()),
            || async { bo.liveness().route_declared_dead(&old.data) }
        )
        .await,
        "Bo received Veilid's remote death for Ada's published blob"
    );
    let dead_at = Instant::now();
    assert_eq!(reads(), before_reads, "the death preceded the profile read");
    // Eight unanswered hints make the round due before an ack deadline can.
    assert!(fault_at.elapsed() < REFETCH_GAP / 2);
    assert!(
        bo.liveness().round_due(&ada),
        "the eight sends made a round due"
    );
    send(&nodes[1], &ada, "send after the remote death").await;
    assert!(
        eventually(sim, REFETCH_GAP / 10, || async { reads() > before_reads }).await,
        "eight unanswered sends made Bo re-read Ada's profile before the probe gap"
    );
    assert_eq!(
        reads(),
        before_reads + 1,
        "the round re-read the profile once"
    );
    assert!(!bo.liveness().round_due(&ada), "the suspect round ran");
    // Let the DHT answer and any probe spawned by the round run.
    sleep(REFETCH_GAP / 20).await;
    assert!(fault_at.elapsed() < REFETCH_GAP);
    assert_eq!(sim.network_get(profile, ROUTE_BLOB), Some(old));
    assert_eq!(
        calls_to_others(sim),
        before_calls,
        "the suspect round made zero calls while the death was younger than REFETCH_GAP"
    );
    dead_at
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_suspect_round_holds_a_fresh_death_then_shares_one_probe_slot() {
    let (sim, nodes) = settled_friends().await;
    let profile = profile_key(&nodes[0]).await;
    let published = || sim.network_get(&profile, ROUTE_BLOB).expect("Ada's route");
    let reads = || sim.app_gets_at(1, &profile, ROUTE_BLOB);
    let calls = calls_to_others(&sim);
    let old = published();
    let dead_at = suspect_declared_dead_route(&sim, &nodes, &profile).await;
    // Keep the published blob and seq fixed while Ada's own route can rotate.
    sim.fault(Fault::WriteFails {
        node: 0,
        of: Writes::Subkey {
            subkey: ROUTE_BLOB,
            record: Some(Records::Key(profile.clone())),
        },
    });

    let before_reads = reads();
    sleep_until(dead_at + REFETCH_GAP).await;
    assert!(
        eventually(&sim, REFETCH_GAP / 10, || async {
            calls_to_others(&sim) > calls
        })
        .await,
        "the re-read at the probe gap called Ada's unchanged route"
    );
    let probe_at = Instant::now();
    assert!(
        reads() > before_reads,
        "Bo re-read the profile for the probe"
    );
    assert_eq!(published(), old, "the probe read the same blob and seq");
    assert_eq!(
        calls_to_others(&sim),
        calls + 1,
        "the first slot made one call"
    );

    let bo = nodes[1].host.friend_host();
    let ada = key(&nodes[0]);
    let before_reads = reads();
    assert!(route::fetch_from_profile(bo.as_ref(), &ada).await.is_none());
    assert!(
        reads() > before_reads,
        "inline resolution re-read the same profile"
    );
    assert!(dead_at.elapsed() < FAILURE_CACHE);
    assert_eq!(
        calls_to_others(&sim),
        calls + 1,
        "the inline read shared the claimed slot and made no second probe"
    );
    sleep_until(probe_at + REFETCH_GAP).await;
    assert_eq!(published(), old);
    assert_eq!(
        calls_to_others(&sim),
        calls + 1,
        "Bo made no second probe within the next REFETCH_GAP"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn bo_takes_adas_newer_publication_without_probing_the_old_route() {
    let (sim, nodes) = settled_friends().await;
    let ada = key(&nodes[0]);
    let profile = profile_key(&nodes[0]).await;
    let published = || sim.network_get(&profile, ROUTE_BLOB).expect("Ada's route");
    let old = published();
    let calls = calls_to_others(&sim);
    let dead_at = suspect_declared_dead_route(&sim, &nodes, &profile).await;
    let bo = nodes[1].host.friend_host().node().expect("Bo's transport");
    assert!(
        eventually(
            &sim,
            REFETCH_GAP.saturating_sub(dead_at.elapsed()),
            || async {
                let current = published();
                current.seq > old.seq
                    && current.data != old.data
                    && route::cached(&bo, &ada).as_ref() == Some(&current.data)
            }
        )
        .await,
        "Ada republished at a strictly higher seq and Bo took the new blob"
    );
    assert_eq!(calls_to_others(&sim), calls, "Bo never probed the old blob");
}

/// Plan LF9 rewritten for RV1 (Linux r22: Ada's General route took nothing
/// from outside ~4 min while Veilid's keepalive passed; it never declares
/// such a route dead, 0.5.8 `route_stats.rs:19-29`). With no app self-test,
/// the evidence rotates it: Ada's sends await Bo's acks, which enter her
/// dead route, so nothing arrives over it for `SILENCE_TRIGGER`, and the
/// owner rotates within [`worst_detection`] plus one [`republish`]; the
/// messages both ways land.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_general_route_dead_from_outside_is_rotated_on_evidence() {
    use crate::requester_route_bounds::{republish, worst_detection, MARGIN};
    let (sim, nodes) = friends(127).await;
    let ada = key(&nodes[0]);
    let bo = key(&nodes[1]);
    let before = nodes[0]
        .routes
        .own_id(RouteClass::General)
        .expect("Ada has a General route");
    sim.fault(Fault::OutsideDead {
        node: 0,
        class: RouteClass::General,
    });
    for i in 0..3 {
        send(&nodes[0], &bo, &format!("to bo {i}")).await;
        send(&nodes[1], &ada, &format!("from outside {i}")).await;
    }
    assert!(
        eventually(&sim, worst_detection() + republish() + MARGIN, || {
            let replaced = nodes[0]
                .routes
                .own_id(RouteClass::General)
                .is_some_and(|current| current != before);
            async move { replaced }
        })
        .await,
        "the route dead from outside was rotated on evidence"
    );
    for i in 0..3 {
        for (node, peer, body) in [
            (&nodes[0], &bo, format!("to bo {i}")),
            (&nodes[1], &ada, format!("from outside {i}")),
        ] {
            assert!(
                eventually(&sim, Duration::from_secs(120), || delivered(
                    node, peer, &body
                ))
                .await,
                "{body} landed over Ada's replacement route"
            );
        }
    }
}
