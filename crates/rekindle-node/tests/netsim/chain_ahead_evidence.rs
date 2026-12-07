//! Chain-ahead evidence (plan RV1 refined; Linux's tally of 47 chain-ahead
//! rotations in the 2026-12-06 proof runs). A friend's chain entry is
//! evidence against our General route only when the chain is the first
//! path that brings it: an entry already received by message, which a
//! watch change, Veilid's reconcile or fallback inspection (M3), a watch
//! re-arm (M1/M2) or the pool's own read (M4) reports later, says nothing
//! about the route, and must not rotate it. An entry whose hint is truly
//! lost still rotates the route within today's bound.

use std::num::NonZeroUsize;
use std::time::Duration;

use rekindle_netsim::{latency, Fault, Netsim};
use rekindle_route::liveness::{HINT_WINDOW, REPORT_ROTATE_AGE};
use rekindle_types::config::RETIRED_ROUTE_DRAIN;
use rekindle_types::dht_layout::dm_participant;
use rekindle_types::dht_layout::profile::ROUTE_BLOB;
use rekindle_types::message::DM_ACK_DELAY_MAX_MS;
use tokio::time::sleep;

use crate::harness::{eventually, start, SimNode};
use crate::pair::{
    accept, befriend, holds_message, is_accepted_friend, key, request, send, talk_until_watched,
};
use crate::requester_route_bounds::{republish, MARGIN};
use crate::route_liveness::delivered;
use crate::watch_fallback::profile_key;

/// One owner evidence tick and the scenario's poll past [`HINT_WINDOW`].
const SETTLE: Duration = Duration::from_secs(5);
/// The owner's evidence loop wakes once a second (`rekindle-transport`
/// `liveness/owner.rs` `EVIDENCE_TICK`).
const EVIDENCE_TICK: Duration = Duration::from_secs(1);
/// Bo's message that reaches Ada by message.
const BODY: &str = "by message";
/// Ada's reads of Bo's chain head that reach only a lagging replica: the
/// hint's diff.
const HINT_READS: usize = 2;
/// Every read of Ada's until the scenario's own trigger: her local copy
/// of Bo's head stays behind the network until a re-arm.
const ALL_READS: usize = 64;
/// From Ada's send to Bo's receipt at her route: the message's way to Bo,
/// his receipt delay at its longest (`DM_ACK_DELAY_MAX_MS`), the receipt's
/// way back, and the poll.
fn receipt_bound() -> Duration {
    Duration::from_millis(DM_ACK_DELAY_MAX_MS) + latency::MESSAGE.max * 2 + MARGIN
}

/// Ada and Bo, friends, with Ada watching Bo's chain to her; returns its
/// record.
async fn watched_friends(seed: u64) -> (Netsim, Vec<SimNode>, String) {
    let (sim, mut nodes) = start(2, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Ada", "Bo"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[0], &nodes[1]).await;
    let chains = talk_until_watched(&sim, &nodes[1], &nodes[0]).await;
    let chain = chains.first().expect("Bo's chain to Ada").clone();
    (sim, nodes, chain)
}

/// How many of Ada's catch-up inspections of `chain` reported a change.
fn inspected(sim: &Netsim, chain: &str) -> usize {
    let tail = format!(" ChangeInspect {chain}");
    sim.trace()
        .of(0)
        .filter(|e| e.starts_with("0<-") && e.ends_with(tail.as_str()))
        .count()
}

/// Arm M3 on Ada: wait until Veilid's next fallback inspection of Bo's
/// chain is due well past the hint window (the interval backs off from
/// 30 s while it finds nothing; Ada's route is by then older than
/// `REPORT_ROTATE_AGE`, so evidence could rotate it), drop the push of
/// Bo's next write, and have Bo send [`BODY`], which reaches Ada by
/// message while her first `lagging` reads of his chain head reach a
/// replica his write has not reached.
/// Returns Ada's route blobs before and the count of her change
/// inspections that reported Bo's chain.
async fn hint_then_inspect(
    sim: &Netsim,
    nodes: &[SimNode],
    chain: &str,
    lagging: usize,
) -> (Vec<Vec<u8>>, usize) {
    let (ada, bo) = (key(&nodes[0]), key(&nodes[1]));
    let room = HINT_WINDOW + Duration::from_secs(10);
    assert!(
        eventually(sim, Duration::from_mins(15), || {
            let due = sim.fallback_due_in(0, chain);
            async move { due.is_some_and(|d| d >= room) }
        })
        .await,
        "Ada's fallback inspection of Bo's chain backed off past the hint window"
    );
    let before = sim.route_blobs(0);
    let reported = inspected(sim, chain);
    sim.fault(Fault::DropValueChanges {
        node: 0,
        key: chain.to_owned(),
        drop: true,
    });
    // The hint outruns the write (live: a set lands in 0.33-1.42 s, an
    // app message in 0.2-0.9 s), so the diff the hint starts reads a
    // replica the write has not reached and finds nothing new.
    sim.fault(Fault::GetsFromLaggingReplica {
        node: 0,
        key: chain.to_owned(),
        subkey: dm_participant::HEAD,
        count: NonZeroUsize::new(lagging).expect("nonzero"),
    });
    send(&nodes[1], &ada, BODY).await;
    assert!(
        eventually(sim, HINT_WINDOW, || holds_message(&nodes[0], &bo, BODY)).await,
        "the message reached Ada by message within the hint window"
    );
    (before, reported)
}

/// Wait until Ada's catch-up inspection reports Bo's chain again (Veilid's
/// fallback, 0.5.8 `outbound_watch_state.rs:347-359`).
async fn reported_again(sim: &Netsim, chain: &str, reported: usize) {
    assert!(
        eventually(sim, Duration::from_secs(300), || {
            let now = inspected(sim, chain);
            async move { now > reported }
        })
        .await,
        "Veilid's fallback inspection reported Bo's write"
    );
}

/// M3: Bo's message reaches Ada by message, its hint; Veilid's push of
/// the chain write is lost, and its fallback inspection reports the write
/// more than [`HINT_WINDOW`] later. Ada already holds the entry, so her
/// route, which delivered the message, is not rotated.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_change_inspected_after_its_hint_arrived_rotates_nothing() {
    let (sim, nodes, chain) = watched_friends(131).await;
    let (before, reported) = hint_then_inspect(&sim, &nodes, &chain, HINT_READS).await;
    reported_again(&sim, &chain, reported).await;
    sleep(HINT_WINDOW + SETTLE).await;
    sim.quiesce().await;
    assert_eq!(
        sim.route_blobs(0),
        before,
        "a write Ada already received by message rotated nothing"
    );
}

