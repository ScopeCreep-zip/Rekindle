//! Roster growth (plan E7.2 G8): only the creator grows the roster, up to
//! eight; every member, old and new, ends up holding every key, and a
//! newcomer reads nothing from before the grow.

use super::*;

/// Ann (the creator) invites Dan into the room of three; Bea and Cy apply
/// the grow and rotate; Dan accepts. The grow's frames.
async fn four() -> (Host, Host, Host, Host, GroupId, Grown) {
    let (ann, bea, cy, gid) = three().await;
    let dan = Host::new(4);
    let grown = grow_with(&ann, &gid, vec![member_of(&dan.key)])
        .await
        .expect("grow");
    assert_eq!(recipients(&grown.invites), vec![dan.id()]);
    assert_eq!(recipients(&grown.grows), vec![bea.id(), cy.id()]);
    let hosts = [&ann, &bea, &cy, &dan];
    for h in [&bea, &cy] {
        let out = on_roster_grow(h, &ann.id(), &frame_for(&grown.grows, &h.id()))
            .await
            .expect("grow applies")
            .expect("a rotation");
        assert!(!out.to.contains(&dan.id()), "only the members it had");
        deliver_keys(&hosts, h, out).await;
    }
    on_invite(&dan, &ann.id(), frame_for(&grown.invites, &dan.id()))
        .await
        .expect("invite");
    let out = accept(&dan, &gid, &dan.chain()).await.expect("accept");
    deliver_keys(&hosts, &dan, out).await;
    (ann, bea, cy, dan, gid, grown)
}

#[tokio::test]
async fn a_grown_room_of_four_reads_each_other() {
    let (ann, bea, cy, dan, gid, grown) = four().await;
    let hosts = [&ann, &bea, &cy, &dan];
    for h in hosts {
        assert_eq!(h.groups.lock()[&gid].roster.members().len(), 4);
    }
    for sender in hosts {
        let content = seal_for_send(sender, &gid, b"hi four").await.expect("seal");
        // The members it had rotated on the grow; Dan's key is its first.
        let epoch = u32::from(sender.id() != dan.id());
        assert_eq!(content.epoch, epoch);
        for r in hosts.iter().filter(|r| r.id() != sender.id()) {
            assert_eq!(
                open_received(*r, &sender.id(), &content)
                    .await
                    .expect("open"),
                b"hi four"
            );
        }
    }
    // The same grow again is a no-op.
    assert_eq!(
        on_roster_grow(&bea, &ann.id(), &frame_for(&grown.grows, &bea.id()))
            .await
            .expect("duplicate"),
        None
    );
}

#[tokio::test]
async fn a_newcomer_cannot_open_an_entry_sealed_before_the_grow() {
    let (ann, bea, cy, gid) = three().await;
    let before = seal_for_send(&ann, &gid, b"history").await.expect("seal");
    let dan = Host::new(4);
    let grown = grow_with(&ann, &gid, vec![member_of(&dan.key)])
        .await
        .expect("grow");
    for h in [&bea, &cy] {
        let out = on_roster_grow(h, &ann.id(), &frame_for(&grown.grows, &h.id()))
            .await
            .expect("grow")
            .expect("rotation");
        deliver_keys(&[&ann, &bea, &cy, &dan], h, out).await;
    }
    on_invite(&dan, &ann.id(), frame_for(&grown.invites, &dan.id()))
        .await
        .expect("invite");
    let out = accept(&dan, &gid, &dan.chain()).await.expect("accept");
    deliver_keys(&[&ann, &bea, &cy, &dan], &dan, out).await;
    assert!(matches!(
        open_received(&dan, &ann.id(), &before).await,
        Err(DmError::StaleEpoch { got: 0, current: 1 })
    ));
}

