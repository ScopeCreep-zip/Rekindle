//! A fresh identity's first login (plan E2.B): its own records — the
//! prekey head and the first-contact slots, the profile naming them, and
//! the friend list — are on the network within about two set latencies of
//! the unlock, and another node reads the profile then. The live log of
//! 2026-10-21 took ~3 min, each write awaited after the one before.

use rekindle_records::port::OpenIntent;
use std::time::Duration;

use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::{latency, Fault, Netsim, READY_ROUND_TRIP};
use rekindle_types::dht_layout::prekeys::{slot_subkey, HEAD};
use rekindle_types::subscription_events::{NetworkEvent, OwnRecordsPhase, SubscriptionEvent};

use crate::harness::{self, PASSPHRASE};

/// The slots the unlock writes before the profile names the record (the
/// live log's 11 writes: the head and these).
const FIRST_CONTACT_SLOTS: u32 = 10;

/// Every own record's first subkeys hold a value on the network.
fn published(sim: &Netsim, prekeys: &str, profile: &str, friends: &str) -> bool {
    let first = (0..FIRST_CONTACT_SLOTS).map(slot_subkey);
    std::iter::once(HEAD)
        .chain(first)
        .all(|subkey| sim.network_get(prekeys, subkey).is_some())
        && sim.network_get(profile, 0).is_some()
        && sim.network_get(friends, 0).is_some()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_fresh_identity_publishes_within_two_set_latencies() {
    let (sim, nodes) = harness::start(1, 41).await;
    let reader = sim.add_node();
    sim.set_ready(reader.index, true);
    let unlocked = tokio::time::Instant::now();
    nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Create {
            display_name: Some("Fay".into()),
            passphrase: PASSPHRASE.into(),
        }))
        .await;
    let budget = latency::SET.max * 2;
    let limit = Duration::from_secs(600);
    let profile = loop {
        let shown = nodes[0]
            .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Show))
            .await;
        let key = |field: &str| shown[field].as_str().unwrap_or_default().to_string();
        let (profile, friends) = (key("profileDhtKey"), key("friendListDhtKey"));
        let prekeys = nodes[0].prekey_status().await.record_key;
        let done = prekeys.as_deref().is_some_and(|prekeys| {
            !profile.is_empty()
                && !friends.is_empty()
                && published(&sim, prekeys, &profile, &friends)
        });
        if done {
            break profile;
        }
        assert!(unlocked.elapsed() < limit, "own records not published");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    let took = unlocked.elapsed();
    assert!(
        took <= budget,
        "own records published in {took:?}, past two set latencies ({budget:?})"
    );
    let pool = reader.ports.records.start_session().expect("a session");
    let lease = pool
        .acquire(&profile, None, OpenIntent::Check)
        .await
        .expect("open the profile");
    let read = pool.get(lease, 0, true).await.expect("read the profile");
    assert!(read.is_some(), "a second node reads the profile");
}

/// How long the slow attach keeps the node's public internet unready
/// (Linux's slow attaches took 6.9 s and 17 s).
const SLOW_ATTACH: Duration = Duration::from_secs(20);

/// Whether `events` hold the own-records stage `Held` (plan E2.5 FC3: the
/// windows awaiting a friend request or an invite show "Publishing your
/// identity…" until it).
fn stage_held(events: &crate::harness::Events) -> bool {
    stage_was(events, OwnRecordsPhase::Held)
}

/// Whether `events` hold the own-records stage at `phase`.
fn stage_was(events: &crate::harness::Events, phase: OwnRecordsPhase) -> bool {
    events.any(|event| {
        matches!(
            event,
            SubscriptionEvent::Network(NetworkEvent::OwnRecordsChanged { phase: seen, .. })
                if *seen == phase
        )
    })
}

/// The audit's item 1 on a slow attach: a fresh identity's first own-record
/// writes are never sent before the node is ready (they would only miss):
/// the pool holds them unsent, nothing goes out before ready, and the
/// own-records stage, which a friend request issued meanwhile waits on,
/// stays Pending until every held write has landed. The writes then land
/// within two set latencies of the ready edge the node hears (one
/// [`READY_ROUND_TRIP`] after the network returns), as on a ready node:
/// only a re-push that sends the held writes side by side meets that (one
/// at a time, seed 43 published 8.75 s after ready).
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_slow_attach_holds_first_login_writes_until_the_network_is_ready() {
    let (sim, nodes) = harness::start(1, 43).await;
    sim.fault(Fault::InternetReady {
        node: 0,
        ready: false,
    });
    // The node hears it (an attachment update) before the create, as a
    // first login on a node still attaching would.
    sim.quiesce().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let events = nodes[0].events().await;
    let sets = sim.app_sets(0);
    nodes[0]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Create {
            display_name: Some("Gil".into()),
            passphrase: PASSPHRASE.into(),
        }))
        .await;
    tokio::time::sleep(SLOW_ATTACH).await;
    assert!(
        !stage_held(&events),
        "the stage stays unheld while nothing could be published"
    );
    assert!(
        stage_was(&events, OwnRecordsPhase::Pending)
            && !stage_was(&events, OwnRecordsPhase::Failed),
        "the stage is Pending while the held writes wait for the network"
    );
    assert_eq!(sim.app_sets(0), sets, "no write went out before ready");
    sim.fault(Fault::InternetReady {
        node: 0,
        ready: true,
    });
    let ready = tokio::time::Instant::now() + READY_ROUND_TRIP;
    let budget = latency::SET.max * 2;
    let limit = Duration::from_secs(120);
    let mut held_early = false;
    loop {
        let shown = nodes[0]
            .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Show))
            .await;
        let key = |field: &str| shown[field].as_str().unwrap_or_default().to_string();
        let (profile, friends) = (key("profileDhtKey"), key("friendListDhtKey"));
        let prekeys = nodes[0].prekey_status().await.record_key;
        let done = prekeys.as_deref().is_some_and(|prekeys| {
            !profile.is_empty()
                && !friends.is_empty()
                && published(&sim, prekeys, &profile, &friends)
        });
        if done {
            break;
        }
        held_early |= stage_held(&events);
        assert!(ready.elapsed() < limit, "own records not published");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let took = ready.elapsed();
    assert!(!held_early, "the stage was held before the records landed");
    assert!(
        took <= budget,
        "own records published {took:?} after ready, past two set latencies ({budget:?})"
    );
    assert!(
        crate::harness::eventually(&sim, Duration::from_secs(30), || {
            let held = stage_held(&events);
            async move { held }
        })
        .await,
        "the stage is held once the records landed"
    );
}
