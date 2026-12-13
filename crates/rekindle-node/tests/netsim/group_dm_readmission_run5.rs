//! Run 5 of #124's proof, by its outcome. Cat leaves while Bea's first
//! contact X to her is unanswered; Ann invites her again; Bea posts while
//! cut off from Cat, before Cat accepts. On the head the proof ran, Bea
//! kept X and her post rode it, Cat no longer held its prekeys, and Cat
//! never read her. Now nothing of the ended admission is kept (#124): Bea's
//! post opens a fresh first contact bound to Cat's new admission, and Cat
//! reads it once she accepts. The mirror: Cat posts first, before Bea
//! hears of her accept, and Bea reads her.

use crate::group_dm::{reads, send};
use crate::group_dm_departure::accept;
use crate::group_dm_readmission_offline::both_read;
use crate::group_dm_readmission_rejected::{
    heard, holds, left_with_first_contact_unanswered, re_invited, Left,
};
use crate::harness::eventually;
use crate::pair::{key, LIMIT};
use rekindle_netsim::Fault;

/// What the first poster sends while cut off from the other.
const CUT_OFF_POST: &str = "posted while cut off";

/// Run 5's order: Bea posts to the re-admitted Cat before Cat accepts,
/// while nothing passes between them.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_post_to_a_member_re_admitted_after_leaving_is_read_once_she_accepts() {
    let left = left_with_first_contact_unanswered().await;
    re_invited(&left).await;
    let Left {
        sim, nodes, gid, x, ..
    } = &left;
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    heard(sim, 1);
    send(&nodes[1], gid, CUT_OFF_POST).await;
    accept(&nodes[2], gid).await;
    sim.fault(Fault::Heal);
    assert!(
        eventually(sim, LIMIT * 8, || reads(&nodes[2], gid, CUT_OFF_POST)).await,
        "Cat reads the post Bea sent before her accept"
    );
    assert!(
        !holds(&nodes[1], &key(&nodes[2]), *x).await,
        "X was never sent on"
    );
    assert_eq!(
        both_read(sim, &nodes[1], &nodes[2], gid).await,
        (true, true),
        "Cat reads Bea, and Bea reads Cat"
    );
}

/// The mirror: Cat accepts and posts while nothing passes between them;
/// Bea reads her once they meet.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_re_admitted_members_post_before_anything_reaches_her_co_member_is_read() {
    let left = left_with_first_contact_unanswered().await;
    re_invited(&left).await;
    let Left {
        sim, nodes, gid, ..
    } = &left;
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    heard(sim, 1);
    accept(&nodes[2], gid).await;
    send(&nodes[2], gid, CUT_OFF_POST).await;
    sim.fault(Fault::Heal);
    assert!(
        eventually(sim, LIMIT * 8, || reads(&nodes[1], gid, CUT_OFF_POST)).await,
        "Bea reads the post Cat sent before they met"
    );
    assert_eq!(
        both_read(sim, &nodes[1], &nodes[2], gid).await,
        (true, true),
        "Cat reads Bea, and Bea reads Cat"
    );
}
