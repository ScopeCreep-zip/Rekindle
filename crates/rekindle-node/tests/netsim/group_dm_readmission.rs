//! A member re-admitted at a new membership generation starts a fresh
//! pairwise session with every co-member who is not their friend: the
//! signed roster that changes their admission ends what the previous one
//! left, on both sides, whichever of the departure and the grow arrives
//! first (defect 83).

use rekindle_dm::Roster;
use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::{Fault, Netsim};
use rekindle_transport::operations::group_dm::parse_group_id;

use crate::group_dm::{reads, send, view};
use crate::group_dm_departure::{accept, pending, roster_has, setup, withdrawn, Departure};
use crate::harness::{eventually, start, SimNode};
use crate::pair::{befriend, key, LIMIT};

/// Ann, friends with Bea and Cat, who are not friends of each other, makes
/// one room of the three; Bea accepts, Cat holds the invite. The room is
/// the only group Bea and Cat share, so a departure from it ends their
/// pairwise state on the side that applies it.
pub(crate) async fn one_room(seed: u64) -> (Netsim, Vec<SimNode>, String) {
    let (sim, mut nodes) = start(3, seed).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "one room".to_owned(),
                members: vec![key(&nodes[1]), key(&nodes[2])],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    accept(&nodes[1], &gid).await;
    (sim, nodes, gid)
}

/// The departure lands everywhere, then Ann invites Cat again, she
/// accepts, and Bea and Cat (and Ann and Cat) read each other both ways.
async fn departs_then_returns(kind: Departure, sim: &Netsim, nodes: &[SimNode], gid: &str) {
    let cat = key(&nodes[2]);
    nodes[2]
        .ok(IpcRequest::GroupDm(kind.request(gid.to_owned())))
        .await;
    withdrawn(sim, nodes, gid).await;
    invite(&nodes[0], gid, &cat).await;
    assert!(eventually(sim, LIMIT, || pending(&nodes[2], gid)).await);
    accept(&nodes[2], gid).await;
    assert!(eventually(sim, LIMIT, || roster_has(&nodes[1], gid, &cat)).await);
    read_both_ways(sim, &nodes[1], &nodes[2], gid, "returned").await;
    read_both_ways(sim, &nodes[0], &nodes[2], gid, "creator").await;
}

/// Order A, decline: the room is the only one Bea and Cat share.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_who_declined_the_only_shared_room_returns_and_both_read() {
    let (sim, nodes, gid) = one_room(291).await;
    departs_then_returns(Departure::Decline, &sim, &nodes, &gid).await;
}

/// Order A, leave: Cat accepted and talked in the room, left, and returns.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_who_left_the_only_shared_room_returns_and_both_read() {
    let (sim, nodes, gid) = one_room(292).await;
    accept(&nodes[2], &gid).await;
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "before").await;
    departs_then_returns(Departure::Leave, &sim, &nodes, &gid).await;
}

pub(crate) async fn invite(node: &SimNode, gid: &str, member: &str) {
    node.ok(IpcRequest::GroupDm(GroupDmRequest::Invite {
        group_id: gid.to_owned(),
        members: vec![member.to_owned()],
    }))
    .await;
}

/// `a` and `b` each read what the other sends in `gid`.
pub(crate) async fn read_both_ways(sim: &Netsim, a: &SimNode, b: &SimNode, gid: &str, tag: &str) {
    for (from, to) in [(a, b), (b, a)] {
        let body = format!("{tag} from {}", from.index);
        send(from, gid, &body).await;
        assert!(
            eventually(sim, LIMIT * 4, || reads(to, gid, &body)).await,
            "node {} reads node {}'s message ({tag})",
            to.index,
            from.index
        );
    }
}

/// Order A: Cat's decline lands everywhere, then Ann invites her again and
/// she accepts. Bea and Cat, not friends, read each other both ways.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_declined_member_invited_again_reads_and_is_read_both_ways() {
    let (sim, nodes, gid) = setup(Departure::Decline).await;
    let cat = key(&nodes[2]);
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await;
    withdrawn(&sim, &nodes, &gid).await;
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    assert!(eventually(&sim, LIMIT, || roster_has(&nodes[1], &gid, &cat)).await);
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "after the re-invite").await;
    read_both_ways(&sim, &nodes[0], &nodes[2], &gid, "creator").await;
}

