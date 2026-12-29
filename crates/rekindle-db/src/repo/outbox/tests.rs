use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::{ConversationType, SendState};
use rekindle_types::subscription_events::ConversationContext;
use rusqlite::Connection;

use super::*;
use crate::repo::fixture::{self, OWNER};
use crate::repo::messages::{direct_history, own_message, DmRow, NewDm};

fn own_dm(conn: &Connection, owner: &str, id: &str) -> rusqlite::Result<Option<DmRow>> {
    own_message(conn, owner, ConversationType::Dm, id)
}

fn row<'a>(stream: &'a str, client_id: &'a str, next_at: i64) -> NewRow<'a> {
    NewRow {
        owner_key: OWNER,
        stream,
        client_id,
        kind: "dm",
        payload: b"frame",
        next_at,
        deadline: 1_000,
        depends_on: None,
        epoch: Some(Epoch::restored(5)),
    }
}

/// The place of number `seq` in the epoch [`row`] brings.
fn place(seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(5),
        seq,
    }
}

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

/// A stream keeps the epoch its first row brought, whatever a later one says,
/// and a message without one is refused, never stored under a bare number.
#[test]
fn a_streams_numbers_stay_in_the_epoch_it_began_in() {
    let conn = fixture::conn();
    assert_eq!(stream_epoch(&conn, OWNER, "dm:bob").unwrap(), None);
    append(&conn, &row("dm:bob", "a", 0), Some(&echo())).unwrap();
    let later = NewRow {
        epoch: Some(Epoch::restored(9)),
        ..row("dm:bob", "b", 0)
    };
    append(&conn, &later, Some(&echo())).unwrap();
    let held = |id| own_dm(&conn, OWNER, id).unwrap().unwrap().stream_place;
    assert_eq!((held("a"), held("b")), (Some(place(1)), Some(place(2))));
    assert_eq!(
        stream_epoch(&conn, OWNER, "dm:bob").unwrap(),
        Some(place(1).epoch)
    );
    let row_b = get(&conn, OWNER, "b").unwrap().unwrap();
    assert_eq!((row_b.epoch, row_b.stream_seq), (Some(place(1).epoch), 2));

    let bare = NewRow {
        epoch: None,
        ..row("dm:carol", "c", 0)
    };
    append(&conn, &bare, Some(&echo())).unwrap_err();
    assert!(own_dm(&conn, OWNER, "c").unwrap().is_none());
}

fn echo() -> NewDm<'static> {
    NewDm {
        owner_key: OWNER,
        peer_key: "bob",
        conversation_type: rekindle_types::message::ConversationType::Dm,
        expire_seconds: 0,
        expire_at: None,
        sender_key: OWNER,
        body: "hi",
        time: HybridTime::unordered(1),
        stream_place: None,
        message_id: "ignored",
        reply_to: None,
        send_state: SendState::Delivered,
    }
}

fn sent(attempts: u32, next_at: i64) -> Update<'static> {
    Update {
        state: SendState::Sent,
        attempts,
        next_at,
        deadline: 1_000,
        wedge_reason: None,
    }
}

#[test]
fn the_row_and_its_echo_are_one_write_and_seqs_never_repeat() {
    let conn = fixture::conn();
    assert_eq!(
        append(&conn, &row("dm:bob", "a", 0), Some(&echo())).unwrap(),
        1
    );
    let echoed = own_dm(&conn, OWNER, "a").unwrap().unwrap();
    assert_eq!(echoed.send_state, SendState::Queued);
    assert!(settle(&conn, OWNER, "a", SendState::Delivered).unwrap());
    assert_eq!(
        own_dm(&conn, OWNER, "a").unwrap().unwrap().send_state,
        SendState::Delivered
    );
    // The settled row is gone; the next one still gets a fresh seq.
    assert_eq!(append(&conn, &row("dm:bob", "b", 0), None).unwrap(), 2);
    assert_eq!(append(&conn, &row("dm:carol", "c", 0), None).unwrap(), 1);
    // A failed echo insert (duplicate client id) stores no row.
    assert!(append(&conn, &row("dm:bob", "b", 0), None).is_err());
    assert_eq!(unsettled_count(&conn, OWNER).unwrap(), 2);
}

