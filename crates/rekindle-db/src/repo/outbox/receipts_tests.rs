use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::message::SendState;
use rusqlite::Connection;

use super::super::fixture::{at, echo, own_dm, place, row, sent};
use super::super::{append, get, settle, unsettled_count, update, Updated};
use super::*;
use crate::repo::fixture::{self, OWNER};

/// A receipt of an earlier epoch, from before our numbers began again, says
/// nothing about the messages that carry the same numbers now.
#[test]
fn a_receipt_of_another_epoch_moves_nothing() {
    let conn = fixture::conn();
    for id in ["a", "b"] {
        append(&conn, &row("dm:bob", id, 0), Some(&echo())).unwrap();
    }
    update(&conn, OWNER, "a", &sent(1, 500)).unwrap();
    let earlier = StreamPlace {
        epoch: Epoch::restored(4),
        seq: 2,
    };
    assert_eq!(
        read_through(&conn, OWNER, "dm:bob", "bob", earlier).unwrap(),
        []
    );
    assert_eq!(
        deliver_at(&conn, OWNER, "dm:bob", "bob", earlier).unwrap(),
        []
    );
    assert_eq!(unsettled_count(&conn, OWNER).unwrap(), 2);
    let state = |id| own_dm(&conn, OWNER, id).unwrap().unwrap().send_state;
    assert_eq!(
        (state("a"), state("b")),
        (SendState::Sent, SendState::Queued)
    );
}

#[test]
fn read_through_raises_settled_and_waiting_echoes_at_or_below_the_marker() {
    let conn = fixture::conn();
    for id in ["a", "b", "c", "d"] {
        append(&conn, &row("dm:bob", id, 0), Some(&echo())).unwrap();
    }
    // `a` was delivered and settled; `b` landed and waits; `c` has not
    // landed (the peer read its hint first); `d` is past the marker.
    assert!(settle(&conn, OWNER, "a", SendState::Delivered).unwrap());
    update(&conn, OWNER, "b", &sent(1, 0)).unwrap().unwrap();
    let raised = read_through(&conn, OWNER, "dm:bob", "bob", place(3)).unwrap();
    assert_eq!(
        raised,
        [
            (1, "a".to_owned()),
            (2, "b".to_owned()),
            (3, "c".to_owned())
        ]
    );
    let state = |id| own_dm(&conn, OWNER, id).unwrap().unwrap().send_state;
    assert_eq!((state("a"), state("b")), (SendState::Read, SendState::Read));
    // D22: `c` shows read at once; not landed, its row is kept.
    assert_eq!(state("c"), SendState::Read, "not landed: shown read, kept");
    assert_eq!(
        read_through(&conn, OWNER, "dm:bob", "bob", place(3))
            .unwrap()
            .len(),
        0,
        "raised once"
    );
    assert_eq!(state("d"), SendState::Queued, "past the marker");
    assert_eq!(unsettled_count(&conn, OWNER).unwrap(), 2);
    assert_eq!(
        read_through(&conn, OWNER, "dm:bob", "bob", place(2))
            .unwrap()
            .len(),
        0
    );
    // `c`'s landing reads the peer's read back (live A/B finding 42
    // follow-up); `d`'s finds none.
    let landed = update(&conn, OWNER, "c", &sent(1, 0)).unwrap().unwrap();
    assert_eq!(landed.peer_ack, Some(SendState::Read));
    let landed = update(&conn, OWNER, "d", &sent(1, 0)).unwrap().unwrap();
    assert_eq!(landed.peer_ack, None);
}

/// Live A/B finding 42: an ack before the landing is kept on the queued
/// row (the higher one stays) and read back by the landing's update; a
/// row past `queued` records none.
#[test]
fn an_ack_before_the_landing_is_kept_until_the_update_reads_it() {
    let conn = fixture::conn();
    append(&conn, &row("dm:bob", "a", 0), None).unwrap();
    assert!(note_ack(&conn, OWNER, "a", SendState::Read).unwrap());
    assert!(note_ack(&conn, OWNER, "a", SendState::Delivered).unwrap());
    assert_eq!(
        update(&conn, OWNER, "a", &sent(1, 0)).unwrap(),
        Some(Updated {
            peer_ack: Some(SendState::Read)
        })
    );
    assert!(!note_ack(&conn, OWNER, "a", SendState::Delivered).unwrap());
    append(&conn, &row("dm:bob", "b", 0), None).unwrap();
    assert_eq!(
        update(&conn, OWNER, "b", &sent(1, 0)).unwrap(),
        Some(Updated { peer_ack: None })
    );
}