/// The friend-dm proof failure (2026-12-06 trace): M3's false positive
/// rotates Ada's route; once her republish lands she releases the old one
/// (`liveness/owner.rs`, O4), before Bo's watch brings him the new blob
/// (2.3 s live). Bo's delivery receipt for her message, sent to the blob
/// he holds in that gap, is lost, and nothing re-sends it, so her message
/// never shows Delivered while Bo stays quiet. Here Bo's push of her
/// profile change is lost (his fallback inspection would bring it), which
/// holds the gap open past his receipt. Without the false rotation the
/// receipt lands within its bound.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_false_chain_ahead_rotation_loses_no_delivery_receipt() {
    let (sim, nodes, chain) = watched_friends(137).await;
    let bo = key(&nodes[1]);
    let profile = profile_key(&nodes[0]).await;
    let published = sim.network_get(&profile, ROUTE_BLOB).map(|v| v.seq);
    sim.fault(Fault::DropValueChanges {
        node: 1,
        key: profile.clone(),
        drop: true,
    });
    let (_, reported) = hint_then_inspect(&sim, &nodes, &chain, HINT_READS).await;
    reported_again(&sim, &chain, reported).await;
    // Trunk rotates one hint window after the inspection and republishes;
    // Ada writes once that has landed, or once it would have.
    eventually(&sim, HINT_WINDOW + republish() + MARGIN, || {
        let now = sim.network_get(&profile, ROUTE_BLOB).map(|v| v.seq);
        async move { now != published }
    })
    .await;
    send(&nodes[0], &bo, "to bo").await;
    assert!(
        eventually(&sim, receipt_bound(), || delivered(&nodes[0], &bo, "to bo")).await,
        "Ada's message showed Delivered: Bo's receipt reached her route"
    );
}

/// M1: Bo asks, and Ada accepts 31 s later while Bo is quiet. Her watch
/// on his chain is established at the accept, and its inspection reports
/// what the chain already held; nothing there came to Ada as a lost hint,
/// so her route is not rotated.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_accept_after_a_quiet_request_rotates_nothing() {
    let (sim, mut nodes) = start(2, 139).await;
    for (node, name) in nodes.iter_mut().zip(["Ada", "Bo"]) {
        node.unlock_new_identity(name).await;
    }
    sleep(REPORT_ROTATE_AGE).await;
    request(&sim, &nodes[1], &nodes[0]).await;
    sleep(HINT_WINDOW + Duration::from_secs(1)).await;
    let before = (sim.route_blobs(0), sim.route_blobs(1));
    accept(&nodes[0], &nodes[1]).await;
    let ada = key(&nodes[0]);
    assert!(
        eventually(&sim, Duration::from_secs(120), || is_accepted_friend(
            &nodes[1], &ada
        ))
        .await,
        "Bo holds the friendship"
    );
    sleep(HINT_WINDOW + SETTLE).await;
    sim.quiesce().await;
    assert_eq!(
        (sim.route_blobs(0), sim.route_blobs(1)),
        before,
        "the accept rotated neither route"
    );
}

/// M2: Ada's watch on Bo's chain dies after his message reached her by
/// message, and its re-arm's inspection reports his write more than
/// [`HINT_WINDOW`] after the hint. Ada already holds the entry, so her
/// route is not rotated.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_watch_re_armed_after_its_hint_arrived_rotates_nothing() {
    let (sim, nodes, chain) = watched_friends(149).await;
    let (before, _) = hint_then_inspect(&sim, &nodes, &chain, ALL_READS).await;
    sleep(HINT_WINDOW + Duration::from_secs(1)).await;
    let reported = inspected(&sim, &chain);
    sim.fault(Fault::WatchDeath {
        node: 0,
        key: chain.clone(),
    });
    reported_again(&sim, &chain, reported).await;
    sleep(HINT_WINDOW + SETTLE).await;
    sim.quiesce().await;
    assert_eq!(
        sim.route_blobs(0),
        before,
        "a re-armed watch's report of a write Ada held rotated nothing"
    );
}

