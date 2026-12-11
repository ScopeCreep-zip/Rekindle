//! The invite store is monotonic (#124 run 10): a late copy of an invite
//! for an admission of ours we ended, or one no newer than the invite we
//! hold, is consumed and never replaces what we hold.

use super::*;

/// Ann creates the room; Cy holds her invite and declines it, and Ann
/// applies the decline. The group, Cy's original invite and her decline.
async fn declined() -> (Host, Host, GroupId, GroupDmInvite) {
    let (ann, bea, cy) = (Host::new(1), Host::new(2), Host::new(3));
    let created = created_three(&ann, &bea, &cy).await;
    let gid = created.group.group_id;
    let original = frame_for(&created.invites, &cy.id());
    on_invite(&cy, &ann.id(), original.clone())
        .await
        .expect("invite");
    let out = decline(&cy, &gid).await.expect("decline");
    on_decline(&ann, &cy.id(), &out.frame)
        .await
        .expect("the decline applies");
    assert!(!ann.groups.lock()[&gid].roster.contains(&cy.id()));
    (ann, cy, gid, original)
}

/// The creator's outbox sends the declined invite again (its ack was
/// lost): consumed, nothing held, nothing ended.
#[tokio::test]
async fn a_declined_invite_sent_again_is_consumed_unstored() {
    let (ann, cy, _gid, original) = declined().await;
    cy.ended.lock().clear();
    assert!(matches!(
        on_invite(&cy, &ann.id(), original).await,
        Err(DmError::StaleInvite)
    ));
    assert!(cy.invites.lock().is_empty(), "not held");
    assert!(cy.ended.lock().is_empty(), "it ends nothing");
}

/// Run 10's order: the re-invite arrives, then the declined original. The
/// original never replaces it, a repeat of the re-invite is consumed too,
/// and the accept is for the re-invite's admission.
#[tokio::test]
async fn an_older_invite_never_replaces_the_pending_one() {
    let (ann, cy, gid, original) = declined().await;
    let grown = grow_with(&ann, &gid, vec![member_of(&cy.key)])
        .await
        .expect("re-invite");
    let again = frame_for(&grown.invites, &cy.id());
    assert!(
        again.epoch > original.epoch,
        "a grow moves the creator's epoch"
    );
    on_invite(&cy, &ann.id(), again.clone())
        .await
        .expect("the re-invite is held");
    for late in [original, again.clone()] {
        assert!(matches!(
            on_invite(&cy, &ann.id(), late).await,
            Err(DmError::StaleInvite)
        ));
    }
    assert_eq!(cy.invites.lock()[&gid].invite, again, "the re-invite held");
    accept(&cy, &gid, &cy.chain()).await.expect("accept");
    let want = ann.groups.lock()[&gid]
        .roster
        .member(&cy.id())
        .map(|m| m.membership_generation);
    let held = cy.groups.lock()[&gid]
        .roster
        .member(&cy.id())
        .map(|m| m.membership_generation);
    assert_eq!(held, want, "Cy joined at the creator's new admission");
    assert_ne!(held, Some([0; 16]));
}

/// A leave ends our admission too: a late copy of the invite we accepted
/// is consumed after it, not held as a fresh invite.
#[tokio::test]
async fn an_invite_of_an_admission_we_left_is_consumed() {
    let (ann, bea, cy) = (Host::new(1), Host::new(2), Host::new(3));
    let created = created_three(&ann, &bea, &cy).await;
    let gid = created.group.group_id;
    let original = frame_for(&created.invites, &cy.id());
    on_invite(&cy, &ann.id(), original.clone())
        .await
        .expect("invite");
    accept(&cy, &gid, &cy.chain()).await.expect("accept");
    leave(&cy, &gid).await.expect("leave");
    assert!(matches!(
        on_invite(&cy, &ann.id(), original).await,
        Err(DmError::StaleInvite)
    ));
    assert!(cy.invites.lock().is_empty());
}

/// The ended admission is the one its creator signed: an invite another
/// identity signed for the same group and generation is judged as any
/// invite of a group we do not hold (held, as on trunk), never as a copy
/// of the ended one.
#[tokio::test]
async fn another_signers_invite_naming_an_ended_admission_is_not_a_copy_of_it() {
    let (ann, bea, cy) = (Host::new(1), Host::new(2), Host::new(3));
    let created = created_three(&ann, &bea, &cy).await;
    let gid = created.group.group_id;
    on_invite(&cy, &ann.id(), frame_for(&created.invites, &cy.id()))
        .await
        .expect("invite");
    decline(&cy, &gid).await.expect("decline");
    let dan = Host::new(4);
    let forged = create(
        &dan,
        gid,
        "squad",
        member_of(&dan.key),
        vec![member_of(&bea.key), member_of(&cy.key)],
        &dan.chain(),
        &mint(),
    )
    .await
    .expect("another signer's roster of the same group");
    on_invite(&cy, &dan.id(), frame_for(&forged.invites, &cy.id()))
        .await
        .expect("held, as any verified invite of a group we do not hold");
    assert_eq!(cy.invites.lock()[&gid].from, dan.id());
}

/// A late copy of an older grow (fifth review of #124, finding 2). The grow
/// adding Dan was sent to the pending Cy, and only a late copy of it
/// arrives. Meanwhile Cy declined, Dan declined, and Ann invited Cy again.
/// The old grow's roster extends the new invite's (Dan is after the kept
/// members), so without the guard it replaced the pending re-invite with
/// the admission Cy declined. It is consumed, and the re-invite stays.
#[tokio::test]
async fn a_late_grow_never_replaces_a_newer_pending_invite() {
    let (ann, bea, cy, dan) = (Host::new(1), Host::new(2), Host::new(3), Host::new(4));
    let created = created_three(&ann, &bea, &cy).await;
    let gid = created.group.group_id;
    on_invite(&cy, &ann.id(), frame_for(&created.invites, &cy.id()))
        .await
        .expect("invite");
    let grown = grow_with(&ann, &gid, vec![member_of(&dan.key)])
        .await
        .expect("Dan added");
    let late_grow = frame_for(&grown.grows, &cy.id());
    on_invite(&dan, &ann.id(), frame_for(&grown.invites, &dan.id()))
        .await
        .expect("Dan's invite");
    for who in [&cy, &dan] {
        let out = decline(who, &gid).await.expect("decline");
        on_decline(&ann, &who.id(), &out.frame)
            .await
            .expect("the decline applies");
    }
    let again = frame_for(
        &grow_with(&ann, &gid, vec![member_of(&cy.key)])
            .await
            .expect("re-invite")
            .invites,
        &cy.id(),
    );
    on_invite(&cy, &ann.id(), again.clone())
        .await
        .expect("the re-invite is held");
    assert!(matches!(
        on_roster_grow(&cy, &ann.id(), &late_grow).await,
        Err(DmError::StaleInvite)
    ));
    assert_eq!(cy.invites.lock()[&gid].invite, again, "the re-invite held");
}
