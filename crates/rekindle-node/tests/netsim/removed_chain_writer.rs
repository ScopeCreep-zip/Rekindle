//! Defect 53: a conversation that ended makes no new dm chain record, and
//! a chain entry whose row ended is not appended (decision 67 item 2).
//!
//! Found under rand 0.10's sampler (seed 225 of `request_chain`): an entry
//! Ari handed to the appender before he removed Bea ran after the removal
//! had failed and deleted its row; its append found no writer (forgotten
//! at the removal) and made a new record, saved its writer, and named it
//! to Bea. With the writer still held, the same append wrote an entry the
//! user was shown failed onto the chain Bea reads. Every chain write now
//! holds the conversation's gate from its friendship check to its return,
//! and every ending commits under it.

use std::time::Duration;

use rekindle_ipc::protocol::IpcRequest;
use rekindle_netsim::{Fault, Writes};
use rekindle_types::dht_layout::dm_participant;
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::FriendEvent;

use crate::group_dm::own_chain;
use crate::harness::{eventually, start, SimNode};
use crate::pair::{
    accept, befriend, holds_message, is_accepted_friend, key, request, send, talk, LIMIT,
};

/// Long enough for a stalled append, and every attempt behind it, to run.
const SETTLE: Duration = Duration::from_secs(300);

fn chain(nodes: &[SimNode], of: usize, to: usize) -> Option<String> {
    own_chain(&nodes[of], &key(&nodes[to]))
}

/// Wait until `from`'s DM stream to `to` is empty: every row the
/// friendship's setup queued (Ari's `FriendsKey` control entry among them)
/// has landed and settled, so a chain read after it is the chain at rest.
async fn dm_stream_settled(sim: &rekindle_netsim::Netsim, from: &SimNode, to: &SimNode) {
    let db = from.db.current().expect("the sender's database");
    let (owner, stream) = (key(from), format!("dm:{}", key(to)));
    assert!(
        eventually(sim, LIMIT, || async {
            let (owner, stream) = (owner.clone(), stream.clone());
            db.call(move |conn| rekindle_db::repo::outbox::stream_rows(conn, &owner, &stream))
                .await
                .expect("the DM stream")
                .is_empty()
        })
        .await,
        "the friendship's DM stream settled"
    );
}

/// The newest seq on the chain record `key` (0 when it holds none).
fn chain_last(sim: &rekindle_netsim::Netsim, key: &str) -> u64 {
    sim.network_get(key, dm_participant::HEAD)
        .and_then(|head| {
            rekindle_codec::capnp_codec::chain::decode_chain_head(&head.data).expect("a chain head")
        })
        .map_or(0, |head| head.newest.last_seq)
}

/// Whether `node`'s own message `body` to `peer` is shown failed.
async fn own_failed(node: &SimNode, peer: &str, body: &str) -> bool {
    let history: Vec<rekindle_types::dto::dm::DmMessage> = serde_json::from_value(
        node.ok(IpcRequest::DmHistory {
            peer_key: peer.to_string(),
            limit: 50,
            before: None,
        })
        .await,
    )
    .expect("the history");
    history
        .iter()
        .any(|m| m.is_own && m.body == body && m.send_state == SendState::Failed)
}

async fn remove(nodes: &[SimNode], of: usize, whom: usize) {
    nodes[of]
        .ok(IpcRequest::FriendRemove {
            public_key: key(&nodes[whom]),
        })
        .await;
}