/// M4: Ada's network returns after her message from Bo arrived by
/// message; her catch-up reads find his write, and the pool publishes it
/// as the change it absorbed (`changed.rs`) more than [`HINT_WINDOW`]
/// after the hint. Ada already holds the entry, so her route is not
/// rotated.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_read_that_finds_a_held_entry_rotates_nothing() {
    let (sim, nodes, chain) = watched_friends(151).await;
    let (before, _) = hint_then_inspect(&sim, &nodes, &chain, HINT_READS).await;
    sleep(HINT_WINDOW + Duration::from_secs(1)).await;
    sim.fault(Fault::DhtOffline {
        node: 0,
        offline: true,
    });
    sleep(Duration::from_secs(5)).await;
    sim.fault(Fault::Heal);
    sleep(HINT_WINDOW + SETTLE).await;
    sim.quiesce().await;
    assert_eq!(
        sim.route_blobs(0),
        before,
        "a catch-up read of a write Ada held rotated nothing"
    );
}

/// The evidence the refinement keeps: Bo's message to Ada is lost on its
/// way (every app message he sends is dropped) while his chain write
/// lands and Ada's watch reports it. The entry reaches her only through
/// the chain, so its hint was lost on her route, which is rotated within
/// today's bound: the watch's report, one hint window, one evidence tick.
/// The replacement is on the network by then; the old route stays
/// allocated for [`RETIRED_ROUTE_DRAIN`] so calls in flight on it can
/// still answer, and is released after.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_entry_whose_hint_was_lost_still_rotates_the_route() {
    let (sim, nodes, _) = watched_friends(157).await;
    let (ada, bo) = (key(&nodes[0]), key(&nodes[1]));
    let profile = profile_key(&nodes[0]).await;
    sleep(REPORT_ROTATE_AGE).await;
    let before = sim.route_blobs(0);
    let published = sim.network_get(&profile, ROUTE_BLOB).map(|v| v.seq);
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    send(&nodes[1], &ada, "by chain only").await;
    let bound = latency::SET.max + latency::WATCH.max + HINT_WINDOW + EVIDENCE_TICK + MARGIN;
    assert!(
        eventually(&sim, bound, || {
            let now = sim.network_get(&profile, ROUTE_BLOB).map(|v| v.seq);
            async move { now > published }
        })
        .await,
        "an entry whose hint was lost published Ada's replacement route within the bound"
    );
    assert!(
        eventually(&sim, RETIRED_ROUTE_DRAIN + MARGIN, || {
            let now = sim.route_blobs(0);
            let replaced = !now.is_empty() && now.iter().all(|b| !before.contains(b));
            async move { replaced }
        })
        .await,
        "Ada's old route was released once its drain ended"
    );
    assert!(
        holds_message(&nodes[0], &bo, "by chain only").await,
        "the entry reached Ada through the chain"
    );
}

/// How much longer Bo's hint to Ada takes on its way in the outrun case:
/// past the watch's report of his write (`latency::SET` then
/// `latency::WATCH`), inside the hint window.
const HINT_STALL: Duration = Duration::from_secs(10);

/// Ada's route replaced since `before`.
fn rotated(sim: &Netsim, before: &[Vec<u8>]) -> bool {
    let now = sim.route_blobs(0);
    !now.is_empty() && now.iter().all(|b| !before.contains(b))
}

/// The watch outruns the hint: Bo's message to Ada takes [`HINT_STALL`]
/// longer on its way (a slow route), so her watch reports his write and
/// her diff opens the entry first; the message then arrives, a copy of an
/// entry she opened, within [`HINT_WINDOW`]. It came over her route, so it
/// is the hint, and her route is not rotated. Its counterpart, a hint that
/// never arrives, is [`an_entry_whose_hint_was_lost_still_rotates_the_route`].
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_watch_that_outruns_its_hint_rotates_nothing() {
    let (sim, nodes, _) = watched_friends(163).await;
    let (ada, bo) = (key(&nodes[0]), key(&nodes[1]));
    sleep(REPORT_ROTATE_AGE).await;
    let before = sim.route_blobs(0);
    sim.fault(Fault::MessageDelays {
        node: 0,
        extra: Some(HINT_STALL),
    });
    send(&nodes[1], &ada, "stalled hint").await;
    assert!(
        eventually(&sim, HINT_STALL, || holds_message(
            &nodes[0],
            &bo,
            "stalled hint"
        ))
        .await,
        "the entry reached Ada through the chain before its hint"
    );
    sleep(HINT_WINDOW * 2 + SETTLE).await;
    sim.quiesce().await;
    assert!(
        !rotated(&sim, &before),
        "a hint that arrived after the chain, inside the window, rotated nothing"
    );
}