/// Order B: Bea cannot hear Cat while Cat declines, so Ann's grow
/// re-admitting her reaches Bea while Bea still holds the old admission.
/// Bea applies it as a re-admission; the late decline is refused by its
/// generation; Bea and Cat read each other both ways.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_grow_before_the_decline_re_admits_and_both_read() {
    let (sim, nodes, gid) = one_room(293).await;
    let cat = key(&nodes[2]);
    sim.fault(Fault::Partition {
        a: vec![1],
        b: vec![2],
    });
    nodes[2]
        .call_held(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await
        .expect("the decline commits while Bea is unreachable");
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[0], &gid, &cat).await
        })
        .await,
        "Ann applied the decline"
    );
    assert!(roster_has(&nodes[1], &gid, &cat).await, "Bea missed it");
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    let before = view(&nodes[1], &gid).await.expect("Bea's room");
    accept(&nodes[2], &gid).await;
    sim.fault(Fault::Heal);
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            view(&nodes[1], &gid)
                .await
                .is_some_and(|v| v.members.len() == before.members.len())
        })
        .await
    );
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "grow first").await;
    assert!(
        roster_has(&nodes[1], &gid, &cat).await,
        "the late decline of the ended admission leaves Cat on Bea's roster"
    );
}

/// An ordinary grow (a fourth member) ends no session between the members
/// it keeps: Bea and Cat, and the newcomer with each, read both ways.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_ordinary_grow_keeps_every_pairwise_session() {
    let (sim, mut nodes) = crate::harness::start(4, 283).await;
    let gid = crate::group_dm::three_members(&sim, &mut nodes[..3]).await;
    nodes[3].unlock_new_identity("Dan").await;
    crate::pair::befriend(&sim, &nodes[3], &nodes[0]).await;
    let dan = key(&nodes[3]);
    invite(&nodes[0], &gid, &dan).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[3], &gid)).await);
    accept(&nodes[3], &gid).await;
    for node in &nodes[1..3] {
        assert!(eventually(&sim, LIMIT, || roster_has(node, &gid, &dan)).await);
    }
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "kept").await;
    read_both_ways(&sim, &nodes[3], &nodes[1], &gid, "newcomer").await;
    read_both_ways(&sim, &nodes[3], &nodes[2], &gid, "newcomer").await;
}

/// Every member of `one_room` holds the room, Cat included.
async fn all_in(seed: u64) -> (Netsim, Vec<SimNode>, String) {
    let (sim, nodes, gid) = one_room(seed).await;
    accept(&nodes[2], &gid).await;
    let cat = key(&nodes[2]);
    assert!(eventually(&sim, LIMIT, || roster_has(&nodes[1], &gid, &cat)).await);
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "before").await;
    (sim, nodes, gid)
}

/// Ann's stored roster for `gid`, changed by `edit`: a faulty or hostile
/// creator's state, which the next roster Ann signs carries.
pub(crate) async fn creator_edits(node: &SimNode, gid: &str, edit: impl FnOnce(Roster) -> Roster) {
    let id = parse_group_id(gid).expect("a group id");
    let host = node.host.friend_host();
    let deps = host.group_dm().expect("the creator's group store");
    let held = deps.group(&id).await.expect("read").expect("the room");
    deps.update_group(&id, &edit(held.roster), held.epoch)
        .await
        .expect("the creator's roster is stored");
}

/// A creator re-admits Cat, who never left, at a new generation in the
/// roster it signs when it adds Dan. The grow reaches both Bea and Cat:
/// Bea ends her session with Cat, Cat ends hers with every co-member, and
/// the first contacts that follow restore reading both ways.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_creator_re_admitting_a_member_who_never_left_restores_reading() {
    let (sim, mut nodes) = start(4, 294).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat", "Dan"]) {
        node.unlock_new_identity(name).await;
    }
    for i in 1..4 {
        befriend(&sim, &nodes[i], &nodes[0]).await;
    }
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "one room".to_owned(),
                members: vec![key(&nodes[1]), key(&nodes[2])],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..3] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
        accept(node, &gid).await;
    }
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "before").await;
    let cat = key(&nodes[2]);
    creator_edits(&nodes[0], &gid, |roster| {
        let members = roster
            .into_members()
            .into_iter()
            .map(|mut m| {
                if m.identity == cat {
                    m.membership_generation[0] ^= 0xff;
                }
                m
            })
            .collect();
        Roster::from_stored(members).expect("the edited roster")
    })
    .await;
    let dan = key(&nodes[3]);
    invite(&nodes[0], &gid, &dan).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[3], &gid)).await);
    accept(&nodes[3], &gid).await;
    for node in &nodes[1..3] {
        assert!(eventually(&sim, LIMIT, || roster_has(node, &gid, &dan)).await);
    }
    read_both_ways(&sim, &nodes[1], &nodes[2], &gid, "re-admitted").await;
    read_both_ways(&sim, &nodes[3], &nodes[2], &gid, "newcomer").await;
    read_both_ways(&sim, &nodes[3], &nodes[1], &gid, "newcomer").await;
}

