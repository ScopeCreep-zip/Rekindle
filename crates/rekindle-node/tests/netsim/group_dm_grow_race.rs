//! Trunk-defect 20 (real-app `group-dm-departure`): Cat leaves a room of
//! three, and its creator Ann invites her back. Ann sends the grown invite
//! to Cat and the `GroupDmRosterGrow` to Bea, each over its own route. Cat
//! accepts and sends her key to Bea as a group first contact; Bea is not
//! her friend. If that init reaches Bea before Ann's grow does, Cat is on
//! no roster Bea holds and Bea refuses it. The refusal must not end Cat's
//! row while Bea is on Cat's roster: once the grow lands, the key lands,
//! and the two read each other.
//!
//! The newcomer's key still goes only to members on her signed roster, and
//! only after her accept commits (plan E7.2 G8): a decline sends no
//! member's key to her, and a member she removes in the same window is
//! never sent hers.

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::latency::MESSAGE;
use rekindle_netsim::{Fault, Netsim, Writes};
use rekindle_types::message::SendState;

use crate::group_dm::{own_chain, reads, send, three_members, view};
use crate::harness::{eventually, start, SimNode};
use crate::pair::{key, LIMIT};

/// The handshake rows `node` holds to `peer` that carry a group key: the
/// accept itself, or the first contact it opened.
async fn key_rows(node: &SimNode, peer: &str) -> Vec<rekindle_db::repo::outbox::Row> {
    let owner = key(node);
    let stream = format!("friend_handshake:{peer}");
    let db = node
        .host
        .identity_stores()
        .db
        .current()
        .expect("the outbox DB");
    db.call(move |conn| rekindle_db::repo::outbox::prefix_rows(conn, &owner, &stream))
        .await
        .expect("the handshake rows")
        .into_iter()
        .filter(|row| {
            row.client_id.starts_with("GroupDmAccept:") || row.client_id.starts_with("PreKeyInit:")
        })
        .collect()
}

fn unsettled(rows: &[rekindle_db::repo::outbox::Row]) -> bool {
    rows.iter()
        .any(|row| matches!(row.state, SendState::Queued | SendState::Sent))
}

async fn on_roster(node: &SimNode, gid: &str, member: &str) -> bool {
    view(node, gid)
        .await
        .is_some_and(|v| v.members.iter().any(|m| m.key == member))
}

async fn pending(node: &SimNode, gid: &str) -> bool {
    view(node, gid).await.is_some_and(|v| v.pending)
}

async fn answer(node: &SimNode, request: GroupDmRequest) {
    node.ok(IpcRequest::GroupDm(request)).await;
}

