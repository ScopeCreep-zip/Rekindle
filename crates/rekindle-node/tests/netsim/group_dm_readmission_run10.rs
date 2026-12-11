//! Run 10 of #124's proof: Bea, a co-member who is not Cat's friend, is
//! cut off (paused) from her first contact to Cat until after Cat declined
//! the invite. Bea then applies the decline, Ann invites Cat again, and Cat
//! accepts. Both must read each other.

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::Fault;

use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{invite, one_room, read_both_ways};
use crate::harness::{eventually, start};
use crate::pair::{befriend, key, LIMIT};

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_co_member_paused_across_a_decline_and_the_re_invite_reads_both_ways() {
    let (sim, nodes, gid) = one_room(310).await;
    let cat = key(&nodes[2]);
    // Bea accepted: her first contact to Cat is out. She pauses.
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![0, 2],
    });
    nodes[2]
        .call_held(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await
        .expect("the decline commits while Bea is paused");
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[0], &gid, &cat).await
        })
        .await,
        "Ann applied the decline"
    );
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[1], &gid, &cat).await
        })
        .await,
        "Bea, resumed, applied the decline"
    );
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    assert!(eventually(&sim, LIMIT * 4, || roster_has(&nodes[1], &gid, &cat)).await);
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "after the re-invite").await;
}

/// Run 10's cause: every frame Cat sends is lost from before Ann's invite
/// until past her ack delay, so her ack of it never comes and Ann's outbox
/// sends that invite again after Cat declined it. The copy of the admission
/// she declined is not held as an invite; Ann invites her again, her accept
/// answers the new invite, and Bea reads her both ways. (The new invite
/// arriving before the old copy, run 10's exact order, is
/// `rekindle-dm`'s `an_older_invite_never_replaces_the_pending_one`.)
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_declined_invite_sent_again_is_not_held_and_the_re_invite_is_read() {
    let (sim, mut nodes) = start(3, 311).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let cat = key(&nodes[2]);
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
    tokio::time::sleep(std::time::Duration::from_secs(12)).await;
    sim.fault(Fault::DropFrom {
        node: 2,
        per_mille: 0,
    });
    accept(&nodes[1], &gid).await;
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await;
    for node in &nodes[..2] {
        assert!(
            eventually(&sim, LIMIT * 4, || async {
                !roster_has(node, &gid, &cat).await
            })
            .await,
            "node {} applied the decline",
            node.index
        );
    }
    // Her unacked invite's row comes due while Ann has nothing new for
    // her: the copy of the admission she declined reaches her again, and
    // is not held as an invite.
    tokio::time::sleep(std::time::Duration::from_secs(120)).await;
    assert!(
        !pending(&nodes[2], &gid).await,
        "the declined invite, sent again, is not held again"
    );
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    // The original's re-send lands after the new invite.
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    accept(&nodes[2], &gid).await;
    assert!(eventually(&sim, LIMIT * 4, || roster_has(&nodes[1], &gid, &cat)).await);
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "after the re-sent invite").await;
}