/// A creator that equivocates: Bea receives a roster re-admitting Cat at
/// a new generation, Cat receives nothing she can apply (an invite to a
/// room she holds). The split is the creator's power (D9) and is not
/// recovered: Bea and Cat no longer read each other (Bea dropped the key
/// of Cat's ended admission, her rotation skips Cat, and Cat, whose
/// admission did not change for her, sends no join), and Cat no longer
/// reads the creator, whose rotation went to the roster she sent; the
/// creator still reads Cat, and the creator and Bea read each other. It
/// is visible on the side that ended its session: Bea logs, with a tag
/// only, that she archived it and the next frame opens afresh. Cat, whose
/// admission did not change for her, ends nothing and logs nothing.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn an_equivocating_creator_split_is_visible_on_the_side_that_ended() {
    let (sim, nodes, gid) = all_in(295).await;
    let cat = key(&nodes[2]);
    let bea = key(&nodes[1]);
    creator_edits(&nodes[0], &gid, |roster| {
        roster.without(&cat).expect("the room without Cat")
    })
    .await;
    invite(&nodes[0], &gid, &cat).await;
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !crate::logs::logged(1, &["previous group admission archived"]).is_empty()
        })
        .await,
        "Bea ended her session with the re-admitted Cat"
    );
    send(&nodes[2], &gid, "Cat after the split").await;
    assert!(
        !eventually(&sim, LIMIT * 4, || {
            reads(&nodes[1], &gid, "Cat after the split")
        })
        .await,
        "Bea does not read Cat: she dropped the key of Cat's ended admission and awaits a join \
         that Cat, whose admission did not change for her, never sends"
    );
    send(&nodes[1], &gid, "Bea after the split").await;
    assert!(
        !eventually(&sim, LIMIT * 4, || {
            reads(&nodes[2], &gid, "Bea after the split")
        })
        .await,
        "Cat does not read Bea: Bea's rotation skips the member she re-admitted, and Cat, \
         whose admission did not change for her, sends no join to be answered"
    );
    assert!(
        crate::logs::logged(2, &["previous group admission"]).is_empty(),
        "Cat's own admission did not change: she ends nothing"
    );
    for line in crate::logs::logged(1, &["previous group admission archived"]) {
        assert!(
            !line.contains(&cat) && !line.contains(&bea),
            "tag only: {line}"
        );
        assert!(!line.contains(&gid), "no group id: {line}");
    }
    read_both_ways(&sim, &nodes[0], &nodes[1], &gid, "creator and Bea").await;
    send(&nodes[0], &gid, "Ann after the split").await;
    send(&nodes[2], &gid, "Cat to Ann after the split").await;
    assert!(
        eventually(&sim, LIMIT * 4, || {
            reads(&nodes[0], &gid, "Cat to Ann after the split")
        })
        .await,
        "the creator still reads Cat"
    );
    assert!(
        !eventually(&sim, LIMIT * 4, || reads(
            &nodes[2],
            &gid,
            "Ann after the split"
        ))
        .await,
        "Cat does not read the creator: the creator's rotation went to the roster she sent, \
         and Cat refused the invite that carried her new key (she holds the room)"
    );
}

/// `node`'s session with `peer`: (held, established).
/// The base key of `node`'s active session toward `peer`, if any.
pub(crate) async fn active_base_key(node: &SimNode, peer: &str) -> Option<[u8; 32]> {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let owner = host.local_party().expect("unlocked").owner();
    let address = rekindle_transport::operations::dm::frame::peer_address(peer).expect("a key");
    rekindle_db::ratchet::active_base_key(&db, &owner, &address)
        .await
        .expect("read")
}

/// A fingerprint of `node`'s stored session record toward `peer`: equal
/// before and after exactly when nothing was stored over it, archived
/// sessions included.
pub(crate) async fn record_digest(node: &SimNode, peer: &str) -> [u8; 32] {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let owner = host.local_party().expect("unlocked").owner();
    let address = rekindle_transport::operations::dm::frame::peer_address(peer).expect("a key");
    rekindle_db::ratchet::record_digest(&db, &owner, &address)
        .await
        .expect("read")
}

pub(crate) async fn session(node: &SimNode, peer: &str) -> (bool, bool) {
    let host = node.host.friend_host();
    let db = host.db().expect("the DB");
    let owner = host.local_party().expect("unlocked").owner();
    let address = rekindle_transport::operations::dm::frame::peer_address(peer).expect("a key");
    (
        rekindle_db::ratchet::has_session(&db, &owner, &address)
            .await
            .expect("read"),
        rekindle_db::ratchet::is_established(&db, &owner, &address)
            .await
            .expect("read"),
    )
}

