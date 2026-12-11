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

/// The app calls node `from` made that reached node `to` so far.
pub(crate) fn calls_to(sim: &Netsim, to: usize, from: usize) -> usize {
    let entry = format!("{to}<-{from} AppCall");
    sim.trace().of(to).filter(|e| *e == entry).count()
}

/// `node`'s stored session record with `peer`, if any.
pub(crate) async fn session_record(node: &SimNode, peer: &str) -> Option<Vec<u8>> {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let peer = peer.to_owned();
    db.call(move |c| {
        c.query_row(
            "SELECT (SELECT record FROM ratchet_sessions WHERE peer_identity = ?1)",
            [peer],
            |r| r.get(0),
        )
    })
    .await
    .expect("the session read")
}

/// The attempts of `node`'s queued group first contact to `peer` for
/// `gid` (a member's accept, once its departures were cancelled), if one
/// is queued.
pub(crate) async fn accept_row(node: &SimNode, peer: &str, gid: &str) -> Option<i64> {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let (stream, gid) = (format!("friend_handshake:{peer}"), gid.to_owned());
    db.call(move |c| {
        c.query_row(
            "SELECT (SELECT attempts FROM outbox WHERE stream = ?1 AND state = 'queued' \
               AND json_extract(CAST(payload AS TEXT), '$.kind') = 'groupFirstContact' \
               AND json_extract(CAST(payload AS TEXT), '$.group_id') = ?2)",
            [stream, gid],
            |r| r.get(0),
        )
    })
    .await
    .expect("the outbox read")
}

/// How many of `node`'s handshake rows to `peer` are queued.
pub(crate) async fn queued_to(node: &SimNode, peer: &str) -> i64 {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let stream = format!("friend_handshake:{peer}");
    db.call(move |c| {
        c.query_row(
            "SELECT count(*) FROM outbox WHERE stream = ?1 AND state = 'queued'",
            [stream],
            |r| r.get(0),
        )
    })
    .await
    .expect("the outbox read")
}

/// `member`'s admission generation in `node`'s held roster of `gid`.
pub(crate) async fn generation(node: &SimNode, gid: &str, member: &str) -> Option<[u8; 16]> {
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
    let bea = key(&nodes[1]);
    let (calls, record) = (calls_to(sim, 1, 2), session_record(&nodes[1], &cat).await);
    let attempts = accept_row(&nodes[2], &bea, gid)
        .await
        .expect("Cat's accept to Bea is queued");
    assert_eq!(
        queued_to(&nodes[2], &bea).await,
        1,
        "her accept is Cat's only row to Bea: every call of hers to Bea is it"
    );
    let _ = eventually(sim, LIMIT * 4, || async { false }).await;
    assert!(calls_to(sim, 1, 2) > calls, "Cat's accept reached Bea");
    assert_eq!(
        generation(&nodes[1], gid, &cat).await,
        Some(old),
        "Bea still holds Cat's ended admission: the grow has not reached her"
    );
    // Deferred: answered NotYet, so the accept's row is still queued (a
    // receipt or a refusal would have settled it), attempted again, and
    // nothing of it is stored on Bea's side.
    assert!(
        accept_row(&nodes[2], &bea, gid)
            .await
            .is_some_and(|now| now > attempts),
        "Cat's accept to Bea was attempted and waits"
    );
    assert_eq!(
        session_record(&nodes[1], &cat).await,
        record,
        "the deferred accept stored nothing"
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

/// `node`'s cursor on `writer`'s DM chain: the highest seq it applied.
async fn dm_cursor(node: &SimNode, writer: &str) -> i64 {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let writer = writer.to_owned();
    db.call(move |c| {
        c.query_row(
            "SELECT coalesce(max(seq), 0) FROM stream_cursors WHERE stream = 'dm' AND writer = ?1",
            [writer],
            |r| r.get(0),
        )
    })
    .await
    .expect("the cursor read")
}

/// Review of #124, S2: Bea and Cat are friends, so Cat's group controls to
/// Bea ride her DM chain. While Bea is away, Cat accepts (first admission),
/// leaves, and accepts again when Ann re-invites her (generation B): her
/// chain to Bea holds accept(0), leave(0), accept(B). Bea applies Ann's
/// grow first. accept(0) is of an ended admission: consumed, never
/// deferred, so Bea's cursor passes all three, she holds Cat's new key,
/// and both read.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_ended_admissions_key_on_a_friends_chain_is_passed_after_the_grow() {
    let (sim, mut nodes) = start(3, 301).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    befriend(&sim, &nodes[1], &nodes[2]).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "friends room".to_owned(),
                members: vec![bea.clone(), cat.clone()],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    accept(&nodes[1], &gid).await;
    // Bea is away from here: no calls either way, no record reads.
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![0, 2],
    });
    sim.fault(Fault::DhtOffline {
        node: 1,
        offline: true,
    });
    let before = dm_cursor(&nodes[1], &cat).await;
    accept(&nodes[2], &gid).await;
    nodes[2]
        .call_held(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await
        .expect("the leave commits while Bea is away");
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[0], &gid, &cat).await
        })
        .await,
        "Ann applied the leave"
    );
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    let new = generation(&nodes[0], &gid, &cat)
        .await
        .expect("Ann holds Cat again");
    // Ann's grow reaches Bea first; Cat's chain stays out of her reach.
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
        eventually(&sim, LIMIT * 4, || async {
            generation(&nodes[1], &gid, &cat).await == Some(new)
        })
        .await,
        "Bea applied the grow first"
    );
    assert_eq!(
        dm_cursor(&nodes[1], &cat).await,
        before,
        "nothing of Cat's chain was read yet"
    );
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 8, || async {
            dm_cursor(&nodes[1], &cat).await >= before + 3
        })
        .await,
        "Bea's cursor passed accept(0), leave(0) and accept(B)"
    );
    let id = parse_group_id(&gid).expect("a group id");
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            nodes[1]
                .host
                .friend_host()
                .group_dm()
                .expect("Bea's store")
                .latest_sender_key(&id, &cat)
                .await
                .expect("read")
                .is_some()
        })
        .await,
        "Bea holds Cat's key of generation B (her earlier keys went with the re-admission)"
    );
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "friends room").await;
}

