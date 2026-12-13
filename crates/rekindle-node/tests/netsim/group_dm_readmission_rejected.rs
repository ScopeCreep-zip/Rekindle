//! A first contact Cat can no longer open (defect 83, fourth review S1).
//! Cat accepts first: her init Y to Bea waits. Bea's first contact X
//! reaches Cat and opens there, archived under Y (Y's base key is the
//! higher), using its one-time key, while nothing of Cat's reaches Bea.
//! Cat leaves on Y; at Bea Y crosses X. Once a teardown kept X, Bea's
//! frames to the re-admitted Cat rode X, whose prekeys Cat no longer held,
//! so Cat never read her. Now nothing of a previous admission is kept:
//! Bea's teardown at Cat's leave ends every session with her, X included,
//! Cat's re-invite ends hers, and the new admission's first contacts,
//! bound to both admissions, carry the keys both ways.

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::{Fault, Netsim, Writes};

use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{active_base_key, invite};
use crate::group_dm_readmission_offline::both_read;
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// Whether `node` holds a session with `peer` whose base key is `base_key`.
pub(crate) async fn holds(node: &SimNode, peer: &str, base_key: [u8; 32]) -> bool {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let owner = host.local_party().expect("unlocked").owner();
    let address = rekindle_transport::operations::dm::frame::peer_address(peer).expect("a key");
    rekindle_db::ratchet::is_known_init(&db, &owner, &address, base_key)
        .await
        .expect("read")
}

/// A seed where Y's base key is above X's.
const SEED: u64 = 600;

/// Nothing of `node`'s leaves: its sends are lost and its writes to the
/// room's rendezvous record fail.
pub(crate) fn silent(sim: &Netsim, node: usize, rendezvous: &str) {
    sim.fault(Fault::WriteFails {
        node,
        of: Writes::Record(rendezvous.to_owned()),
    });
    sim.fault(Fault::DropFrom {
        node,
        per_mille: 1000,
    });
}

/// The room's rendezvous record, as its creator `node` minted it.
pub(crate) fn rendezvous_of(node: &SimNode, gid: &str) -> String {
    let stores = node.host.identity_stores();
    let guard = stores.vault.lock();
    let vault = guard.as_ref().expect("an unlocked vault");
    rekindle_vault::typed::group_rendezvous::load(vault, gid)
        .expect("the vault read")
        .expect("the creator minted the room's record")
        .record_key
}

/// `node`'s sends arrive again.
pub(crate) fn heard(sim: &Netsim, node: usize) {
    sim.fault(Fault::DropFrom { node, per_mille: 0 });
}

/// Cat left while Bea's first contact X to her was unanswered (steps 1 to
/// 3 below), as the staging leaves it: Cat's rendezvous writes fail and
/// nothing of Bea's leaves.
pub(crate) struct Left {
    pub sim: Netsim,
    pub nodes: Vec<SimNode>,
    pub gid: String,
    pub x: [u8; 32],
}

/// Steps 1 to 3 at [`SEED`].
pub(crate) async fn left_with_first_contact_unanswered() -> Left {
    let (sim, mut nodes) = start(3, SEED).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "kept".to_owned(),
                members: vec![bea.clone(), cat.clone()],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    let rendezvous = rendezvous_of(&nodes[0], &gid);
    // 1. Cat accepts first; nothing of hers reaches Bea: Y waits.
    silent(&sim, 2, &rendezvous);
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    heard(&sim, 2);
    accept(&nodes[2], &gid).await;
    let y = active_base_key(&nodes[2], &bea).await.expect("Cat's Y");
    // 2. Bea accepts; X reaches Cat and opens there, under Y.
    sim.fault(Fault::Heal);
    silent(&sim, 2, &rendezvous);
    accept(&nodes[1], &gid).await;
    let x = active_base_key(&nodes[1], &cat).await.expect("Bea's X");
    assert!(y > x, "seed {SEED}: Y outranks X, so X is archived at Cat");
    assert!(
        eventually(&sim, LIMIT * 8, || holds(&nodes[2], &bea, x)).await,
        "X opened at Cat"
    );
    assert_eq!(active_base_key(&nodes[2], &bea).await, Some(y));
    // 3. Cat leaves, on Y; nothing of Bea's reaches Cat. At Bea, Y crosses
    // X; Bea's teardown ends every session with Cat, X with them.
    heard(&sim, 2);
    silent(&sim, 1, &rendezvous);
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await;
    for at in [0, 1] {
        assert!(
            eventually(&sim, LIMIT * 8, || async {
                !roster_has(&nodes[at], &gid, &cat).await
            })
            .await,
            "node {at} applied the leave"
        );
    }
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            active_base_key(&nodes[1], &cat).await.is_none() && !holds(&nodes[1], &cat, x).await
        })
        .await,
        "Bea's teardown ended X with every session with Cat: nothing is sent on it again"
    );
    silent(&sim, 2, &rendezvous);
    Left { sim, nodes, gid, x }
}

/// Ann invites Cat again and Bea applies the grow. Cat's re-invite archives
/// what her previous admission left (#124): her own Y, active until then,
/// and X, both kept to decrypt late frames and never sent on again.
pub(crate) async fn re_invited(left: &Left) {
    let Left {
        sim, nodes, gid, x, ..
    } = left;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    assert!(
        active_base_key(&nodes[2], &bea).await.is_some(),
        "before the re-invite, Cat's Y is active toward Bea"
    );
    invite(&nodes[0], gid, &cat).await;
    assert!(eventually(sim, LIMIT, || pending(&nodes[2], gid)).await);
    assert!(
        eventually(sim, LIMIT, || async {
            active_base_key(&nodes[2], &bea).await.is_none()
        })
        .await,
        "Cat's re-invite archived her previous admission: nothing of it is sent on"
    );
    assert!(
        holds(&nodes[2], &bea, *x).await,
        "X is kept, archived, to decrypt a late frame"
    );
    assert!(
        eventually(sim, LIMIT * 4, || roster_has(&nodes[1], gid, &cat)).await,
        "Bea applied the grow"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_first_contact_of_the_ended_admission_is_never_sent_on_and_both_read() {
    let left = left_with_first_contact_unanswered().await;
    // 4. Cat is invited again and accepts; then everything flows.
    re_invited(&left).await;
    let Left {
        sim, nodes, gid, x, ..
    } = &left;
    accept(&nodes[2], gid).await;
    sim.fault(Fault::Heal);
    heard(sim, 1);
    assert_eq!(
        both_read(sim, &nodes[1], &nodes[2], gid).await,
        (true, true),
        "Cat reads Bea, and Bea reads Cat"
    );
    assert!(
        !holds(&nodes[1], &key(&nodes[2]), *x).await,
        "X never came back at Bea"
    );
}
