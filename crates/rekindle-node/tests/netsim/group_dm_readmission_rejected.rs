//! A kept first contact Cat can no longer open (defect 83, fourth review
//! S1). Cat accepts first: her init Y to Bea waits. Bea's first contact X
//! reaches Cat and opens there, archived under Y (Y's base key is the
//! higher), using its one-time key, while nothing of Cat's reaches Bea.
//! Cat leaves on Y; at Bea Y crosses X and is placed active, and Bea's
//! teardown ends Y and makes X active again. Cat's re-invite forgets X. Once Cat is
//! re-admitted, Bea's frames ride X and Cat refuses its prekeys. Cat is not
//! Bea's friend, and the friend gate admitted no `PreKeyRejected` from her
//! in reply to a first-contact call: Bea took it for a refusal, kept X and
//! sent on it unopened, so Cat never read her. Now the callee's own signed
//! rejection is opened past the block check alone, Bea discards X, and
//! what she sends next opens a fresh session (B6).

use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::{Fault, Writes};

use crate::group_dm_departure::{accept, pending, roster_has, Departure};
use crate::group_dm_readmission::{active_base_key, invite};
use crate::group_dm_readmission_offline::both_read;
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// Whether `node` holds a session with `peer` whose base key is `base_key`.
async fn holds(node: &SimNode, peer: &str, base_key: [u8; 32]) -> bool {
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

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_kept_first_contact_refused_after_a_return_is_discarded_and_both_read() {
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
    let rendezvous = {
        let stores = nodes[0].host.identity_stores();
        let guard = stores.vault.lock();
        let vault = guard.as_ref().expect("an unlocked vault");
        rekindle_vault::typed::group_rendezvous::load(vault, &gid)
            .expect("the vault read")
            .expect("Ann minted the room's record")
            .record_key
    };
    let silent = |node: usize| {
        sim.fault(Fault::WriteFails {
            node,
            of: Writes::Record(rendezvous.clone()),
        });
        sim.fault(Fault::DropFrom {
            node,
            per_mille: 1000,
        });
    };
    let heard = |node: usize| {
        sim.fault(Fault::DropFrom { node, per_mille: 0 });
    };
    // 1. Cat accepts first; nothing of hers reaches Bea: Y waits.
    silent(2);
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    heard(2);
    accept(&nodes[2], &gid).await;
    let y = active_base_key(&nodes[2], &bea).await.expect("Cat's Y");
    // 2. Bea accepts; X reaches Cat and opens there, under Y.
    sim.fault(Fault::Heal);
    silent(2);
    accept(&nodes[1], &gid).await;
    let x = active_base_key(&nodes[1], &cat).await.expect("Bea's X");
    assert!(y > x, "seed {SEED}: Y outranks X, so X is archived at Cat");
    assert!(
        eventually(&sim, LIMIT * 8, || holds(&nodes[2], &bea, x)).await,
        "X opened at Cat"
    );
    assert_eq!(active_base_key(&nodes[2], &bea).await, Some(y));
    // 3. Cat leaves, on Y; nothing of Bea's reaches Cat. At Bea, Y crosses
    // X and is placed active; Bea's teardown ends Y, and X is active
    // again.
    heard(2);
    silent(1);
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
    assert_eq!(
        active_base_key(&nodes[1], &cat).await,
        Some(x),
        "Bea's X is active again, still unanswered"
    );
    // 4. Ann invites Cat again: her teardown of the previous admission
    // forgets X. She accepts; then everything flows.
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    assert!(
        eventually(&sim, LIMIT, || async { !holds(&nodes[2], &bea, x).await }).await,
        "Cat's re-invite ended her previous admission's X"
    );
    assert!(
        eventually(&sim, LIMIT * 4, || roster_has(&nodes[1], &gid, &cat)).await,
        "Bea applied the grow"
    );
    accept(&nodes[2], &gid).await;
    sim.fault(Fault::Heal);
    heard(1);
    assert_eq!(
        both_read(&sim, &nodes[1], &nodes[2], &gid).await,
        (true, true),
        "Cat reads Bea, and Bea reads Cat"
    );
    assert!(
        !holds(&nodes[1], &cat, x).await,
        "Cat's refusal of X's prekeys reached Bea, and she discarded X"
    );
}