/// LV17 follow-up (i): the echo's state is monotone, merged with max (D22).
/// A re-handed-off in-flight row is `queued` again, but its delivered echo
/// stays delivered; a `failed` echo is queued again by a retry.
#[test]
fn the_echo_state_never_goes_down() {
    let conn = fixture::conn();
    let state = |id: &str| own_dm(&conn, OWNER, id).unwrap().unwrap().send_state;
    append(&conn, &row("dm:bob", "a", 0), Some(&echo())).unwrap();
    assert!(note_ack(&conn, OWNER, "a", SendState::Delivered).unwrap());
    assert_eq!(state("a"), SendState::Delivered);
    for lower in [SendState::Queued, SendState::Sent, SendState::Failed] {
        update(&conn, OWNER, "a", &at(lower)).unwrap();
        assert_eq!(state("a"), SendState::Delivered, "{lower:?} lowered it");
    }
    update(&conn, OWNER, "a", &at(SendState::Read)).unwrap();
    assert_eq!(state("a"), SendState::Read);
    assert!(settle(&conn, OWNER, "a", SendState::Delivered).unwrap());
    assert_eq!(state("a"), SendState::Read);

    let mut b = echo();
    b.message_id = "b";
    append(&conn, &row("dm:bob", "b", 0), Some(&b)).unwrap();
    update(&conn, OWNER, "b", &at(SendState::Sent)).unwrap();
    update(&conn, OWNER, "b", &at(SendState::Queued)).unwrap();
    assert_eq!(state("b"), SendState::Sent, "a re-handoff keeps sent");
    update(&conn, OWNER, "b", &at(SendState::Failed)).unwrap();
    assert_eq!(state("b"), SendState::Failed);
    update(&conn, OWNER, "b", &at(SendState::Queued)).unwrap();
    assert_eq!(
        state("b"),
        SendState::Queued,
        "a retry queues a failed echo"
    );
}

fn chain(conn: &Connection, chain_seq: i64, stream_seq: i64) {
    conn.execute(
        "INSERT INTO chain_entries (owner_key, peer, chain_seq, stream_seq) VALUES (?1, 'bob', ?2, ?3)",
        rusqlite::params![OWNER, chain_seq, stream_seq],
    )
    .unwrap();
}

/// Review RV3 (f61572a0): `through` is a chain index, mapped to stream
/// seqs over `chain_entries`: a landed row it covers settles, a queued one
/// keeps its row with its echo raised, and a row past it or not on the
/// chain (a StreamRecord) is untouched.
#[test]
fn deliver_chain_through_maps_chain_seqs_to_stream_rows() {
    let conn = fixture::conn();
    for id in ["record", "c1", "c2", "c3"] {
        append(&conn, &row("dm:bob", id, 0), Some(&echo())).unwrap();
    }
    // Stream seqs 1..4; the chain starts at the second.
    for (chain_seq, stream_seq) in [(1, 2), (2, 3), (3, 4)] {
        chain(&conn, chain_seq, stream_seq);
    }
    for id in ["record", "c1", "c3"] {
        update(&conn, OWNER, id, &sent(1, 500)).unwrap();
    }
    let raised = deliver_chain_through(&conn, OWNER, "dm:bob", "bob", 2).unwrap();
    let mut raised: Vec<i64> = raised.into_iter().map(|(seq, _)| seq).collect();
    raised.sort_unstable();
    assert_eq!(raised, [2, 3]);
    let kept = |id| get(&conn, OWNER, id).unwrap().is_some();
    assert_eq!(
        [kept("record"), kept("c1"), kept("c2"), kept("c3")],
        [true, false, true, true]
    );
    let state = |id| own_dm(&conn, OWNER, id).unwrap().unwrap().send_state;
    assert_eq!(state("c1"), SendState::Delivered);
    assert_eq!(state("c2"), SendState::Delivered);
    assert_ne!(state("c3"), SendState::Delivered);
    assert_ne!(state("record"), SendState::Delivered);
}

