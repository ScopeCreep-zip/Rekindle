//! Ended admissions (defect 83, review of #124 S2): a key frame of an
//! admission a signed roster ended is told from one whose grow has not
//! reached us, whichever of the departure and the grow came first.

use super::*;

const B: [u8; 16] = [0xb; 16];

#[test]
fn a_generation_is_current_ended_or_not_yet() {
    assert_eq!(key_admission(B, &[], B), KeyAdmission::Current);
    assert_eq!(key_admission([0; 16], &[], [0; 16]), KeyAdmission::Current);
    assert_eq!(
        key_admission(B, &[], [0; 16]),
        KeyAdmission::Ended,
        "the first admission's, against a later one"
    );
    assert_eq!(key_admission(B, &[[3; 16]], [3; 16]), KeyAdmission::Ended);
    assert_eq!(key_admission(B, &[[3; 16]], [4; 16]), KeyAdmission::NotYet);
    assert_eq!(key_admission([0; 16], &[], B), KeyAdmission::NotYet);
}

/// Cy's key naming `generation`, as a stale copy or a forged one carries
/// it; the generation is judged before anything else of it.
fn key_of(gid: GroupId, generation: [u8; 16]) -> GroupDmAccept {
    GroupDmAccept {
        group_id: gid,
        epoch: 0,
        sender_key: [9; 32],
        chain_record_key: format!("VLD0:{}", "c".repeat(43)),
        membership_generation: generation,
    }
}

fn generation_in(h: &Host, gid: &GroupId, who: &str) -> [u8; 16] {
    h.groups.lock()[gid]
        .roster
        .member(who)
        .expect("on the roster")
        .membership_generation
}

/// Cy leaves; only Ann applies it, then re-invites her. Bea applies the
/// grow first (order B), which ends Cy's first admission: Cy's late key and
/// leave of it are stale, a generation never seen waits, and her key of
/// the new admission applies.
#[tokio::test]
async fn the_grow_first_ends_the_old_admission_and_a_new_one_waits_only_until_seen() {
    let (ann, bea, cy, gid) = three().await;
    let left = leave(&cy, &gid).await.expect("leave");
    on_member_left(&ann, &cy.id(), &left.frame)
        .await
        .expect("left")
        .expect("matching generation");
    let grown = grow_with(&ann, &gid, vec![member_of(&cy.key)])
        .await
        .expect("re-invite");
    on_roster_grow(&bea, &ann.id(), &frame_for(&grown.grows, &bea.id()))
        .await
        .expect("a re-admission applies");
    let new = generation_in(&bea, &gid, &cy.id());
    assert_ne!(new, [0; 16]);
    assert_eq!(
        bea.ended_admissions.lock()[&(gid, cy.id())],
        vec![[0; 16]],
        "the grow recorded the admission it ended"
    );
    assert!(matches!(
        on_member_key(&bea, &cy.id(), &key_of(gid, [0; 16])).await,
        Err(DmError::AdmissionEnded(_))
    ));
    assert_eq!(
        on_member_left(&bea, &cy.id(), &left.frame)
            .await
            .expect("stale"),
        None
    );
    assert!(matches!(
        on_member_key(&bea, &cy.id(), &key_of(gid, [7; 16])).await,
        Err(DmError::AdmissionNotHeld(_))
    ));
    on_invite(&cy, &ann.id(), frame_for(&grown.invites, &cy.id()))
        .await
        .expect("invite");
    let out = accept(&cy, &gid, &cy.chain()).await.expect("accept");
    let to_bea = Outbound {
        frame: out.frame.clone(),
        to: vec![bea.id()],
    };
    assert_eq!(to_bea.frame.membership_generation, new);
    assert!(
        on_member_key(&bea, &cy.id(), &to_bea.frame)
            .await
            .expect("the new admission's key applies")
            .is_some(),
        "a join, answered with Bea's key"
    );
}

/// The departure first: applying Cy's leave records her admission as
/// ended, so after the grow re-admits her its late key is stale.
#[tokio::test]
async fn a_departure_records_the_admission_it_ends() {
    let (ann, bea, cy, gid) = three().await;
    let left = leave(&cy, &gid).await.expect("leave");
    for h in [&ann, &bea] {
        on_member_left(h, &cy.id(), &left.frame)
            .await
            .expect("left")
            .expect("matching generation");
        assert_eq!(h.ended_admissions.lock()[&(gid, cy.id())], vec![[0; 16]]);
    }
    let grown = grow_with(&ann, &gid, vec![member_of(&cy.key)])
        .await
        .expect("re-invite");
    on_roster_grow(&bea, &ann.id(), &frame_for(&grown.grows, &bea.id()))
        .await
        .expect("the grow adds Cy back");
    assert!(matches!(
        on_member_key(&bea, &cy.id(), &key_of(gid, [0; 16])).await,
        Err(DmError::AdmissionEnded(_))
    ));
}

/// Review of #124, C: a teardown that fails fails the grow, which stores
/// nothing (Cy stays at the admission the sessions belong to) and applies
/// once the teardown succeeds.
#[tokio::test]
async fn a_failed_teardown_fails_the_grow_and_stores_nothing() {
    let (ann, bea, cy, gid) = three().await;
    let left = leave(&cy, &gid).await.expect("leave");
    on_member_left(&ann, &cy.id(), &left.frame)
        .await
        .expect("left")
        .expect("matching generation");
    let grown = grow_with(&ann, &gid, vec![member_of(&cy.key)])
        .await
        .expect("re-invite");
    let grow = frame_for(&grown.grows, &bea.id());
    *bea.teardown_fails.lock() = true;
    assert!(on_roster_grow(&bea, &ann.id(), &grow).await.is_err());
    assert_eq!(generation_in(&bea, &gid, &cy.id()), [0; 16], "not stored");
    assert!(
        !bea.ended_admissions.lock().contains_key(&(gid, cy.id())),
        "nothing of the re-admission recorded"
    );
    *bea.teardown_fails.lock() = false;
    on_roster_grow(&bea, &ann.id(), &grow)
        .await
        .expect("applied again");
    assert_ne!(generation_in(&bea, &gid, &cy.id()), [0; 16]);
}
