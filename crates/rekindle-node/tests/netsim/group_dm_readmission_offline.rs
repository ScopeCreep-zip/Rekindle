//! The real-app departure spec's decline order (defect 83, run 6 of the
//! early proof on #124). Bea's first contact X to Cat, carrying her accept,
//! is still unanswered when Cat declines. Cat's decline reaches Bea as an
//! initiation D crossing X; Bea applies it and ends D. Ann invites Cat
//! again, she accepts, and X reaches her first. Bea's next frame to Cat
//! must ride X, the session Cat now holds: before the fix, a D placed over
//! X left Bea no active session, so her join reply opened a fresh one that
//! Cat refused over X, and Cat never read her.

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::{Fault, Netsim, Writes};

use crate::group_dm::{reads, send};
use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{active_base_key, invite, session};
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// Run 6's order up to Bea applying Cat's decline, at `seed`.
struct Declined {
    sim: Netsim,
    nodes: Vec<SimNode>,
    gid: String,
    rendezvous: String,
    /// Whether Cat's decline D carried a base key above Bea's X: the
    /// crossing at Bea then placed D active and archived X.
    d_above_x: bool,
}

/// Run 6's order up to Bea applying Cat's decline, at `seed`.
async fn declined(seed: u64) -> Declined {
    let (sim, mut nodes) = start(3, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "run 6".to_owned(),
                members: vec![key(&nodes[1]), key(&nodes[2])],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    let cat = key(&nodes[2]);
    let rendezvous = {
        let stores = nodes[0].host.identity_stores();
        let guard = stores.vault.lock();
        let vault = guard.as_ref().expect("an unlocked vault");
        rekindle_vault::typed::group_rendezvous::load(vault, &gid)
            .expect("the vault read")
            .expect("Ann minted the room's record")
            .record_key
    };
    // 1. Bea accepts; nothing of hers leaves, by call or by the room's
    // rendezvous record: her first contact X to Cat stays queued.
    sim.fault(Fault::WriteFails {
        node: 1,
        of: Writes::Record(rendezvous.clone()),
    });
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    accept(&nodes[1], &gid).await;
    assert!(
        eventually(&sim, LIMIT, || async { session(&nodes[1], &cat).await.0 }).await,
        "Bea's X is her active session toward Cat"
    );
    let x = active_base_key(&nodes[1], &cat).await.expect("X");
    // 2. Cat declines: her decline reaches Bea (only Bea's sends are lost)
    // as an initiation over X, and both Ann and Bea apply it.
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await;
    for at in [0, 1] {
        assert!(
            eventually(&sim, LIMIT * 8, || async {
                !roster_has(&nodes[at], &gid, &cat).await
            })
            .await,
            "node {at} applied the decline"
        );
    }
    // D is Cat's own init toward Bea, still unanswered (Bea's sends are
    // lost), so Cat's teardown kept it active.
    let d = active_base_key(&nodes[2], &key(&nodes[1]))
        .await
        .expect("D");
    Declined {
        sim,
        nodes,
        gid,
        rendezvous,
        d_above_x: d > x,
    }
}

/// The rest of run 6's order after [`declined`]: the re-invite, Cat's
/// accept while she cannot reach Bea, then X delivered to her while
/// nothing of Cat's own reaches Bea. Whether X opened at Cat first.
async fn returned(sim: &Netsim, nodes: &[SimNode], gid: &str, rendezvous: String) -> bool {
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    invite(&nodes[0], gid, &cat).await;
    assert!(eventually(sim, LIMIT, || pending(&nodes[2], gid)).await);
    assert!(
        eventually(sim, LIMIT * 4, || roster_has(&nodes[1], gid, &cat)).await,
        "Bea applied the grow"
    );
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    accept(&nodes[2], gid).await;
    sim.fault(Fault::Heal);
    sim.fault(Fault::WriteFails {
        node: 2,
        of: Writes::Record(rendezvous),
    });
    sim.fault(Fault::DropFrom {
        node: 2,
        per_mille: 1000,
    });
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 0,
    });
    let opened = eventually(sim, LIMIT * 16, || async {
        session(&nodes[2], &bea).await.1
    })
    .await;
    sim.fault(Fault::DropFrom {
        node: 2,
        per_mille: 0,
    });
    opened
}

/// Whether `a` and `b` each read what the other sends in `gid`.
pub(crate) async fn both_read(sim: &Netsim, a: &SimNode, b: &SimNode, gid: &str) -> (bool, bool) {
    let mut read = Vec::new();
    for (from, to) in [(a, b), (b, a)] {
        let body = format!("run 6 from {}", from.index);
        send(from, gid, &body).await;
        read.push(eventually(sim, LIMIT * 4, || reads(to, gid, &body)).await);
    }
    (read[0], read[1])
}

/// Run 6 itself: Cat's decline D outranks Bea's unanswered X, so the
/// crossing archives X, and Bea's teardown of D left her no active
/// session. X then opens at Cat first, and Bea's join reply opened a fresh
/// initiation Cat refused over X: Cat never read Bea. Now the teardown
/// makes X active again and the reply rides it.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_decline_crossing_the_first_contact_leaves_it_active_and_both_read() {
    let run = declined(507).await;
    assert!(run.d_above_x, "seed 507 is the crossing D wins at Bea");
    assert!(
        session(&run.nodes[1], &key(&run.nodes[2])).await.0,
        "Bea's X is active again once the decline's session ended"
    );
    assert!(
        returned(&run.sim, &run.nodes, &run.gid, run.rendezvous.clone()).await,
        "X opened at Cat first"
    );
    assert_eq!(
        both_read(&run.sim, &run.nodes[1], &run.nodes[2], &run.gid).await,
        (true, true),
        "Cat reads Bea, and Bea reads Cat"
    );
}

/// The reverse crossing: X outranks D and stays active, as it did before
/// the fix; the same order ends with both reading.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_first_contact_the_decline_does_not_outrank_stays_active_and_both_read() {
    let run = declined(502).await;
    assert!(!run.d_above_x, "seed 502 is the crossing X wins at Bea");
    assert!(session(&run.nodes[1], &key(&run.nodes[2])).await.0);
    assert!(
        returned(&run.sim, &run.nodes, &run.gid, run.rendezvous.clone()).await,
        "X opened at Cat first"
    );
    assert_eq!(
        both_read(&run.sim, &run.nodes[1], &run.nodes[2], &run.gid).await,
        (true, true)
    );
}