/// Review RV3 (f61572a0): an ack that finds no row still raises its echo
/// to delivered, and never lowers a read one.
#[test]
fn deliver_at_raises_an_echo_with_no_row_and_never_lowers_one() {
    let conn = fixture::conn();
    for id in ["sent", "read"] {
        append(&conn, &row("dm:bob", id, 0), Some(&echo())).unwrap();
    }
    assert!(settle(&conn, OWNER, "sent", SendState::Sent).unwrap());
    assert!(settle(&conn, OWNER, "read", SendState::Read).unwrap());
    deliver_at(&conn, OWNER, "dm:bob", "bob", place(1)).unwrap();
    deliver_at(&conn, OWNER, "dm:bob", "bob", place(2)).unwrap();
    let state = |id| own_dm(&conn, OWNER, id).unwrap().unwrap().send_state;
    assert_eq!(state("sent"), SendState::Delivered);
    assert_eq!(state("read"), SendState::Read);
}

/// The landing and the ack settle a row whichever comes last (live A/B
/// finding 73; research `prod_research_batch9.md` Q2): `land` settles at
/// an ack already on the row in its own transaction, the ack settles a
/// landed row, and a second landing is a no-op.
#[test]
fn ack_before_and_after_landing() {
    let conn = fixture::conn();
    append(&conn, &row("dm:bob", "a", 0), Some(&echo())).unwrap();
    append(&conn, &row("dm:bob", "b", 0), Some(&echo())).unwrap();
    let state = |id| own_dm(&conn, OWNER, id).unwrap().unwrap().send_state;
    // `a`: the ack first, kept on the queued row; the landing settles it.
    deliver_at(&conn, OWNER, "dm:bob", "bob", place(1)).unwrap();
    assert!(
        get(&conn, OWNER, "a").unwrap().is_some(),
        "kept until it lands"
    );
    assert_eq!(
        land(&conn, OWNER, "a", 1, 5).unwrap(),
        Landing::Settled(SendState::Delivered)
    );
    assert!(get(&conn, OWNER, "a").unwrap().is_none(), "settled");
    assert_eq!(state("a"), SendState::Delivered);
    assert_eq!(land(&conn, OWNER, "a", 2, 9).unwrap(), Landing::Unchanged);
    // `b`: the landing first, waiting; the ack settles it.
    assert_eq!(land(&conn, OWNER, "b", 1, 5).unwrap(), Landing::Waiting);
    let b = get(&conn, OWNER, "b").unwrap().unwrap();
    assert_eq!((b.state, b.attempts, b.next_at), (SendState::Sent, 1, 5));
    assert_eq!(state("b"), SendState::Sent);
    assert_eq!(
        land(&conn, OWNER, "b", 2, 9).unwrap(),
        Landing::Unchanged,
        "monotone"
    );
    deliver_at(&conn, OWNER, "dm:bob", "bob", place(2)).unwrap();
    assert!(
        get(&conn, OWNER, "b").unwrap().is_none(),
        "settled by the ack"
    );
    assert_eq!(state("b"), SendState::Delivered);
}

/// A hand-off reschedules a row only while it is queued: one the appender
/// landed while its hint was sent stays sent (review LV22 M2).
#[test]
fn a_hand_off_never_lowers_a_landed_row() {
    let conn = fixture::conn();
    append(&conn, &row("dm:bob", "a", 0), Some(&echo())).unwrap();
    assert!(reschedule_queued(&conn, OWNER, "a", 1, 7).unwrap());
    let a = get(&conn, OWNER, "a").unwrap().unwrap();
    assert_eq!((a.state, a.attempts, a.next_at), (SendState::Queued, 1, 7));
    assert_eq!(land(&conn, OWNER, "a", 2, 9).unwrap(), Landing::Waiting);
    assert!(!reschedule_queued(&conn, OWNER, "a", 3, 11).unwrap());
    let a = get(&conn, OWNER, "a").unwrap().unwrap();
    assert_eq!((a.state, a.attempts, a.next_at), (SendState::Sent, 2, 9));
    assert_eq!(
        own_dm(&conn, OWNER, "a").unwrap().unwrap().send_state,
        SendState::Sent
    );
}
