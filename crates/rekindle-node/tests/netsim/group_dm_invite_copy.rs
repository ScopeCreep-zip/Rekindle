//! Defect 168: Cat's ack of Ann's invite is lost, she accepts, and Ann's
//! outbox sends the invite again to a group Cat now holds. The copy is
//! consumed as a duplicate and acknowledged, so Ann's row settles; it is
//! never refused and kept for a replay that could never apply it.

use std::time::Duration;

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::Fault;

use crate::group_dm_departure::{accept, pending, roster_has};
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// The node's unsettled outbox rows addressed to `peer` (a settled row is
/// deleted, `repo::outbox::settle`): before Cat accepts, Ann's only one to
/// her is the invite.
async fn rows_to(node: &SimNode, peer: &str) -> usize {
    let owner = key(node);
    let peer = peer.to_owned();
    let db = node.db.current().expect("the outbox DB");
    db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, ""))
        .await
        .expect("the outbox rows")
        .into_iter()
        .filter(|row| row.stream.ends_with(&peer))
        .count()
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_invite_sent_again_to_a_held_group_is_acknowledged() {
    let (sim, mut nodes) = start(3, 312).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let cat = key(&nodes[2]);
    // Every frame Cat sends is lost until past her ack delay.
    sim.fault(Fault::DropFrom {
        node: 2,
        per_mille: 1000,
    });
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "one room".to_owned(),
                members: vec![key(&nodes[1]), cat.clone()],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    // Her ack of the invite goes out inside its 2–10 s delay and is lost.
    tokio::time::sleep(Duration::from_secs(12)).await;
    sim.fault(Fault::DropFrom {
        node: 2,
        per_mille: 0,
    });
    assert!(
        rows_to(&nodes[0], &cat).await > 0,
        "Ann's invite row is unsettled"
    );
    accept(&nodes[2], &gid).await;
    assert!(eventually(&sim, LIMIT * 4, || roster_has(&nodes[0], &gid, &cat)).await);
    // Ann's row comes due and its copy reaches the group Cat holds: it is
    // acknowledged, and the row settles.
    assert!(
        eventually(&sim, Duration::from_secs(180), || async {
            rows_to(&nodes[0], &cat).await == 0
        })
        .await,
        "the invite sent again to a held group was never acknowledged"
    );
    assert!(
        crate::logs::logged(2, &["group frame refused", "already held"]).is_empty(),
        "the copy was refused"
    );
}
