use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::ConversationContext;
use rusqlite::Connection;

use super::fixture::{echo, own_dm, place, row, sent};
use super::*;
use crate::repo::fixture::{self, OWNER};
use crate::repo::messages::{direct_history, NewDm};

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
