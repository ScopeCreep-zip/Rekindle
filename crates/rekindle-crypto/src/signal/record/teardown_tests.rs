//! Defect 83, run 6: our teardown of a received session makes our own
//! unanswered initiation active again ([`SessionRecord::without_received`]),
//! so the peer who opens it late and we converge on the one session.

use super::tests::receive;
use super::{Outgoing, PreKeyInit, SessionRecord};
use crate::signal::test_support::{BobKeys, TestRandom};

const AD: &[u8] = b"typeId";
const NOW: i64 = 1_000;

fn initiate(
    from: &BobKeys,
    to: &BobKeys,
    record: &SessionRecord,
    seed: u64,
) -> (SessionRecord, PreKeyInit) {
    record
        .initiate(
            &from.identity,
            &to.bundle(false),
            b"init",
            AD,
            NOW,
            &TestRandom::new(seed),
        )
        .unwrap()
}

fn accept(record: &SessionRecord, keys: &BobKeys, init: &PreKeyInit) -> SessionRecord {
    record
        .insert_from_init(
            init,
            &keys.keys_for(init.one_time_prekey_id, init.pq_prekey),
            AD,
            NOW,
            &TestRandom::for_message(&init.message.ciphertext),
        )
        .unwrap()
        .0
}

fn encrypt(record: &mut SessionRecord, plaintext: &[u8]) -> Outgoing {
    let (next, outgoing) = record.encrypt(plaintext, AD, NOW).unwrap();
    *record = next;
    outgoing
}

/// `from`'s initiation toward `to` whose base key is above (`above`) or
/// below `base`: crossing initiations are placed by their base keys.
fn crossing(from: &BobKeys, to: &BobKeys, base: &[u8; 32], above: bool) -> PreKeyInit {
    (100..400)
        .map(|seed| {
            initiate(
                from,
                to,
                &SessionRecord::new(to.identity.public_key_bytes()),
                seed,
            )
            .1
        })
        .find(|init| (init.base_key > *base) == above)
        .expect("a crossing either way within 300 seeds")
}

/// Bea's first contact X is pending when Cat's initiation D crosses it
/// with the higher base key: D is active, X archived with its init's
/// fields. Bea's teardown ends D and makes X active again, so Bea's next
/// send carries X's init, which Cat, who opened X late, already holds.
#[test]
fn the_teardown_makes_our_unanswered_initiation_active_again() {
    let (bea, cat) = (BobKeys::new(), BobKeys::new());
    let (pending, x) = initiate(
        &bea,
        &cat,
        &SessionRecord::new(cat.identity.public_key_bytes()),
        1,
    );
    let d = crossing(&cat, &bea, &x.base_key, true);
    let crossed = accept(&pending, &bea, &d);
    assert_eq!(
        crossed.active_base_key(),
        Some(&d.base_key),
        "D is placed active"
    );
    assert!(crossed.has_base_key(&x.base_key), "X is archived");

    let mut kept = crossed.without_received();
    assert_eq!(kept.session_count(), 1, "D ended");
    assert_eq!(
        kept.pending_init(),
        Some(&x.base_key),
        "X is active and still unanswered"
    );

    // Cat opens X late, from its own copy, and holds it established.
    let mut cat_record = accept(
        &SessionRecord::new(bea.identity.public_key_bytes()),
        &cat,
        &x,
    );
    let Outgoing::PreKey(again) = encrypt(&mut kept, b"join reply") else {
        panic!("an unanswered session's send carries its init");
    };
    assert_eq!(again.base_key, x.base_key, "the one session Cat holds");
    assert_eq!(
        receive(&mut cat_record, &again.message).unwrap(),
        b"join reply"
    );
    let Outgoing::Message(answer) = encrypt(&mut cat_record, b"answer") else {
        panic!("Cat's session is established");
    };
    assert_eq!(receive(&mut kept, &answer).unwrap(), b"answer");
    assert!(kept.is_established(), "both sides on X");
}

/// The other side of the crossing: D's base key is lower, so D is archived
/// and X stays active; the teardown leaves X as it is.
#[test]
fn an_active_unanswered_initiation_is_left_as_it_is() {
    let (bea, cat) = (BobKeys::new(), BobKeys::new());
    let (pending, x) = initiate(
        &bea,
        &cat,
        &SessionRecord::new(cat.identity.public_key_bytes()),
        2,
    );
    let d = crossing(&cat, &bea, &x.base_key, false);
    let crossed = accept(&pending, &bea, &d);
    assert_eq!(crossed.pending_init(), Some(&x.base_key), "X stays active");
    let kept = crossed.without_received();
    assert_eq!(kept.session_count(), 1);
    assert_eq!(kept.pending_init(), Some(&x.base_key));
}