/// How many of `node`'s queued handshake rows to `peer` carry a leave.
async fn queued_leaves(node: &SimNode, peer: &str) -> i64 {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let stream = format!("friend_handshake:{peer}");
    db.call(move |c| {
        c.query_row(
            "SELECT count(*) FROM outbox WHERE stream = ?1 AND client_id LIKE 'GroupDmLeave:%'",
            [stream],
            |r| r.get(0),
        )
    })
    .await
    .expect("the outbox read")
}

/// Review of #124, finding 4 end to end: Cat leaves while Bea is
/// unreachable, so her leave to Bea stays queued. Someone else who knows
/// the room's id signs an invite naming it and listing Bea and Cat. Cat's
/// real host receives it as an invite of a group she does not hold, yet
/// her queued leave stays: only the room's creator could re-admit her.
/// Once Bea is reachable, the leave lands.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_forged_invite_naming_a_left_room_keeps_the_queued_leave() {
    let (sim, nodes, gid) = one_room(302).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    accept(&nodes[2], &gid).await;
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "before").await;
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![0, 2],
    });
    nodes[2]
        .call_held(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await
        .expect("the leave commits while Bea is unreachable");
    assert!(
        eventually(&sim, LIMIT, || async {
            queued_leaves(&nodes[2], &bea).await == 1
        })
        .await,
        "Cat's leave to Bea is queued"
    );
    let forger = rekindle_crypto::Identity::generate();
    let member = |identity: String| rekindle_types::group_dm::GroupDmRosterMember {
        membership_generation: [0; 16],
        identity,
        profile_record_key: format!("VLD0:{}", "p".repeat(43)),
        display_name: "member".to_owned(),
    };
    let roster = rekindle_dm::Roster::new(vec![
        member(forger.public_key_hex()),
        member(bea.clone()),
        member(cat.clone()),
    ])
    .expect("a roster");
    let id = parse_group_id(&gid).expect("a group id");
    let signed = rekindle_dm::build_invite(
        id,
        "one room",
        &roster,
        &rekindle_secrets::group_dm::GroupSenderKey::new(0, [4; 32]),
        &format!("VLD0:{}", "c".repeat(43)),
        rekindle_dm::group::RendezvousPlan {
            record_key: &format!("VLD0:{}", "r".repeat(43)),
            slots: &[0, 1, 2],
        },
        |bytes| forger.sign(bytes).to_bytes(),
    )
    .expect("signed");
    let invite = rekindle_dm::group::for_recipient(
        &signed,
        &cat,
        &rekindle_dm::RendezvousMint {
            record_key: format!("VLD0:{}", "r".repeat(43)),
            writers: (0..8).map(|i| format!("VLD0:writer-{i}")).collect(),
        },
    )
    .expect("Cat's copy");
    let cat_deps = nodes[2].host.friend_host().group_dm().expect("Cat's store");
    rekindle_dm::on_invite(cat_deps.as_ref(), &forger.public_key_hex(), invite)
        .await
        .expect("a verified invite of a group Cat does not hold");
    assert_eq!(
        queued_leaves(&nodes[2], &bea).await,
        1,
        "an invite the room's creator did not sign cancels nothing"
    );
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[1], &gid, &cat).await
        })
        .await,
        "the queued leave reached Bea"
    );
}
