use rekindle_codec::capnp_codec::direct::{DmReaction, DmText, Typing};
use rekindle_types::epoch::Epoch;

use super::*;

fn at(seq: u64) -> StreamPlace {
    in_epoch(1, seq)
}

fn in_epoch(epoch: u64, seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(epoch),
        seq,
    }
}

/// A diff's ack carries `through` alone (finding 76b), and joins the
/// entries already held for the same flush.
#[test]
fn a_moved_cursor_owes_a_through_ack() {
    let mut acks = PendingAcks::default();
    assert!(acks.add_through("p"));
    let held = acks.take("p", false).expect("an ack is owed");
    assert_eq!(held.places, Some(BTreeSet::new()));
    assert_eq!(super::acks(&[], 3).len(), 1);
    assert!(acks.add("p", at(5)));
    assert!(!acks.add_through("p"));
    assert_eq!(
        acks.take("p", false).unwrap().places,
        Some(BTreeSet::from([at(5)]))
    );
}

/// One `DmAck` names entries of one epoch: a peer whose numbers began again
/// while both were owed gets one for each.
#[test]
fn an_ack_names_entries_of_one_epoch() {
    let named: Vec<_> = super::acks(&[at(7), at(8), in_epoch(2, 1)], 4)
        .into_iter()
        .map(|body| match body {
            DirectBody::DmAck(ack) => (ack.stream_epoch.map(Epoch::get), ack.stream_seqs),
            other => panic!("not an ack: {other:?}"),
        })
        .collect();
    assert_eq!(named, [(Some(1), vec![7, 8]), (Some(2), vec![1])]);
}

#[test]
fn the_delay_stays_within_two_to_ten_seconds() {
    assert_eq!(delay_from(0), Duration::from_secs(2));
    assert_eq!(delay_from(u64::MAX), Duration::from_secs(10));
    let rng = rekindle_utils::OsRandom;
    for _ in 0..1000 {
        let d = delay(&rng);
        assert!((Duration::from_secs(2)..=Duration::from_secs(10)).contains(&d));
    }
}

#[test]
fn acks_coalesce_per_peer_and_stay_held_while_invisible() {
    let mut acks = PendingAcks::default();
    assert!(acks.add("bob", at(3)));
    assert!(!acks.add("bob", at(1)), "one flush per peer");
    assert!(acks.add("carol", at(1)));
    assert_eq!(acks.take("bob", true), None);
    assert_eq!(acks.held_peers().len(), 2);
    assert!(acks.add("bob", at(4)), "a held peer schedules again");
    let places: Vec<_> = acks
        .take("bob", false)
        .unwrap()
        .places
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(places, [at(1), at(3), at(4)]);
}

#[test]
fn the_read_marker_shares_the_flush_and_is_held_while_invisible() {
    let mut acks = PendingAcks::default();
    assert!(acks.add_read("bob", at(4)));
    assert!(!acks.add_read("bob", at(2)), "one flush per peer");
    assert!(!acks.add("bob", at(7)), "acks ride the same flush");
    // Invisible: nothing leaves, and the marker stays held.
    assert_eq!(acks.take("bob", true), None);
    assert_eq!(acks.held_peers(), ["bob"]);
    assert!(acks.add_read("bob", at(6)), "a held peer schedules again");
    // Leaving Invisible sends one marker, the latest.
    let held = acks.take("bob", false).unwrap();
    assert_eq!(held.read_up_to, Some(at(6)));
    assert_eq!(held.places, Some(BTreeSet::from([at(7)])));
    assert_eq!(acks.take("bob", false), None, "sent once");
    assert_eq!(acks.held_peers().len(), 0);
}

#[test]
fn only_an_exact_copy_of_an_opened_entry_is_acknowledged_by_its_place() {
    let mut acks = PendingAcks::default();
    let (frame, forged) = (super::digest(b"frame 4"), super::digest(b"frame 4'"));
    acks.remember("bob", frame, at(4));
    assert_eq!(acks.applied_place("bob", &frame), Some(at(4)));
    assert_eq!(
        acks.applied_place("bob", &forged),
        None,
        "another ciphertext"
    );
    assert_eq!(acks.applied_place("eve", &frame), None, "another sender");
    for seq in 5..5 + APPLIED_KEPT as u64 {
        acks.remember("bob", super::digest(&seq.to_be_bytes()), at(seq));
    }
    assert_eq!(acks.applied_place("bob", &frame), None, "bounded");
    acks.clear();
    assert_eq!(
        acks.applied_place("bob", &super::digest(&5u64.to_be_bytes())),
        None
    );
}

#[test]
fn only_text_is_acknowledged() {
    let text = DirectBody::DmText(DmText {
        client_id: [1; 16],
        body: "hi".into(),
        reply_to: None,
        expire_seconds: 0,
    });
    assert!(acknowledged_id(&text).is_some());
    assert_eq!(
        acknowledged_id(&DirectBody::Typing(Typing { typing: true })),
        None
    );
    assert_eq!(acknowledged_id(&DirectBody::Unfriended), None);
    let reaction = DirectBody::DmReaction(DmReaction {
        target_client_id: [9; 16],
        emoji: "x".into(),
        add: true,
    });
    assert_eq!(acknowledged_id(&reaction), None);
}