/// Ari (0) and Bea (1) are friends; Ari's chain record for her.
async fn friends(seed: u64) -> (rekindle_netsim::Netsim, Vec<SimNode>, String) {
    let (sim, mut nodes) = start(2, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Ari", "Bea"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[0], &nodes[1]).await;
    let held = chain(&nodes, 0, 1).expect("Ari's chain to Bea");
    (sim, nodes, held)
}

/// The order seed 225 reached, forced: Ari's first message is appending,
/// its `HEAD` write in flight (stalled, so its page holds that entry only),
/// and his second was handed off behind it when he removes Bea. Each
/// precondition is observed: the `HEAD` set is in flight, and Bea holds
/// both hints (each goes at its hand-off). The removal waits for that one
/// write (it commits under the chain's gate): while it is in flight Ari's
/// queued row is not failed. After it nothing is written to the record,
/// a re-send included (its set count stays), and no record is made.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_entry_handed_off_before_a_removal_is_not_appended_after_it() {
    let (sim, nodes, held) = friends(531).await;
    let (ari, bea) = (key(&nodes[0]), key(&nodes[1]));
    // Setup's own appends land before the chain is read at rest.
    dm_stream_settled(&sim, &nodes[0], &nodes[1]).await;
    let before = chain_last(&sim, &held);
    sim.fault(Fault::WriteStalls {
        node: 0,
        of: Writes::Record(held.clone()),
        stall: Duration::from_secs(20),
    });
    send(&nodes[0], &bea, "in flight").await;
    assert!(
        eventually(&sim, Duration::from_secs(10), || async {
            sim.is_setting(0, &held, dm_participant::HEAD)
        })
        .await,
        "the first append is at its HEAD write, its page written"
    );
    send(&nodes[0], &bea, "handed off").await;
    for body in ["in flight", "handed off"] {
        assert!(
            eventually(&sim, Duration::from_secs(10), || holds_message(
                &nodes[1], &ari, body
            ))
            .await,
            "Bea holds the hint of {body:?}: it was handed off"
        );
    }
    assert_eq!(
        chain_last(&sim, &held),
        before,
        "the HEAD write is still in flight"
    );
    tokio::join!(remove(&nodes, 0, 1), async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(
            sim.is_setting(0, &held, dm_participant::HEAD),
            "still writing"
        );
        assert!(
            !own_failed(&nodes[0], &bea, "handed off").await,
            "the removal did not commit while a write to Bea's chain was in flight"
        );
    });
    assert_eq!(
        chain_last(&sim, &held),
        before + 1,
        "the write in flight landed the first entry only"
    );
    assert_eq!(chain(&nodes, 0, 1), None, "the writer went at the removal");
    let sets = sim.app_sets_at(0, &held, dm_participant::HEAD);
    sim.fault(Fault::Heal);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        sim.app_sets_at(0, &held, dm_participant::HEAD),
        sets,
        "nothing was written to the chain after the removal, no re-send either"
    );
    assert_eq!(
        chain_last(&sim, &held),
        before + 1,
        "the second entry never landed"
    );
    assert_eq!(
        chain(&nodes, 0, 1),
        None,
        "no record was made for a removed friend"
    );
    assert!(
        eventually(&sim, LIMIT, || async {
            !is_accepted_friend(&nodes[1], &ari).await
        })
        .await,
        "Bea heard the removal"
    );
}

/// Ari removes Bea while nothing reaches her and restarts before she
/// hears it: unlocked again, his `Unfriended` goes, and his writer stays
/// forgotten; no record is made for her across the restart.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_removal_across_a_restart_makes_no_record() {
    let (sim, mut nodes, _held) = friends(532).await;
    let (ari, bea) = (key(&nodes[0]), key(&nodes[1]));
    sim.fault(Fault::DropMessages { per_mille: 1000 });
    remove(&nodes, 0, 1).await;
    let ari_node = nodes.remove(0).restart(&sim, Duration::from_secs(30)).await;
    nodes.insert(0, ari_node);
    nodes[0]
        .ok(IpcRequest::Unlock {
            identity: ari.clone(),
            passphrase: crate::harness::PASSPHRASE.into(),
        })
        .await;
    assert_eq!(
        own_chain(&nodes[0], &bea),
        None,
        "forgotten across the restart"
    );
    sim.fault(Fault::DropMessages { per_mille: 0 });
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !is_accepted_friend(&nodes[1], &ari).await
        })
        .await,
        "Bea heard the removal sent after the unlock"
    );
    tokio::time::sleep(SETTLE).await;
    assert_eq!(own_chain(&nodes[0], &bea), None, "and none was made");
}

