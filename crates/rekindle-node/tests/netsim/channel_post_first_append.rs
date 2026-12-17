//! Defect 163 (cross runs 2026-12-13..17): a member's first channel post
//! reached the other member 10-14 s after it was sent. The post's one
//! attempt began at once, but its drain first read the author's own
//! outbox head (`M`/4) with a forced network get. That subkey was never
//! written, so the get had no value to reach consensus on and its fanout ran
//! to its deadline (`rekindle_netsim::latency`, about 11 s) before the
//! append. The drain now reads our own head from our local copy, as the
//! append itself does (E2.5i), so the first post is appended in the time of
//! its page and head writes.

use std::time::Duration;

use rekindle_governance_runtime::GovernanceRuntimeDeps as _;
use rekindle_types::dht_layout::member_record::OUTBOX;
use rekindle_types::id::PseudonymKey;

use crate::harness::{eventually, Community};

/// A page create, its set and the head set, never a get fanout's deadline.
const FIRST_APPEND: Duration = Duration::from_secs(5);

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_new_members_first_post_never_reads_its_own_outbox_from_the_network() {
    let mut community = Community::create(2, 1163).await;
    community.join(1).await;
    // The join's catch-ups end before the post, so the only reader of the
    // joiner's own outbox from here on is its post's drain.
    tokio::time::sleep(Duration::from_secs(60)).await;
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
    let gets = community.sim.app_gets_at(1, &record, OUTBOX);

    community
        .post(1, "first post after joining")
        .await
        .expect("the joiner posts");
    let appended = eventually(&community.sim, FIRST_APPEND, || async {
        community.sim.network_get(&record, OUTBOX).is_some()
    })
    .await;

    assert_eq!(
        community.sim.app_gets_at(1, &record, OUTBOX) - gets,
        0,
        "the drain reads its own outbox head from its local copy"
    );
    assert!(
        appended,
        "the first post is appended within {FIRST_APPEND:?}, not after a get's deadline"
    );
    assert!(
        community
            .history_holds(0, "first post after joining", Duration::from_secs(60))
            .await,
        "the other member reads it"
    );
}