/// The consumed init: Bea's frames cannot leave her, so Cat holds no
/// session with Bea when she declines, and her decline goes as a
/// PreKeyInit. Bea opens it, applies the decline and ends the session;
/// Cat never hears back, so hers stays pending. Re-admitted, Cat ends it
/// with the rest of her previous admission (her admission changed), and
/// her accept opens a fresh session from Bea's prekeys instead of riding a
/// ratchet frame into the one Bea erased. Then Bea's frames flow again,
/// her late copies included, and both read each other.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_returning_member_whose_departure_init_was_consumed_starts_fresh() {
    let (sim, mut nodes) = start(3, 296).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "one room".to_owned(),
                members: vec![bea.clone(), cat.clone()],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    accept(&nodes[1], &gid).await;
    assert_eq!(
        session(&nodes[2], &bea).await,
        (false, false),
        "nothing of Bea's reached Cat"
    );
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await;
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[1], &gid, &cat).await
        })
        .await,
        "Bea applied the decline"
    );
    assert!(
        !session(&nodes[1], &cat).await.1,
        "Bea ended the session Cat's decline opened (her own unanswered init may stay)"
    );
    assert_eq!(
        session(&nodes[2], &bea).await,
        (true, false),
        "Cat's decline init is pending on her side"
    );
    invite(&nodes[0], &gid, &cat).await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 0,
    });
    assert!(eventually(&sim, LIMIT * 4, || roster_has(&nodes[1], &gid, &cat)).await);
    read_both_ways(&sim, &nodes[2], &nodes[1], &gid, "consumed init").await;
}

/// A member who departs and never returns. While Bea's frames cannot leave
/// her, Cat declines (as a PreKeyInit) and Bea applies it, ending every
/// session with Cat. (a) Once Bea's queued rows to Cat settle,
/// nothing shared remains, and Bea holds no session with Cat at all. (b)
/// Cat's later answer (a departure again, over her session) is refused or
/// applied as a no-op, and leaves no session established toward her.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_who_never_returns_leaves_no_session_behind() {
    let (sim, mut nodes) = start(3, 297).await;
    for (node, name) in nodes.iter_mut().zip(["Ann", "Bea", "Cat"]) {
        node.unlock_new_identity(name).await;
    }
    befriend(&sim, &nodes[1], &nodes[0]).await;
    befriend(&sim, &nodes[2], &nodes[0]).await;
    let (bea, cat) = (key(&nodes[1]), key(&nodes[2]));
    let gid: String = serde_json::from_value(
        nodes[0]
            .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                name: "one room".to_owned(),
                members: vec![bea.clone(), cat.clone()],
                origin_peer: None,
            }))
            .await,
    )
    .expect("the group id");
    for node in &nodes[1..] {
        assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
    }
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 1000,
    });
    accept(&nodes[1], &gid).await;
    let id = parse_group_id(&gid).expect("a group id");
    let generation = nodes[2]
        .host
        .friend_host()
        .group_dm()
        .expect("Cat's store")
        .invites()
        .await
        .expect("invites")
        .into_iter()
        .find(|i| i.invite.group_id == id)
        .and_then(|i| {
            rekindle_dm::verify_invite(&i.invite, &i.from)
                .ok()?
                .member(&cat)
                .map(|m| m.membership_generation)
        })
        .expect("Cat's generation");
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await;
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            !roster_has(&nodes[1], &gid, &cat).await
        })
        .await,
        "Bea applied the decline"
    );
    assert!(
        !session(&nodes[1], &cat).await.1,
        "nothing established toward Cat"
    );
    sim.fault(Fault::DropFrom {
        node: 1,
        per_mille: 0,
    });
    assert!(
        eventually(&sim, LIMIT * 4, || async {
            session(&nodes[1], &cat).await == (false, false)
        })
        .await,
        "(a) once Bea's rows to Cat settle, no session with Cat remains"
    );
    // (b) Cat answers anyway, over whatever session she holds.
    let cat_host = nodes[2].host.friend_host();
    let _ = rekindle_transport::operations::dm::send_to_peer_call(
        cat_host.as_ref(),
        &bea,
        &Departure::Decline.frame(id, generation),
    )
    .await;
    assert!(
        !eventually(&sim, LIMIT * 2, || async {
            session(&nodes[1], &cat).await.1
        })
        .await,
        "(b) no session toward the departed non-member becomes established"
    );
}
