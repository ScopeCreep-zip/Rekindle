use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::message::SendState;
use rusqlite::Connection;

use super::super::fixture::{place, row, sent};
use super::super::{append, settle, update, NewRow, Update};
use super::*;
use crate::repo::fixture::{self, OWNER};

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
