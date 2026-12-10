//! Group departures are local immediately, retried to non-friends, and
//! scoped to the admission they withdraw from.

use rekindle_codec::capnp_codec::direct::{DirectBody, GroupDmDecline, GroupDmLeave};
use rekindle_crypto::signal::prekey_record::{PrekeyAction, RETIRED_ARCHIVE_MS};
use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest};
use rekindle_netsim::{Fault, Netsim};
use rekindle_records::port::RouteClass;
use rekindle_transport::operations::dm::{handshake, send_to_peer_call};
use rekindle_transport::operations::group_dm::parse_group_id;
use rekindle_types::dht_layout::prekeys::{slot_subkey, FIRST_SLOT, SLOT_COUNT};

use crate::group_dm::{reads, send, three_members, view};
use crate::group_dm_first_contact::invited;
use crate::harness::{eventually, start, SimNode};
use crate::pair::{key, LIMIT};

#[derive(Clone, Copy)]
pub(crate) enum Departure {
    Leave,
    Decline,
}

impl Departure {
    pub(crate) fn request(self, group_id: String) -> GroupDmRequest {
        match self {
            Self::Leave => GroupDmRequest::Leave { group_id },
            Self::Decline => GroupDmRequest::Decline { group_id },
        }
    }

    pub(crate) fn frame(self, group_id: [u8; 16], membership_generation: [u8; 16]) -> DirectBody {
        match self {
            Self::Leave => DirectBody::GroupDmLeave(GroupDmLeave {
                group_id,
                membership_generation,
                epoch: 0,
            }),
            Self::Decline => DirectBody::GroupDmDecline(GroupDmDecline {
                group_id,
                membership_generation,
            }),
        }
    }
}

pub(crate) async fn pending(node: &SimNode, gid: &str) -> bool {
    view(node, gid).await.is_some_and(|v| v.pending)
}

pub(crate) async fn accept(node: &SimNode, gid: &str) {
    node.ok(IpcRequest::GroupDm(GroupDmRequest::Accept {
        group_id: gid.to_owned(),
    }))
    .await;
}

pub(crate) async fn setup(kind: Departure) -> (Netsim, Vec<SimNode>, String) {
    let (sim, mut nodes) = start(3, 281).await;
    // This also establishes Cat and Bea's pairwise session, so both
    // scenarios exercise a ratchet departure over the handshake stream.
    let mut gid = three_members(&sim, &mut nodes).await;
    if matches!(kind, Departure::Decline) {
        gid = serde_json::from_value(
            nodes[0]
                .ok(IpcRequest::GroupDm(GroupDmRequest::Create {
                    name: "another room".to_owned(),
                    members: vec![key(&nodes[1]), key(&nodes[2])],
                    origin_peer: None,
                }))
                .await,
        )
        .expect("the second group id");
        for node in &nodes[1..] {
            assert!(eventually(&sim, LIMIT, || pending(node, &gid)).await);
        }
        accept(&nodes[1], &gid).await;
    }
    (sim, nodes, gid)
}

pub(crate) async fn roster_has(node: &SimNode, gid: &str, member: &str) -> bool {
    view(node, gid)
        .await
        .expect("the remaining member still holds the room")
        .members
        .iter()
        .any(|m| m.key == member)
}

pub(crate) async fn withdrawn(sim: &Netsim, nodes: &[SimNode], gid: &str) {
    let cat = key(&nodes[2]);
    for node in &nodes[..2] {
        assert!(
            eventually(sim, LIMIT * 4, || async {
                !roster_has(node, gid, &cat).await
            })
            .await,
            "node {} removed Cat from its roster",
            node.index
        );
    }
}

async fn handshake_attempts(node: &SimNode, peer: &str, kind: &str) -> u32 {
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
        .filter(|row| row.client_id.starts_with(kind))
        .map(|row| row.attempts)
        .max()
        .unwrap_or(0)
}