#[test]
fn the_stream_head_blocks_the_rows_behind_it() {
    let conn = fixture::conn();
    append(&conn, &row("dm:bob", "a", 50), None).unwrap();
    append(&conn, &row("dm:bob", "b", 0), None).unwrap();
    append(&conn, &row("dm:carol", "c", 0), None).unwrap();
    let ids = |now| -> Vec<String> {
        due(&conn, OWNER, now, &["friend_handshake"])
            .unwrap()
            .into_iter()
            .map(|r| r.client_id)
            .collect()
    };
    assert_eq!(ids(10), ["c"]);
    assert_eq!(
        next_wake(&conn, OWNER, &["friend_handshake"]).unwrap(),
        Some(0)
    );
    update(&conn, OWNER, "a", &sent(1, 500)).unwrap();
    assert_eq!(ids(10), ["b", "c"]);
    // A failed `dm` head no longer holds the DMs behind it (D22 corrected:
    // the chain seqs set the order, review LV22 hypothesis B) ...
    let failed = Update {
        state: SendState::Failed,
        wedge_reason: Some("deadline"),
        ..sent(1, 500)
    };
    update(&conn, OWNER, "a", &failed).unwrap();
    assert_eq!(ids(10), ["b", "c"]);
    // ... while any other ordered stream's failed head blocks until it is
    // discarded (a `friend_handshake` row waits only for the row it names,
    // plan HOL1: `a_handshake_row_waits_for_its_named_dependency_...`).
    append(&conn, &row("media_key:dan", "d", 50), None).unwrap();
    append(&conn, &row("media_key:dan", "e", 0), None).unwrap();
    update(&conn, OWNER, "d", &failed).unwrap();
    assert_eq!(ids(10), ["b", "c"]);
    settle(&conn, OWNER, "d", SendState::Failed).unwrap();
    assert_eq!(ids(10), ["b", "c", "e"]);
}

#[test]
fn expired_rows_and_lookups_by_seq() {
    let conn = fixture::conn();
    append(&conn, &row("dm:bob", "a", 0), None).unwrap();
    assert_eq!(expired(&conn, OWNER, 999).unwrap().len(), 0);
    assert_eq!(expired(&conn, OWNER, 1_000).unwrap()[0].client_id, "a");
    assert_eq!(
        get_at(&conn, OWNER, "dm:bob", place(1))
            .unwrap()
            .unwrap()
            .client_id,
        "a"
    );
    let earlier = StreamPlace {
        epoch: Epoch::restored(4),
        seq: 1,
    };
    assert_eq!(get_at(&conn, OWNER, "dm:bob", earlier).unwrap(), None);
    assert!(get(&conn, OWNER, "zz").unwrap().is_none());
    assert!(update(&conn, OWNER, "zz", &sent(1, 0)).unwrap().is_none());
}

#[test]
fn a_resend_is_received_once() {
    let conn = fixture::conn();
    assert!(mark_received(&conn, OWNER, "dm:bob", "a").unwrap());
    assert!(!mark_received(&conn, OWNER, "dm:bob", "a").unwrap());
    assert!(mark_received(&conn, OWNER, "dm:carol", "a").unwrap());
}

#[test]
fn rows_survive_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("outbox.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        conn.execute_batch(crate::SCHEMA).unwrap();
        crate::repo::identity::insert(&conn, OWNER, "me", 0, "aaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        append(&conn, &row("dm:bob", "a", 0), Some(&echo())).unwrap();
    }
    let conn = Connection::open(&path).unwrap();
    let rows = due(&conn, OWNER, 0, &["friend_handshake"]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].client_id.as_str(), rows[0].state),
        ("a", SendState::Queued)
    );
    assert_eq!(rows[0].payload, b"frame");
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

#[test]
fn a_received_message_keeps_its_place_in_the_senders_stream() {
    let conn = fixture::conn();
    let place = StreamPlace {
        epoch: Epoch::restored(3),
        seq: 7,
    };
    let theirs = NewDm {
        sender_key: "bob",
        message_id: "m1",
        stream_place: Some(place),
        ..echo()
    };
    crate::repo::messages::insert_dm(&conn, &theirs).unwrap();
    let bob = ConversationContext::Dm {
        peer_key: "bob".into(),
    };
    let held = direct_history(&conn, OWNER, &bob, 10, None).unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].stream_place, Some(place));
}

#[test]
fn prefix_rows_are_one_sessions_streams_only() {
    let conn = fixture::conn();
    for (stream, id) in [
        ("media_key:c/ch/bob", "a"),
        ("media_key:c/ch/carol", "b"),
        ("media_key:c/ch2/bob", "c"),
        ("dm:bob", "d"),
    ] {
        append(&conn, &row(stream, id, 0), None).unwrap();
    }
    let ids: Vec<String> = (prefix_rows(&conn, OWNER, "media_key:c/ch/").unwrap())
        .into_iter()
        .map(|r| r.client_id)
        .collect();
    assert_eq!(ids, ["a", "b"]);
}

