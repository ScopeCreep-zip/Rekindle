//! A returning member's stale accept that reaches a co-member as a first
//! contact after the grow re-admitting her (defect 83, third review of
//! #124, B1): it is consumed unopened, so no session it would open makes
//! the co-member refuse her new admission's accept, whichever of the two
//! arrives first.

use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::{Fault, Netsim};

use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{invite, one_room, read_both_ways, record_digest, session};
use crate::group_dm_readmission_order::{first_contact_for, generation, handshake_rows};
use crate::harness::{eventually, SimNode};
use crate::pair::{key, LIMIT};

/// The stream seqs of `node`'s queued group first contacts to `peer` for
/// `gid`, oldest first.
async fn first_contacts(node: &SimNode, peer: &str, gid: &str) -> Vec<i64> {
    handshake_rows(node, peer)
        .await
        .iter()
        .filter(|row| first_contact_for(row, gid))
        .map(|row| row.stream_seq)
        .collect()
}

/// Bea and Cat, not friends, share one room. Bea is away from before
/// Cat's first accept (J0, queued to her as a first contact) through Cat's
/// leave and Ann's re-invite. Then Ann's grow reaches Bea, re-admitting Cat
/// at a new generation. Returns the generation.
async fn away_through_the_return(sim: &Netsim, nodes: &[SimNode], gid: &str) -> [u8; 16] {
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![0, 2],
    });
    sim.fault(Fault::DhtOffline {
        node: 1,
        offline: true,
    });
    accept(&nodes[2], gid).await;
    nodes[2]
        .call_held(IpcRequest::GroupDm(
            Departure::Leave.request(gid.to_owned()),
        ))
        .await
        .expect("the leave commits while Bea is away");
    assert!(
        eventually(sim, LIMIT * 4, || async {
            !roster_has(&nodes[0], gid, &cat).await
        })
        .await,
        "Ann applied the leave"
    );
    invite(&nodes[0], gid, &cat).await;
    assert!(eventually(sim, LIMIT, || pending(&nodes[2], gid)).await);
    assert_eq!(
        first_contacts(&nodes[2], &bea, gid).await.len(),
        1,
        "J0 is still queued: the re-invite cancels departures only"
    );
    let new = generation(&nodes[0], gid, &cat)
        .await
        .expect("Ann holds Cat again");
    sim.fault(Fault::Heal);
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    sim.fault(Fault::DhtOffline {
        node: 1,
        offline: true,
    });
    assert!(
        eventually(sim, LIMIT * 4, || async {
            generation(&nodes[1], gid, &cat).await == Some(new)
        })
        .await,
        "Bea applied the grow"
    );
    new
}

/// The grow, then J0, then J: J0 is consumed and stores nothing (Bea's
/// session record toward Cat is as it was), so J opens and both read.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_stale_accept_after_the_grow_opens_nothing_and_the_new_one_reads() {
    let (sim, nodes, gid) = one_room(303).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    away_through_the_return(&sim, &nodes, &gid).await;
    // Bea's own accept left her an init toward Cat, never answered (she
    // was cut off): unestablished, so the grow's teardown keeps it.
    let before = session(&nodes[1], &cat).await;
    assert!(!before.1, "nothing of Cat's decrypted at Bea yet");
    let stored = record_digest(&nodes[1], &cat).await;
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 8, || async {
            first_contacts(&nodes[2], &bea, &gid).await.is_empty()
        })
        .await,
        "J0 reached Bea and was answered as received"
    );
    // J0 opened, it would be established: its first message decrypted.
    assert_eq!(
        session(&nodes[1], &cat).await,
        before,
        "J0 stored nothing on Bea's side"
    );
    assert_eq!(
        record_digest(&nodes[1], &cat).await,
        stored,
        "J0 stored nothing on Bea's side: her record with Cat is byte for byte as it was"
    );
    accept(&nodes[2], &gid).await;
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "after J0").await;
}

/// The grow, then J, then J0: J opens; the late J0 changes nothing of it,
/// and both read.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_stale_accept_after_the_new_one_changes_nothing() {
    // The seed picks a schedule in which J reaches Bea before J0, which the
    // test asserts below ("J came first") before it relies on it.
    let (sim, nodes, gid) = one_room(305).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    away_through_the_return(&sim, &nodes, &gid).await;
    accept(&nodes[2], &gid).await;
    let rows = first_contacts(&nodes[2], &bea, &gid).await;
    assert_eq!(rows.len(), 2, "J0 and J are queued");
    let (j0, j) = (rows[0], rows[1]);
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 8, || async {
            !first_contacts(&nodes[2], &bea, &gid).await.contains(&j)
        })
        .await,
        "J reached Bea"
    );
    assert!(
        first_contacts(&nodes[2], &bea, &gid).await.contains(&j0),
        "J0 is still queued: J came first"
    );
    // J crosses Bea's own unanswered init toward Cat; which side wins is
    // the crossing rule's, and the reads below prove the pair converged.
    assert!(
        session(&nodes[1], &cat).await.0,
        "Bea holds a session with Cat"
    );
    assert!(
        eventually(&sim, LIMIT * 16, || async {
            first_contacts(&nodes[2], &bea, &gid).await.is_empty()
        })
        .await,
        "J0 reached Bea and was answered"
    );
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "J first").await;
}