async fn retry_after_route_death(kind: Departure) {
    let (sim, nodes, gid) = setup(kind).await;
    let bea = key(&nodes[1]);
    let cat = key(&nodes[2]);
    let prefix = handshake::client_prefix(
        kind.frame(parse_group_id(&gid).expect("a group id"), [0; 16])
            .type_id(),
    );
    // The published route acts alive to its owner while losing traffic
    // from outside. Cat's first departure attempt goes into that route.
    sim.fault(Fault::OutsideDead {
        node: 1,
        class: RouteClass::General,
    });
    nodes[2]
        .call_held(IpcRequest::GroupDm(kind.request(gid.clone())))
        .await
        .expect("the departure review commits while Bea's route is dead");
    assert!(view(&nodes[2], &gid).await.is_none(), "Cat leaves locally");
    let retried = eventually(&sim, LIMIT, || async {
        handshake_attempts(&nodes[2], &bea, &prefix).await >= 2
    })
    .await;
    assert!(
        roster_has(&nodes[1], &gid, &cat).await,
        "Bea missed the departure"
    );
    // The owner now learns of the dead route and publishes a replacement.
    sim.fault(Fault::RouteDeath { node: 1 });
    withdrawn(&sim, &nodes, &gid).await;
    assert!(
        retried,
        "the departure remained queued after two lost attempts"
    );
}