#[tokio::test]
async fn only_the_creator_grows_and_never_past_eight() {
    let (ann, bea, _cy, gid) = three().await;
    let refused = grow_with(&bea, &gid, vec![member_of(&signer(9))]).await;
    assert!(matches!(refused, Err(DmError::InvalidRoster(r)) if r.contains("creator")));
    let bea_roster = bea.groups.lock()[&gid].roster.clone();
    assert!(group::invite_refused(&bea_roster, &bea.id()).is_some());
    assert!(group::rename_refused(&bea_roster, &bea.id()).is_some());
    let ann_roster = ann.groups.lock()[&gid].roster.clone();
    assert_eq!(group::invite_refused(&ann_roster, &ann.id()), None);
    assert_eq!(group::rename_refused(&ann_roster, &ann.id()), None);
    // A member already on it is refused.
    assert!(matches!(
        grow_with(&ann, &gid, vec![member_of(&bea.key)]).await,
        Err(DmError::AlreadyMember(_))
    ));
    // Six more would make nine: refused, the roster unchanged.
    let six: Vec<_> = (10..16).map(|n| member_of(&signer(n))).collect();
    assert!(matches!(
        grow_with(&ann, &gid, six).await,
        Err(DmError::InvalidRoster(_))
    ));
    assert_eq!(ann.groups.lock()[&gid].roster.members().len(), 3);
    let five: Vec<_> = (10..15).map(|n| member_of(&signer(n))).collect();
    grow_with(&ann, &gid, five).await.expect("eight");
    let full = ann.groups.lock()[&gid].roster.clone();
    assert!(group::invite_refused(&full, &ann.id()).is_some_and(|r| r.contains("full")));
    assert!(matches!(
        grow_with(&ann, &gid, vec![member_of(&signer(20))]).await,
        Err(DmError::InvalidRoster(r)) if r.contains("full")
    ));
}

#[tokio::test]
async fn a_grow_from_a_non_creator_or_not_extending_is_refused() {
    let (ann, bea, cy, gid) = three().await;
    let dan = Host::new(4);
    let grown = grow_with(&ann, &gid, vec![member_of(&dan.key)])
        .await
        .expect("grow");
    // Bea relays Ann's grow: Bea is not the creator.
    assert!(
        on_roster_grow(&cy, &bea.id(), &frame_for(&grown.grows, &cy.id()))
            .await
            .is_err()
    );
    assert_eq!(cy.groups.lock()[&gid].roster.members().len(), 3);
}

#[tokio::test]
async fn an_unanswered_invite_is_replaced_by_the_grown_one() {
    let (ann, bea, cy) = (Host::new(1), Host::new(2), Host::new(3));
    let created = create(
        &ann,
        group::new_group_id(&OsRandom),
        "squad",
        member_of(&ann.key),
        vec![member_of(&bea.key), member_of(&cy.key)],
        &ann.chain(),
        &mint(),
    )
    .await
    .expect("create");
    let gid = created.group.group_id;
    on_invite(&bea, &ann.id(), frame_for(&created.invites, &bea.id()))
        .await
        .expect("invite");
    let dan = Host::new(4);
    let grown = grow_with(&ann, &gid, vec![member_of(&dan.key)])
        .await
        .expect("grow");
    assert_eq!(
        on_roster_grow(&bea, &ann.id(), &frame_for(&grown.grows, &bea.id()))
            .await
            .expect("replaces"),
        None
    );
    assert_eq!(bea.invites.lock()[&gid].invite.roster.len(), 4);
    accept(&bea, &gid, &bea.chain()).await.expect("accept");
    assert_eq!(bea.groups.lock()[&gid].roster.members().len(), 4);
}

/// Decision 67 item 3: a newcomer takes the lowest row no current member
/// holds, every member is told the grown plan with its own slot and
/// writer, and a departed member's row is free again.
#[tokio::test]
async fn a_newcomer_takes_the_lowest_free_rendezvous_row() {
    let (ann, bea, cy, dan, gid, grown) = four().await;
    assert_eq!(frame_for(&grown.invites, &dan.id()).slot, 3);
    assert_eq!(frame_for(&grown.grows, &bea.id()).invite.slot, 1);
    assert_eq!(
        frame_for(&grown.grows, &cy.id()).invite.slot_writer,
        "VLD0:writer-2"
    );
    assert_eq!(dan.rendezvous.lock()[&gid].slot, 3);
    let bea_held = bea.rendezvous.lock()[&gid].clone();
    assert_eq!(bea_held.slot, 1);
    assert_eq!(bea_held.member_at(3), Some(dan.id().as_str()));
    assert_eq!(
        ann.rendezvous.lock()[&gid].member_at(3),
        Some(dan.id().as_str())
    );
    remove_member(&ann, &gid, &bea.id())
        .await
        .expect("bea gone");
    let eve = Host::new(5);
    let regrown = grow_with(&ann, &gid, vec![member_of(&eve.key)])
        .await
        .expect("grow");
    assert_eq!(frame_for(&regrown.invites, &eve.id()).slot, 1);
}