/// Once the removal ended, Ari asks Bea again: the new request makes a
/// fresh record, then and only then.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_friend_added_again_gets_a_fresh_record() {
    let (sim, nodes, held) = friends(533).await;
    let ari = key(&nodes[0]);
    remove(&nodes, 0, 1).await;
    assert!(
        eventually(&sim, LIMIT, || async {
            !is_accepted_friend(&nodes[1], &ari).await
        })
        .await,
        "Bea heard the removal"
    );
    tokio::time::sleep(SETTLE).await;
    assert_eq!(chain(&nodes, 0, 1), None, "nothing between the two");
    request(&sim, &nodes[0], &nodes[1]).await;
    let fresh = chain(&nodes, 0, 1).expect("the new request named a record");
    assert_ne!(fresh, held, "a fresh record, not the ended friendship's");
    accept(&nodes[1], &nodes[0]).await;
    let bea = key(&nodes[1]);
    assert!(
        eventually(&sim, LIMIT, || is_accepted_friend(&nodes[0], &bea)).await,
        "the new friendship stands"
    );
    talk(&sim, &nodes[0], &nodes[1], "again").await;
    assert_eq!(chain(&nodes, 0, 1), Some(fresh), "and its chain carries it");
}

/// Ari removes Bea while nothing reaches her; she asks him again before
/// she hears it. His stale row goes with the ended friendship's writer,
/// and his accept makes the new friendship its own record.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_request_from_a_friend_being_removed_starts_a_fresh_record() {
    let (sim, nodes, held) = friends(534).await;
    let (ari, bea) = (key(&nodes[0]), key(&nodes[1]));
    sim.fault(Fault::DropMessages { per_mille: 1000 });
    remove(&nodes, 0, 1).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    request(&sim, &nodes[1], &nodes[0]).await;
    assert_eq!(
        own_chain(&nodes[0], &bea),
        None,
        "no writer of the ended friendship is held while her request waits"
    );
    accept(&nodes[0], &nodes[1]).await;
    sim.fault(Fault::DropMessages { per_mille: 0 });
    assert!(
        eventually(&sim, LIMIT * 4, || is_accepted_friend(&nodes[1], &ari)).await,
        "Bea holds the new friendship"
    );
    let fresh = own_chain(&nodes[0], &bea).expect("the accept named a record");
    assert_ne!(fresh, held, "a fresh record, not the ended friendship's");
}

fn rotated(event: &FriendEvent) -> Option<&str> {
    match event {
        FriendEvent::ProfileKeyRotated { peer_key, .. } => Some(peer_key),
        _ => None,
    }
}