async fn ignores_previous_admission(kind: Departure) {
    let (sim, nodes, gid) = setup(kind).await;
    let id = parse_group_id(&gid).expect("a group id");
    let cat = key(&nodes[2]);
    let ann = key(&nodes[0]);
    let host = nodes[0].host.friend_host();
    let deps = host.group_dm().expect("Ann's group store");
    let initial = deps.group(&id).await.expect("read group").expect("group");
    let generation = initial
        .roster
        .member(&cat)
        .expect("Cat on initial roster")
        .membership_generation;
    let old = kind.frame(id, generation);

    nodes[2]
        .ok(IpcRequest::GroupDm(kind.request(gid.clone())))
        .await;
    withdrawn(&sim, &nodes, &gid).await;
    let creator = view(&nodes[0], &gid).await.expect("the creator's room");
    assert_eq!(
        creator.members.len(),
        2,
        "one slot reopened after departure"
    );
    assert_eq!(
        creator.invite_refused, None,
        "the creator may re-invite Cat"
    );
    assert_eq!(creator.rename_refused, None, "the creator may still rename");
    nodes[0]
        .ok(IpcRequest::GroupDm(GroupDmRequest::Invite {
            group_id: gid.clone(),
            members: vec![cat.clone()],
        }))
        .await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    assert!(eventually(&sim, LIMIT, || roster_has(&nodes[1], &gid, &cat)).await);

    let added = deps.group(&id).await.expect("read group").expect("group");
    assert_ne!(
        added
            .roster
            .member(&cat)
            .expect("Cat on grown roster")
            .membership_generation,
        generation
    );
    // Re-encrypt the old body so the Double Ratchet accepts it and the
    // lifecycle sees it. Replaying identical ciphertext only tests the ratchet.
    let cat_host = nodes[2].host.friend_host();
    let receipt = send_to_peer_call(cat_host.as_ref(), &ann, &old)
        .await
        .expect("Ann receipts the old-generation departure");
    assert!(receipt.is_none(), "Ann sends an empty receipt");
    assert!(
        !eventually(&sim, LIMIT, || async {
            !roster_has(&nodes[0], &gid, &cat).await
        })
        .await,
        "the departure from the previous admission must leave Cat on Ann's roster"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn group_dm_leave_retries_after_route_death() {
    retry_after_route_death(Departure::Leave).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn group_dm_decline_retries_after_route_death() {
    retry_after_route_death(Departure::Decline).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn group_dm_decline_retries_a_rejected_first_contact() {
    let (sim, mut nodes) = start(3, 281).await;
    let gid = invited(&sim, &mut nodes).await;
    let bea = &nodes[1];
    let cat = &nodes[2];
    let profile = bea.prekey_status().await.record_key.expect("prekey record");
    let owner = sim.owner_keypair(&profile).expect("record owner");
    for index in 1..SLOT_COUNT {
        sim.forge_write(&profile, slot_subkey(index), Vec::new(), &owner)
            .expect("leave one advertised slot");
    }
    // The only advertised slot has expired out of Bea's local archive.
    // Cat's first init names it; the retry can use the last-resort key.
    let host = bea.host.friend_host();
    let db = host.db().expect("Bea's DB");
    let local = host.local_party().expect("Bea's identity");
    rekindle_db::prekeys::apply_maintenance(
        &db,
        &local,
        vec![PrekeyAction::FillSlot { subkey: FIRST_SLOT }],
    )
    .await
    .expect("replace the slot locally");
    let swept =
        rekindle_db::prekeys::sweep_archive(&db, &local.owner(), local.now_ms + RETIRED_ARCHIVE_MS)
            .await
            .expect("expire the retired slot");
    assert!(swept.prekeys >= 2);

    accept(bea, &gid).await;
    cat.ok(IpcRequest::GroupDm(Departure::Decline.request(gid.clone())))
        .await;
    assert!(view(cat, &gid).await.is_none(), "Cat declines locally");
    withdrawn(&sim, &nodes, &gid).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn group_dm_late_leave_preserves_readded_member() {
    ignores_previous_admission(Departure::Leave).await;
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn group_dm_late_decline_preserves_readded_member() {
    ignores_previous_admission(Departure::Decline).await;
}

/// Cat leaves and Ann adds her again; her post after the rejoin reaches
/// Bea, who is not her friend, and Bea's reply reaches her (the cross
/// run's group-cara-rejoins-and-posts, on 72eae1159: Bea never read it).
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_member_who_left_and_was_added_again_is_read_by_a_non_friend() {
    let (sim, nodes, gid) = setup(Departure::Leave).await;
    let cat = key(&nodes[2]);
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await;
    withdrawn(&sim, &nodes, &gid).await;
    nodes[0]
        .ok(IpcRequest::GroupDm(GroupDmRequest::Invite {
            group_id: gid.clone(),
            members: vec![cat.clone()],
        }))
        .await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    send(&nodes[2], &gid, "Cat after rejoining").await;
    for reader in &nodes[..2] {
        assert!(
            eventually(&sim, LIMIT * 2, || reads(
                reader,
                &gid,
                "Cat after rejoining"
            ))
            .await,
            "node {} reads Cat's post after her rejoin",
            reader.index
        );
    }
    send(&nodes[1], &gid, "Bea answers Cat").await;
    assert!(
        eventually(&sim, LIMIT * 2, || reads(
            &nodes[2],
            &gid,
            "Bea answers Cat"
        ))
        .await,
        "Cat reads Bea's reply after her rejoin"
    );
}

/// As above, but Cat's first contact to Bea after the rejoin goes into a
/// route that drops traffic from outside, and stays that way: Bea reads
/// the durable copy Cat's first contact writes to her column of the
/// group's rendezvous record (`dm::group_first_contact`), so her post
/// reaches Bea with no call answered.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_rejoined_members_lost_first_contact_reaches_a_non_friend_by_the_rendezvous_record() {
    let (sim, nodes, gid) = setup(Departure::Leave).await;
    let cat = key(&nodes[2]);
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await;
    withdrawn(&sim, &nodes, &gid).await;
    nodes[0]
        .ok(IpcRequest::GroupDm(GroupDmRequest::Invite {
            group_id: gid.clone(),
            members: vec![cat.clone()],
        }))
        .await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    assert!(eventually(&sim, LIMIT, || roster_has(&nodes[1], &gid, &cat)).await);
    sim.fault(Fault::OutsideDead {
        node: 1,
        class: RouteClass::General,
    });
    accept(&nodes[2], &gid).await;
    send(&nodes[2], &gid, "Cat after rejoining").await;
    assert!(
        eventually(&sim, LIMIT * 2, || reads(
            &nodes[1],
            &gid,
            "Cat after rejoining"
        ))
        .await,
        "Bea reads Cat's post while her route takes nothing from outside"
    );
}

/// A post still queued when its writer leaves is never attempted into
/// the group it left, and does not hold back what the writer posts after
/// being added again (defect 57 and the cross run's rejoin on 72eae1159).
/// Cat's post waits on its chain append while her DHT is offline (its
/// hint goes at once, while she is a member); she leaves, her DHT comes
/// back, Ann adds her again and her next post reaches Ann and Bea. On
/// trunk the queued row was first attempted after the leave and wedged
/// the group's stream, so the post after the rejoin stayed queued.
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_post_queued_at_a_leave_does_not_hold_back_the_posts_after_a_rejoin() {
    let (sim, nodes, gid) = setup(Departure::Leave).await;
    let cat = key(&nodes[2]);
    sim.fault(Fault::DhtOffline {
        node: 2,
        offline: true,
    });
    send(&nodes[2], &gid, "Cat before leaving").await;
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await;
    withdrawn(&sim, &nodes, &gid).await;
    sim.fault(Fault::DhtOffline {
        node: 2,
        offline: false,
    });
    nodes[0]
        .ok(IpcRequest::GroupDm(GroupDmRequest::Invite {
            group_id: gid.clone(),
            members: vec![cat.clone()],
        }))
        .await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    send(&nodes[2], &gid, "Cat after rejoining").await;
    for reader in &nodes[..2] {
        assert!(
            eventually(&sim, LIMIT * 2, || reads(
                reader,
                &gid,
                "Cat after rejoining"
            ))
            .await,
            "node {} reads Cat's post after her rejoin",
            reader.index
        );
    }
}

/// Bea, who is not Cat's friend and did not add her again, posts before
/// Cat leaves, while she is out, and after Ann adds her again; Cat's post
/// after the rejoin reaches Bea, and Bea's reaches Ann and Cat. Cat's
/// leave forgets her group chain, so her accept makes a fresh one whose
/// seqs start at 1 again: Bea's cursor on Cat, kept from the old chain,
/// passed them as read until a changed chain reset it
/// (`group_dms::put_chain`). Found by the two-machine run of #113 on
/// fbaa346bc (group-cara-rejoins-and-posts on Bob's side).
#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_non_friends_post_after_a_rejoin_reaches_the_inviter_and_the_rejoined_member() {
    let (sim, nodes, gid) = setup(Departure::Leave).await;
    let cat = key(&nodes[2]);
    send(&nodes[1], &gid, "Bea before Cat leaves").await;
    for reader in [&nodes[0], &nodes[2]] {
        assert!(
            eventually(&sim, LIMIT * 2, || reads(
                reader,
                &gid,
                "Bea before Cat leaves"
            ))
            .await,
            "node {} reads Bea's post before the leave",
            reader.index
        );
    }
    nodes[2]
        .ok(IpcRequest::GroupDm(Departure::Leave.request(gid.clone())))
        .await;
    withdrawn(&sim, &nodes, &gid).await;
    send(&nodes[1], &gid, "Bea while Cat is out").await;
    assert!(
        eventually(&sim, LIMIT * 2, || reads(
            &nodes[0],
            &gid,
            "Bea while Cat is out"
        ))
        .await,
        "Ann reads Bea's post while Cat is out"
    );
    nodes[0]
        .ok(IpcRequest::GroupDm(GroupDmRequest::Invite {
            group_id: gid.clone(),
            members: vec![cat.clone()],
        }))
        .await;
    assert!(eventually(&sim, LIMIT, || pending(&nodes[2], &gid)).await);
    accept(&nodes[2], &gid).await;
    send(&nodes[2], &gid, "Cat after rejoining").await;
    assert!(
        eventually(&sim, LIMIT * 2, || reads(
            &nodes[1],
            &gid,
            "Cat after rejoining"
        ))
        .await,
        "Bea reads Cat's post after her rejoin"
    );
    send(&nodes[1], &gid, "Bea to Cat after she rejoined").await;
    for reader in [&nodes[0], &nodes[2]] {
        assert!(
            eventually(&sim, LIMIT * 2, || reads(
                reader,
                &gid,
                "Bea to Cat after she rejoined"
            ))
            .await,
            "node {} reads Bea's post after Cat's rejoin",
            reader.index
        );
    }
}