/// When Cat can no longer open X (its prekeys are gone), she refuses them
/// and Bea discards X (B6): no session is left active, the next send opens
/// a fresh one, and a late refusal of X then names nothing Bea sends on.
#[test]
fn a_refused_reactivated_initiation_is_discarded_and_a_fresh_one_opens() {
    let (bea, cat) = (BobKeys::new(), BobKeys::new());
    let (pending, x) = initiate(
        &bea,
        &cat,
        &SessionRecord::new(cat.identity.public_key_bytes()),
        3,
    );
    let d = crossing(&cat, &bea, &x.base_key, true);
    let kept = accept(&pending, &bea, &d).without_received();
    let discarded = kept
        .without_pending(&x.base_key)
        .expect("X is the pending init");
    assert!(!discarded.has_active());

    let (fresh, z) = initiate(&bea, &cat, &discarded, 4);
    assert_eq!(
        fresh.pending_init(),
        Some(&z.base_key),
        "one live initiation: Z"
    );
    assert!(
        fresh.without_pending(&x.base_key).is_none(),
        "a late refusal of X names no initiation we send on"
    );
    let mut cat_record = accept(
        &SessionRecord::new(bea.identity.public_key_bytes()),
        &cat,
        &z,
    );
    let mut fresh = fresh;
    let Outgoing::Message(answer) = encrypt(&mut cat_record, b"answer") else {
        panic!("Cat's session is established");
    };
    assert_eq!(receive(&mut fresh, &answer).unwrap(), b"answer");
}

/// Two kept initiations: the newest (first in the archive) becomes
/// active; the older stays archived and still decrypts in place, so Cat
/// answering on either converges.
#[test]
fn the_newest_kept_initiation_becomes_active_and_the_older_still_decrypts() {
    let (bea, cat) = (BobKeys::new(), BobKeys::new());
    let empty = SessionRecord::new(cat.identity.public_key_bytes());
    let (first, x1) = initiate(&bea, &cat, &empty, 5);
    let (second, x2) = initiate(&bea, &cat, &first, 6);
    let d = crossing(&cat, &bea, &x2.base_key, true);
    let mut kept = accept(&second, &bea, &d).without_received();
    assert_eq!(kept.session_count(), 2);
    assert_eq!(
        kept.pending_init(),
        Some(&x2.base_key),
        "the newest is active"
    );

    let mut cat_on_x1 = accept(
        &SessionRecord::new(bea.identity.public_key_bytes()),
        &cat,
        &x1,
    );
    let Outgoing::Message(on_x1) = encrypt(&mut cat_on_x1, b"on x1") else {
        panic!("established");
    };
    assert_eq!(receive(&mut kept, &on_x1).unwrap(), b"on x1");
    assert_eq!(
        kept.active_base_key(),
        Some(&x2.base_key),
        "never promoted by a receive"
    );
}

/// Nothing a peer sends makes an archived initiation active: receiving on
/// it decrypts in place, before and after a teardown.
#[test]
fn receiving_on_an_archived_initiation_never_makes_it_active() {
    let (bea, cat) = (BobKeys::new(), BobKeys::new());
    let (pending, x) = initiate(
        &bea,
        &cat,
        &SessionRecord::new(cat.identity.public_key_bytes()),
        7,
    );
    let d = crossing(&cat, &bea, &x.base_key, true);
    let mut crossed = accept(&pending, &bea, &d);
    let mut cat_on_x = accept(
        &SessionRecord::new(bea.identity.public_key_bytes()),
        &cat,
        &x,
    );
    let Outgoing::Message(on_x) = encrypt(&mut cat_on_x, b"on x") else {
        panic!("established");
    };
    assert_eq!(receive(&mut crossed, &on_x).unwrap(), b"on x");
    assert_eq!(
        crossed.active_base_key(),
        Some(&d.base_key),
        "D stays active"
    );
}

/// The same rule in [`SessionRecord::without_base_key`] (our teardown of
/// the one session a late departure's init opened): removing the received
/// active D makes X active again, and removing X itself, or an archived
/// session, promotes nothing.
#[test]
fn removing_a_received_active_session_by_its_base_key_makes_the_kept_initiation_active() {
    let (bea, cat) = (BobKeys::new(), BobKeys::new());
    let (pending, x) = initiate(
        &bea,
        &cat,
        &SessionRecord::new(cat.identity.public_key_bytes()),
        3,
    );
    let d = crossing(&cat, &bea, &x.base_key, true);
    let crossed = accept(&pending, &bea, &d);
    assert_eq!(crossed.active_base_key(), Some(&d.base_key));

    let kept = crossed.without_base_key(&d.base_key);
    assert_eq!(kept.session_count(), 1, "D ended");
    assert_eq!(
        kept.pending_init(),
        Some(&x.base_key),
        "X is active and still unanswered"
    );

    let x_gone = crossed.without_base_key(&x.base_key);
    assert_eq!(
        x_gone.active_base_key(),
        Some(&d.base_key),
        "an archived session's removal leaves the active one"
    );
    let unanswered_gone = kept.without_base_key(&x.base_key);
    assert!(
        unanswered_gone.is_empty(),
        "removing our unanswered active init promotes nothing"
    );
}