/// Ari (0) is friends with Bea (1) and Cal (2), then blocks Cal: his
/// writer for Cal goes with Cal's row, and his profile key rotates (the
/// block's `rotate_profile_key`), which Bea hears. Bea's watch of his
/// profile moves; her chain to him does not: her writer and record stay,
/// and her next message goes on the chain he already reads. Before the
/// split, `unwatch_friend` dropped her writer here, and her next message
/// made a new record and sent Ari its key on every rotation.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_block_forgets_its_writer_and_a_profile_rotation_keeps_the_others() {
    let (sim, mut nodes) = start(3, 535).await;
    for (node, name) in nodes.iter_mut().zip(["Ari", "Bea", "Cal"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    assert!(chain(&nodes, 0, 2).is_some(), "Ari's chain to Cal");
    let bea_chain = chain(&nodes, 1, 0).expect("Bea's chain to Ari");
    let ari = key(&nodes[0]);
    let bea_events = nodes[1].events().await;
    nodes[0]
        .ok(IpcRequest::FriendBlock {
            public_key: key(&nodes[2]),
        })
        .await;
    assert_eq!(
        chain(&nodes, 0, 2),
        None,
        "the block forgot Ari's writer for Cal"
    );
    assert!(
        eventually(&sim, LIMIT, || async {
            bea_events.count(&ari, rotated) > 0
        })
        .await,
        "Bea heard Ari's profile key rotate"
    );
    assert_eq!(
        chain(&nodes, 1, 0),
        Some(bea_chain.clone()),
        "the rotation kept Bea's writer"
    );
    talk(&sim, &nodes[1], &nodes[0], "after the rotation").await;
    assert_eq!(
        chain(&nodes, 1, 0),
        Some(bea_chain),
        "her message went on the chain Ari already reads"
    );
}

/// A leave waits for its group chain's running append, as a removal does:
/// Ann's message is appending (its write stalled, its hint read by Bea)
/// when she leaves; the leave does not commit while it writes (her group
/// is still held), the entry lands, and nothing is written after.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_leave_waits_for_its_running_append_and_writes_nothing_after() {
    let (sim, mut nodes) = start(3, 536).await;
    let gid = crate::group_dm::three_members(&sim, &mut nodes).await;
    crate::group_dm::send(&nodes[0], &gid, "before").await;
    let held = own_chain(&nodes[0], &gid).expect("Ann's group chain");
    assert!(
        eventually(&sim, LIMIT, || crate::group_dm::reads(
            &nodes[1], &gid, "before"
        ))
        .await,
        "the group talks"
    );
    tokio::time::sleep(SETTLE).await;
    let before = chain_last(&sim, &held);
    sim.fault(Fault::WriteStalls {
        node: 0,
        of: Writes::Record(held.clone()),
        stall: Duration::from_secs(20),
    });
    crate::group_dm::send(&nodes[0], &gid, "in flight").await;
    assert!(
        eventually(&sim, Duration::from_secs(10), || crate::group_dm::reads(
            &nodes[1],
            &gid,
            "in flight"
        ))
        .await,
        "Bea holds its hint: it was handed off"
    );
    assert_eq!(
        chain_last(&sim, &held),
        before,
        "its append is still writing"
    );
    let leave = nodes[0].ok(IpcRequest::GroupDm(
        rekindle_ipc::protocol::GroupDmRequest::Leave {
            group_id: gid.clone(),
        },
    ));
    tokio::join!(leave, async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(chain_last(&sim, &held), before, "still writing");
        assert!(
            crate::group_dm::view(&nodes[0], &gid).await.is_some(),
            "the leave did not commit while an append to the group was writing"
        );
    });
    assert_eq!(
        chain_last(&sim, &held),
        before + 1,
        "the running append landed"
    );
    assert_eq!(
        own_chain(&nodes[0], &gid),
        None,
        "the leave forgot Ann's group chain writer"
    );
    let sets = sim.app_sets_at(0, &held, dm_participant::HEAD);
    sim.fault(Fault::Heal);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        sim.app_sets_at(0, &held, dm_participant::HEAD),
        sets,
        "nothing was written to the group chain after the leave, no re-send either"
    );
    assert_eq!(
        chain_last(&sim, &held),
        before + 1,
        "and nothing landed after it"
    );
    assert_eq!(
        own_chain(&nodes[0], &gid),
        None,
        "and no chain was made for the left group"
    );
}

/// The pool re-sends a landed `HEAD` the network lost, with the writer it
/// kept and no gate (finding 1 of the second #113 review). Ari and Bea
/// talk, so his chain's `HEAD` landed and is kept for re-sending; he
/// removes her, and the record's replicas are then replaced by empty ones.
/// The removal cancelled the re-sends: nothing is written to the chain.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_ending_cancels_the_pools_resends_of_its_chain() {
    let (sim, nodes, held) = friends(538).await;
    talk(&sim, &nodes[0], &nodes[1], "landed").await;
    remove(&nodes, 0, 1).await;
    let sets = sim.app_sets_at(0, &held, dm_participant::HEAD);
    sim.fault(Fault::ReplicaChurn {
        key: held.clone(),
        count: 20,
    });
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        sim.app_sets_at(0, &held, dm_participant::HEAD),
        sets,
        "the removed chain's HEAD was not re-sent"
    );
}
