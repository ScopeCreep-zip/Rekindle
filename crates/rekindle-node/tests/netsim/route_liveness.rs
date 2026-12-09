//! Route liveness (plan RH1r-c, live finding 75, research batch 12).
//! An owner replaces a General route that stops delivering. A sender
//! whose fast-path sends go unanswered re-reads the peer's profile at a
//! bounded rate.

use std::time::Duration;

use rekindle_netsim::{Fault, Netsim};
use rekindle_records::port::RouteClass;
use rekindle_route::liveness::REFETCH_GAP;
use rekindle_transport::operations::dm::route;
use rekindle_types::dht_layout::profile::ROUTE_BLOB;
use rekindle_types::message::{SendState, CALL_TIMEOUT_MS, DM_ACK_DELAY_MAX_MS};
use tokio::time::sleep;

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

/// Observe whether Bo sends any extra app calls while refreshing the profile.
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
    // record goes as an app call until Ada receipts it (L-DM1).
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
    // passes Veilid's remote test.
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
        eventually(&sim, REFETCH_GAP, || async { reads() > before_reads }).await,
        "eight unanswered sends made Bo re-read Ada's route"
    );
    assert_eq!(reads(), before_reads + 1, "the round re-read Ada's route");
    assert_eq!(calls_to_others(&sim), calls, "the re-read sends no probe");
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
        calls,
        "the paced refresh never sends a probe"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn bo_takes_adas_newer_publication_without_probing_the_old_route() {
    let (sim, nodes) = settled_friends().await;
    let ada = key(&nodes[0]);
    let profile = profile_key(&nodes[0]).await;
    let published = || sim.network_get(&profile, ROUTE_BLOB).expect("Ada's route");
    let old = published();
    let calls = sim.app_calls(1);
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 1000,
    });
    sim.fault(Fault::RouteDeath { node: 0 });
    assert!(eventually(&sim, REFETCH_GAP, || async { published().seq > old.seq }).await);
    for i in 0..9 {
        send(&nodes[1], &ada, &format!("unanswered {i}")).await;
    }
    let bo = nodes[1].host.friend_host().node().expect("Bo's transport");
    assert!(
        eventually(&sim, REFETCH_GAP, || async {
            let current = published();
            current.data != old.data && route::cached(&bo, &ada) == Some(current.data)
        })
        .await,
        "Bo switches to Ada's newer publication"
    );
    assert_eq!(sim.app_calls(1), calls, "Bo never probes the old blob");
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 0,
    });
    assert!(
        eventually(&sim, REFETCH_GAP, || delivered(
            &nodes[1],
            &ada,
            "unanswered 8"
        ))
        .await
    );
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_failed_hint_does_not_hold_the_next_hint_or_the_chain_append() {
    use crate::pair::holds_message;
    let (sim, nodes) = settled_friends().await;
    let (ada, bo) = (key(&nodes[0]), key(&nodes[1]));
    let profile = profile_key(&nodes[0]).await;
    let reads = || sim.app_gets_at(1, &profile, ROUTE_BLOB);
    let before = reads();
    let stall = Duration::from_secs(30);
    sim.fault(Fault::GetStalls {
        node: 1,
        key: profile.clone(),
        subkey: ROUTE_BLOB,
        stall,
    });
    sim.fault(Fault::SendTryAgainOnce { node: 1 });
    send(&nodes[1], &ada, "failed hint, durable entry").await;
    assert!(
        eventually(&sim, Duration::from_secs(3), || async { reads() > before }).await,
        "the failed hint started refreshing the profile"
    );
    let delivered_hints = || {
        sim.trace()
            .of(0)
            .filter(|event| *event == "0<-1 AppMessage")
            .count()
    };
    let before_hint = delivered_hints();
    send(&nodes[1], &ada, "next hint").await;
    assert!(
        eventually(&sim, Duration::from_secs(8), || async {
            delivered_hints() > before_hint
                && holds_message(&nodes[0], &bo, "next hint").await
                && holds_message(&nodes[0], &bo, "failed hint, durable entry").await
        })
        .await,
        "the next hint and the durable entry arrive while the profile read is still stalled"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_profile_refresh_cannot_roll_back_a_newer_watch_value() {
    let (sim, nodes) = settled_friends().await;
    let ada = key(&nodes[0]);
    let profile = profile_key(&nodes[0]).await;
    let mut publication = sim.network_get(&profile, ROUTE_BLOB).unwrap();
    // An inline watch notification can arrive before the replica used by
    // the next read has the new publication.
    publication.seq += 1;
    publication.data = b"new watched route".to_vec();
    let watcher = nodes[1].host.friend_presence();
    let subkeys = [ROUTE_BLOB];
    {
        let apply = watcher.on_watched_change(&profile, &subkeys, Some(&publication));
        let mut apply = std::pin::pin!(apply);
        assert!(futures::poll!(&mut apply).is_pending());
    }
    let friends = nodes[1].host.friend_host();
    let transport = friends.node().unwrap();
    assert_eq!(
        route::cached(&transport, &ada),
        Some(publication.data.clone())
    );
    route::fetch_from_profile(friends.as_ref(), &ada).await;
    assert_eq!(
        route::cached(&transport, &ada),
        Some(publication.data.clone()),
        "the lagging replica must not restore the retired route"
    );
    publication.seq += 1;
    publication.data.clear();
    assert!(
        watcher
            .on_watched_change(&profile, &subkeys, Some(&publication))
            .await
    );
    assert_eq!(route::cached(&transport, &ada), None);
    assert_eq!(
        route::fetch_from_profile(friends.as_ref(), &ada).await,
        None
    );
    assert_eq!(route::cached(&transport, &ada), None);
}
