//! Defect 163 (cross runs 2026-12-13..17): a member's first channel post
//! reached the other member 10-14 s after it was sent. Two readers of the
//! joiner's own unwritten outbox head (`M`/4) asked the network: its post's
//! drain, and the join's catch-up of every member's outbox (ourselves
//! included), as does the channel history. A get of a subkey with no value
//! runs its fanout to its deadline (`rekindle_netsim::latency`, about 11 s)
//! and holds Veilid's subkey lock meanwhile, so the post's head write waited
//! behind it. A device that is its outbox's only writer now reads that head
//! from its own copy everywhere, so the first post, sent the moment the key
//! is installed and with the history open, is appended in the time of its
//! page and head writes and no reader asks the network for that head.

use std::time::Duration;

use rekindle_governance_runtime::GovernanceRuntimeDeps as _;
use rekindle_types::dht_layout::member_record::OUTBOX;
use rekindle_types::id::PseudonymKey;

use crate::community::Community;
use crate::harness::eventually;

/// A page create, its set and the head set, never a get fanout's deadline.
const FIRST_APPEND: Duration = Duration::from_secs(5);

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_new_members_first_post_never_reads_its_own_outbox_from_the_network() {
    let mut community = Community::create(2, 1163).await;
    // The join returns once the community key is installed; its catch-ups
    // of every member's outbox are still running.
    community.join(1).await;
    let author = PseudonymKey::from_hex_lossy(&community.pseudonym(1).await);
    let record = community.nodes[1]
        .host
        .governance()
        .governance_state(&community.anchor)
        .expect("the joiner's merged state")
        .members[&author]
        .member_record
        .clone();
    assert!(
        community.sim.network_get(&record, OUTBOX).is_none(),
        "the joiner's outbox is unwritten before its first post"
    );

    // The channel opened (its history read) and the first post sent at once.
    community
        .history(1, 50)
        .await
        .expect("the joiner reads the channel");
    community
        .post(1, "first post after joining")
        .await
        .expect("the joiner posts");
    let appended = eventually(&community.sim, FIRST_APPEND, || async {
        community.sim.network_get(&record, OUTBOX).is_some()
    })
    .await;
    assert!(
        appended,
        "the first post is appended within {FIRST_APPEND:?}, not behind a get's deadline"
    );
    assert!(
        community
            .history_holds(0, "first post after joining", Duration::from_secs(60))
            .await,
        "the other member reads it"
    );
    // The join's catch-ups and the history, read again, have run their
    // course: none asked the network for the joiner's own head.
    community
        .history(1, 50)
        .await
        .expect("the joiner reads the channel again");
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(
        community.sim.app_gets_at(1, &record, OUTBOX),
        0,
        "no reader asks the network for the outbox only this device writes"
    );
}
