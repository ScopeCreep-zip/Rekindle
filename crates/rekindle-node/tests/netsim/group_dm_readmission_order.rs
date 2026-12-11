//! A returning member's accept that reaches a co-member before the
//! creator's grow re-admitting her (defect 83, review of #124 finding 1):
//! the co-member, offline while she departed and returned, must still end
//! up reading her and being read, whichever of the two arrives first.

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::{Fault, Netsim, Writes};
use rekindle_transport::operations::group_dm::parse_group_id;

use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{invite, one_room, read_both_ways, session};
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// `member`'s admission generation in `node`'s held roster of `gid`.
async fn generation(node: &SimNode, gid: &str, member: &str) -> Option<[u8; 16]> {
    let id = parse_group_id(gid).expect("a group id");
    let host = node.host.friend_host();
    let held = host.group_dm().ok()?.group(&id).await.ok()??;
    held.roster.member(member).map(|m| m.membership_generation)
}

/// Bea is unreachable from Ann and Cat while Cat departs (`kind`), is
/// invited again and accepts. Then Cat reaches Bea while Ann still cannot,
/// so Cat's accept arrives before Ann's grow; then the grow lands. Bea and Cat must read each other both ways.
async fn accept_before_grow(kind: Departure, sim: &Netsim, nodes: &[SimNode], gid: &str) {
    let cat = key(&nodes[2]);
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![0, 2],
    });
    nodes[2]
        .call_held(IpcRequest::GroupDm(kind.request(gid.to_owned())))
        .await
        .expect("the departure commits while Bea is unreachable");
    assert!(
        eventually(sim, LIMIT * 4, || async {
            !roster_has(&nodes[0], gid, &cat).await
        })
        .await,
        "Ann applied the departure"
    );
    let old = generation(&nodes[1], gid, &cat)
        .await
        .expect("Bea holds Cat");
    invite(&nodes[0], gid, &cat).await;
    assert!(eventually(sim, LIMIT, || pending(&nodes[2], gid)).await);
    accept(&nodes[2], gid).await;
    let new = generation(&nodes[0], gid, &cat)
        .await
        .expect("Ann holds Cat again");
    assert_ne!(old, new, "Cat is re-admitted at a new generation");
    // Cat's calls reach Bea; Ann's calls do not, and Bea reads no record
    // (Ann's grow also lands on her 1:1 chain to Bea).
    sim.fault(Fault::Heal);
    sim.fault(Fault::DhtOffline {
        node: 1,
        offline: true,
    });
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 1000,
    });
    // Cat's frames reach Bea (her accept among them) while Ann's cannot.
    let _ = eventually(sim, LIMIT * 4, || async { false }).await;
    // Bea holds Cat's ended admission, or none when the durable copy of
    // Cat's decline (written to the group's rendezvous record, which the
    // cancelled row does not recall) reached her: not the new one.
    assert_ne!(
        generation(&nodes[1], gid, &cat).await,
        Some(new),
        "Bea has not applied the grow: Cat's accept came first"
    );
    sim.fault(Fault::Heal);
    sim.fault(Fault::DropFrom {
        node: 0,
        per_mille: 0,
    });
    assert!(
        eventually(sim, LIMIT * 4, || async {
            generation(&nodes[1], gid, &cat).await == Some(new)
        })
        .await,
        "Bea applied the grow"
    );
    read_both_ways(sim, &nodes[1], &nodes[2], gid, "accept first").await;
    // The creator's rotation after the departure reaches the returning
    // member, and hers reaches the creator (review of #124, limit (c)).
    read_both_ways(sim, &nodes[0], &nodes[2], gid, "creator").await;
}

/// Decline variant: Cat never accepted the first invite.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_returning_decliners_accept_before_the_grow_still_reads_both_ways() {
    let (sim, nodes, gid) = one_room(298).await;
    accept_before_grow(Departure::Decline, &sim, &nodes, &gid).await;
}

/// Leave variant: Cat accepted, talked with Bea, and left.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_returning_leavers_accept_before_the_grow_still_reads_both_ways() {
    let (sim, nodes, gid) = one_room(299).await;
    accept(&nodes[2], &gid).await;
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "before").await;
    accept_before_grow(Departure::Leave, &sim, &nodes, &gid).await;
}

/// Review of #124, finding 5: nothing of Bea's reaches Cat. Cat's decline
/// of a room Bea holds no group of is her first frame to Bea and opens
/// their session; her key for the room they share then rides it. The
/// decline, sent again for want of Bea's answer, is a re-delivered init
/// that removes no one on Bea's side, and must not end the session the
/// shared room uses (unfixed, Bea ends it and holds none).
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_departure_from_another_room_keeps_the_shared_rooms_session() {
    let (sim, mut nodes) = start(3, 300).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let cat = key(&nodes[2]);
    let mut rooms = Vec::new();
    for name in ["shared", "other"] {
        let gid: String = serde_json::from_value(
            nodes[0]
                .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                    name: name.to_owned(),
                    members: vec![key(&nodes[1]), cat.clone()],
                    origin_peer: None,
                }))
                .await,
        )
        .expect("the group id");
        for node in &nodes[1..] {
            assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
        }
        rooms.push(gid);
    }
    let (shared, other) = (&rooms[0], &rooms[1]);
    // Nothing of Bea's reaches Cat, by call or by the room's rendezvous
    // record: Cat's init toward her stays unanswered.
    let rendezvous = {
        let stores = nodes[0].host.identity_stores();
        let guard = stores.vault.lock();
        let vault = guard.as_ref().expect("an unlocked vault");
        rekindle_vault::typed::group_rendezvous::load(vault, shared)
            .expect("the vault read")
            .expect("Ann minted the room's record")
            .record_key
    };
    sim.fault(Fault::WriteFails {
        node: 1,
        of: Writes::Record(rendezvous),
    });
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    accept(&nodes[1], shared).await;
    // Cat's first frame to Bea, the decline of the other room, opens their
    // session (init K); her key for the shared room then rides it. Bea's
    // answers are lost, so the decline is sent again: a re-delivered init K
    // that removes no one on Bea's side.
    nodes[2]
        .ok(IpcRequest::GroupDm(
            Departure::Decline.request(other.clone()),
        ))
        .await;
    accept(&nodes[2], shared).await;
    let _ = eventually(&sim, LIMIT * 4, || async { false }).await;
    assert!(
        session(&nodes[1], &cat).await.1,
        "the shared room's session survives the re-delivered departure"
    );
    sim.fault(Fault::Heal);
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 0,
    });
    read_both_ways(&sim, &nodes[1], &nodes[2], shared, "shared room").await;
}