/// A room of three whose Cat has left, then Ann and Bea cut off from each
/// other (Cat still calls both) and Ann's re-invite held by Cat: Ann's
/// grow to Bea waits for the heal.
async fn reinvited_while_cut_off() -> (Netsim, Vec<SimNode>, String) {
    let (sim, mut nodes) = start(3, 283).await;
    let gid = three_members(&sim, &mut nodes).await;
    let cat = key(&nodes[2]);
    answer(
        &nodes[2],
        GroupDmRequest::Leave {
            group_id: gid.clone(),
        },
    )
    .await;
    for node in &nodes[..2] {
        assert!(
            eventually(&sim, LIMIT * 4, || async {
                !on_roster(node, &gid, &cat).await
            })
            .await,
            "node {} removed Cat",
            node.index
        );
    }
    // Ann's grow rides her DM chain to Bea, her friend: its hint is cut and
    // its append lands below consensus until the heal. Bea still reads
    // every other record, Cat's rendezvous row among them.
    let to_bea = own_chain(&nodes[0], &key(&nodes[1])).expect("Ann's chain to Bea");
    sim.fault(Fault::Partition {
        a: vec![0],
        b: vec![1],
    });
    sim.fault(Fault::WriteFails {
        node: 0,
        of: Writes::Record(to_bea),
    });
    answer(
        &nodes[0],
        GroupDmRequest::Invite {
            group_id: gid.clone(),
            members: vec![cat.clone()],
        },
    )
    .await;
    assert!(
        eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await,
        "Cat holds the re-invite"
    );
    assert!(
        !on_roster(&nodes[1], &gid, &cat).await,
        "Ann's grow has not reached Bea"
    );
    (sim, nodes, gid)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_rejoiners_key_refused_before_the_grow_lands_once_the_grow_does() {
    let (sim, nodes, gid) = reinvited_while_cut_off().await;
    let bea = key(&nodes[1]);
    let cat = key(&nodes[2]);
    assert!(
        key_rows(&nodes[2], &bea).await.is_empty(),
        "nothing goes to Bea before Cat accepts"
    );
    answer(
        &nodes[2],
        GroupDmRequest::Accept {
            group_id: gid.clone(),
        },
    )
    .await;
    // Cat's key to Bea goes at once (Bea is reachable); a settled or
    // refused row leaves the outbox, so the window is what is held: Bea
    // still does not hold Cat when it went.
    tokio::time::sleep(MESSAGE.max * 4).await;
    assert!(
        !on_roster(&nodes[1], &gid, &cat).await,
        "Cat's key reached Bea before Ann's grow"
    );
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 2, || on_roster(&nodes[1], &gid, &cat)).await,
        "Ann's grow reaches Bea after the heal"
    );
    send(&nodes[2], &gid, "Cat after rejoining").await;
    assert!(
        eventually(&sim, LIMIT * 4, || reads(
            &nodes[1],
            &gid,
            "Cat after rejoining"
        ))
        .await,
        "Bea reads Cat after she rejoined"
    );
    send(&nodes[1], &gid, "Bea after Cat rejoined").await;
    assert!(
        eventually(&sim, LIMIT * 4, || reads(
            &nodes[2],
            &gid,
            "Bea after Cat rejoined"
        ))
        .await,
        "Cat reads Bea"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_declined_reinvite_gets_no_members_key() {
    let (sim, nodes, gid) = reinvited_while_cut_off().await;
    let bea = key(&nodes[1]);
    let cat = key(&nodes[2]);
    let before: Vec<String> = key_rows(&nodes[1], &cat)
        .await
        .into_iter()
        .map(|row| row.client_id)
        .collect();
    answer(
        &nodes[2],
        GroupDmRequest::Decline {
            group_id: gid.clone(),
        },
    )
    .await;
    assert!(
        key_rows(&nodes[2], &bea).await.is_empty(),
        "a decline sends Bea no key"
    );
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !on_roster(&nodes[0], &gid, &cat).await
        })
        .await,
        "Ann takes Cat off after her decline"
    );
    tokio::time::sleep(LIMIT).await;
    let after: Vec<String> = key_rows(&nodes[1], &cat)
        .await
        .into_iter()
        .map(|row| row.client_id)
        .filter(|id| !before.contains(id))
        .collect();
    assert!(
        after.is_empty(),
        "Bea sent a key to the invitee who declined: {after:?}"
    );
    assert!(view(&nodes[2], &gid).await.is_none(), "Cat holds no room");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_removed_in_the_window_is_never_sent_the_rejoiners_key() {
    let (sim, nodes, gid) = reinvited_while_cut_off().await;
    let bea = key(&nodes[1]);
    let cat = key(&nodes[2]);
    answer(
        &nodes[2],
        GroupDmRequest::Accept {
            group_id: gid.clone(),
        },
    )
    .await;
    tokio::time::sleep(MESSAGE.max * 4).await;
    assert!(
        !on_roster(&nodes[1], &gid, &cat).await,
        "Cat's key reached Bea before Ann's grow"
    );
    // Cat removes Bea (a block) while her key to Bea is still refused.
    nodes[2]
        .call(IpcRequest::FriendBlock {
            public_key: bea.clone(),
        })
        .await
        .expect("the block");
    assert!(
        eventually(&sim, LIMIT, || async {
            !on_roster(&nodes[2], &gid, &bea).await
        })
        .await,
        "Cat takes Bea off her roster"
    );
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 2, || on_roster(&nodes[1], &gid, &cat)).await,
        "Ann's grow reaches Bea after the heal"
    );
    tokio::time::sleep(LIMIT).await;
    let id = rekindle_transport::operations::group_dm::parse_group_id(&gid).expect("a group id");
    let held = nodes[1]
        .host
        .friend_host()
        .group_dm()
        .expect("Bea's group store")
        .latest_sender_key(&id, &cat)
        .await
        .expect("read Bea's keys");
    assert!(held.is_none(), "Bea holds Cat's key after Cat removed her");
    assert!(
        !unsettled(&key_rows(&nodes[2], &bea).await),
        "Cat's key row to Bea ended"
    );
}