/// A row carries the whole time its echo was written at, which each
/// attempt's frame sends, and the conversation's floor is raised with it, so
/// the next time given out there is later even after a restart.
#[test]
fn a_row_carries_when_its_echo_was_written_and_raises_the_floor() {
    let conn = fixture::conn();
    let time = HybridTime {
        wall_ms: 500,
        tick: 3,
    };
    let at_500 = NewDm { time, ..echo() };
    append(&conn, &row("dm:bob", "a", 0), Some(&at_500)).unwrap();
    append(&conn, &row("dm:bob", "b", 0), None).unwrap();
    let written = |id| get(&conn, OWNER, id).unwrap().unwrap().written;
    assert_eq!(written("a"), Some(time));
    assert_eq!(written("b"), None);
    assert_eq!(own_dm(&conn, OWNER, "a").unwrap().unwrap().time, time);
    assert_eq!(
        crate::repo::time_floors::all(&conn, OWNER).unwrap(),
        [(
            rekindle_types::hybrid_time::TimeScope::Dm("bob".into()),
            crate::repo::time_floors::Floor { time, epoch: None }
        )]
    );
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

fn at(state: SendState) -> Update<'static> {
    Update {
        state,
        attempts: 1,
        next_at: 0,
        deadline: 1_000,
        wedge_reason: None,
    }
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

/// Review RV3 (d3bcd308): a cancelled request or a session's end discards
/// every row still on the stream, a `sent` one and a wedged `failed` one
/// awaiting Retry as well as a `queued` one.
#[test]
fn prefix_rows_are_every_row_still_on_the_streams() {
    let conn = fixture::conn();
    for id in ["a", "b", "c"] {
        append(&conn, &row("friend_handshake:bob", id, 0), None).unwrap();
    }
    update(&conn, OWNER, "b", &sent(1, 500)).unwrap();
    let wedged = Update {
        state: SendState::Failed,
        wedge_reason: Some("refused"),
        ..sent(1, 500)
    };
    update(&conn, OWNER, "c", &wedged).unwrap();
    let ids: Vec<String> = (prefix_rows(&conn, OWNER, "friend_handshake:bob").unwrap())
        .into_iter()
        .map(|r| r.client_id)
        .collect();
    assert_eq!(ids, ["a", "b", "c"]);
}

/// Review RV3 (151be550): hearing from the peer again brings each landed
/// row's re-ask forward to `at`, never later and never a queued row's.
#[test]
fn reschedule_sent_brings_only_landed_rows_forward() {
    let conn = fixture::conn();
    for id in ["late", "soon", "queued"] {
        append(&conn, &row("dm:bob", id, 900), None).unwrap();
    }
    update(&conn, OWNER, "late", &sent(1, 500)).unwrap();
    update(&conn, OWNER, "soon", &sent(1, 50)).unwrap();
    append(&conn, &row("dm:carol", "other", 0), None).unwrap();
    update(&conn, OWNER, "other", &sent(1, 500)).unwrap();
    assert_eq!(reschedule_sent(&conn, OWNER, "dm:bob", 100).unwrap(), 1);
    let next_at = |id| get(&conn, OWNER, id).unwrap().unwrap().next_at;
    assert_eq!(
        [
            next_at("late"),
            next_at("soon"),
            next_at("queued"),
            next_at("other")
        ],
        [100, 50, 900, 500]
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

/// Plan HOL1 (lead decision 47): a `friend_handshake` row is due once the
/// row it names left the table, whatever stands before it, and a failed
/// dependency holds it; a `dm` row still waits behind an earlier row not
/// yet due.
#[test]
fn a_handshake_row_waits_for_its_named_dependency_and_a_dm_row_for_its_place() {
    let conn = fixture::conn();
    let fh = "friend_handshake:bob";
    let dependent = |id: &'static str, on: &'static str| NewRow {
        depends_on: Some(on),
        ..row(fh, id, 0)
    };
    for new in [
        row(fh, "FriendAccept:1", 500),
        dependent("FriendsKey:1", "FriendAccept:1"),
        row(fh, "GroupDmInvite:1", 0),
        row(fh, "FriendAccept:2", 0),
        dependent("FriendsKey:2", "FriendAccept:2"),
        row("dm:bob", "a", 500),
        row("dm:bob", "b", 0),
    ] {
        append(&conn, &new, None).unwrap();
    }
    let failed = Update {
        state: SendState::Failed,
        attempts: 1,
        next_at: 0,
        deadline: 1_000,
        wedge_reason: Some("prekey_rejected"),
    };
    assert!(update(&conn, OWNER, "FriendAccept:2", &failed)
        .unwrap()
        .is_some());
    let due_ids = |conn: &Connection| -> Vec<String> {
        due(conn, OWNER, 100, &["friend_handshake"])
            .unwrap()
            .into_iter()
            .map(|r| r.client_id)
            .collect()
    };
    assert_eq!(due_ids(&conn), ["GroupDmInvite:1"]);
    assert!(settle(&conn, OWNER, "FriendAccept:1", SendState::Delivered).unwrap());
    let mut now_due = due_ids(&conn);
    now_due.sort();
    assert_eq!(now_due, ["FriendsKey:1", "GroupDmInvite:1"]);
}