/// An ordinary grow (Dan added) ends no pairwise state between the
/// members it keeps: Bea and Cy end nothing, and Dan's invite, a new
/// admission, ends only what an earlier one of his left.
#[tokio::test]
async fn an_ordinary_grow_ends_nothing_between_the_members_it_keeps() {
    let (_ann, bea, cy, dan, gid, _grown) = four().await;
    // Each one's own first invite, to the room of three, is all they ended.
    for h in [&bea, &cy] {
        assert_eq!(h.ended.lock().len(), 1, "only their own first invite");
    }
    let ended = dan.ended.lock().clone();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].0, gid);
    assert_eq!(ended[0].2, AdmissionChanged::Ours, "his own invite");
    assert!(!ended[0].1.contains(&dan.id()));
}

/// Cy leaves; only Ann applies it before re-inviting her (a new
/// membership generation). Bea, still holding Cy's old admission (order
/// B: the grow before the departure), applies the grow as a re-admission:
/// she ends her pairwise state with Cy before storing it, and her rotated
/// key does not go to Cy over that state (Cy gets it from Bea's join
/// reply). Cy's new invite ends what her earlier admission left with every
/// co-member. The late departure is refused by its generation.
#[tokio::test]
async fn a_member_held_at_an_older_generation_is_re_admitted_and_its_state_ended() {
    let (ann, bea, cy, gid) = three().await;
    bea.ended.lock().clear();
    cy.ended.lock().clear();
    bea.signers.lock().clear();
    cy.signers.lock().clear();
    let left = leave(&cy, &gid).await.expect("leave");
    on_member_left(&ann, &cy.id(), &left.frame)
        .await
        .expect("left")
        .expect("matching generation");
    let grown = grow_with(&ann, &gid, vec![member_of(&cy.key)])
        .await
        .expect("re-invite");
    assert_eq!(recipients(&grown.invites), vec![cy.id()]);
    let old = bea.groups.lock()[&gid].roster.member(&cy.id()).cloned();
    let out = on_roster_grow(&bea, &ann.id(), &frame_for(&grown.grows, &bea.id()))
        .await
        .expect("a re-admission applies")
        .expect("a rotation");
    assert_eq!(
        *bea.ended.lock(),
        vec![(gid, vec![cy.id()], AdmissionChanged::Theirs)]
    );
    // Only a roster the group's creator signed names whose queued
    // departures it ends (review of #124, finding 4).
    assert_eq!(*bea.signers.lock(), vec![ann.id()], "the grow's signer");
    assert!(!out.to.contains(&cy.id()), "not over the ended state");
    assert!(
        bea.latest_sender_key(&gid, &cy.id())
            .await
            .expect("read")
            .is_none(),
        "the ended admission's key goes with it"
    );
    let now = bea.groups.lock()[&gid].roster.member(&cy.id()).cloned();
    assert_ne!(
        now.map(|m| m.membership_generation),
        old.map(|m| m.membership_generation)
    );
    on_invite(&cy, &ann.id(), frame_for(&grown.invites, &cy.id()))
        .await
        .expect("invite");
    accept(&cy, &gid, &cy.chain()).await.expect("accept");
    let ended = cy.ended.lock().clone();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].2, AdmissionChanged::Ours);
    assert_eq!(*cy.signers.lock(), vec![ann.id()], "the invite's signer");
    let mut others = ended[0].1.clone();
    others.sort();
    let mut want = vec![ann.id(), bea.id()];
    want.sort();
    assert_eq!(others, want);
    // The departure of the ended admission is refused by its generation.
    assert_eq!(
        on_member_left(&bea, &cy.id(), &left.frame)
            .await
            .expect("stale"),
        None
    );
    assert!(bea.groups.lock()[&gid].roster.contains(&cy.id()));
}

/// A held member the grow omits still refuses it (the leave-against-grow
/// order, owed as its own defect), and ends nothing.
#[tokio::test]
async fn a_grow_omitting_a_held_member_is_refused_and_ends_nothing() {
    let (ann, bea, cy, gid) = three().await;
    bea.ended.lock().clear();
    let left = leave(&cy, &gid).await.expect("leave");
    on_member_left(&ann, &cy.id(), &left.frame)
        .await
        .expect("left")
        .expect("matching generation");
    let dan = Host::new(4);
    let grown = grow_with(&ann, &gid, vec![member_of(&dan.key)])
        .await
        .expect("grow");
    assert!(
        on_roster_grow(&bea, &ann.id(), &frame_for(&grown.grows, &bea.id()))
            .await
            .is_err()
    );
    assert!(bea.ended.lock().is_empty());
}
