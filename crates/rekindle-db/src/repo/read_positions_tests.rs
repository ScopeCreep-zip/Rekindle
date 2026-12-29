use rusqlite::params;

use super::*;
use crate::repo::fixture::{self, OWNER};

fn channel() -> ConversationRef {
    ConversationRef::channel("c", "ch")
}

fn thread(community: &str) -> ConversationRef {
    ConversationRef::thread(community, "t")
}

fn dm() -> ConversationRef {
    ConversationRef::dm("f")
}

fn seeded() -> Connection {
    let conn = fixture::conn();
    for community in ["c", "d"] {
        fixture::community(&conn, community);
    }
    conn.execute("UPDATE communities SET my_pseudonym_key = 'me'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO friends (owner_key, public_key, added_at, friendship_state) \
         VALUES (?1, 'f', 0, 'accepted')",
        [OWNER],
    )
    .unwrap();
    conn
}

/// A message of `author` written at `ms`, number `seq` in `epoch`, with the id
/// `m<seq>`, which two authors can share.
fn message(conn: &Connection, kind: &str, author: &str, ms: i64, (epoch, seq): (i64, i64)) {
    let conversation = if kind == "dm" { "f" } else { "ch" };
    conn.execute(
        "INSERT INTO messages (owner_key, conversation_id, conversation_type, sender_key, body, \
         timestamp, stream_epoch, stream_seq, message_id) \
         VALUES (?1, ?2, ?3, ?4, 'b', ?5, ?6, ?7, 'm' || ?7)",
        params![OWNER, conversation, kind, author, ms, epoch, seq],
    )
    .unwrap();
}

fn named(author: &str, seq: u64) -> MessageRef {
    MessageRef {
        author: author.into(),
        message_id: format!("m{seq}"),
    }
}

fn see(conn: &Connection, conversation: &ConversationRef, messages: &[(&str, u64)]) -> bool {
    let seen = messages.iter().map(|(author, seq)| named(author, *seq));
    mark_read(conn, OWNER, conversation, &Seen::Messages(seen.collect())).unwrap()
}

fn see_everything(conn: &Connection, conversation: &ConversationRef) -> bool {
    mark_read(conn, OWNER, conversation, &Seen::Everything).unwrap()
}

fn count(conn: &Connection, conversation: &ConversationRef) -> u32 {
    let unread = unread(conn, OWNER, conversation).unwrap();
    unread.messages + unread.direct + unread.mentions
}

#[test]
fn a_message_that_arrives_late_is_unread_and_so_is_a_newcomers_first() {
    let conn = seeded();
    message(&conn, "channel", "ann", 10, (1, 1));
    message(&conn, "channel", "ann", 30, (1, 3));
    message(&conn, "channel", "me", 31, (1, 1));
    assert_eq!(count(&conn, &channel()), 2, "our own never counts");
    assert!(see_everything(&conn, &channel()));
    assert_eq!(count(&conn, &channel()), 0);
    assert!(!see_everything(&conn, &channel()));

    message(&conn, "channel", "ann", 20, (1, 2));
    message(&conn, "channel", "bea", 5, (1, 1));
    assert_eq!(count(&conn, &channel()), 2);
}

/// Ann's phone and laptop number their posts each in an epoch of its own.
#[test]
fn reading_one_device_of_an_author_leaves_the_other_unread() {
    let conn = seeded();
    message(&conn, "channel", "ann", 10, (2, 1));
    see_everything(&conn, &channel());
    message(&conn, "channel", "ann", 20, (1, 9));
    assert_eq!(count(&conn, &channel()), 1);
}

/// The reader jumps from the first message to the newest.
#[test]
fn what_was_jumped_over_stays_unread() {
    let conn = seeded();
    for seq in 1..=4 {
        message(&conn, "dm", "f", seq * 10, (1, seq));
    }
    assert!(see(&conn, &dm(), &[("f", 1), ("f", 4)]));
    let left = unread(&conn, OWNER, &dm()).unwrap();
    assert_eq!((left.messages, left.direct), (0, 2));
    assert!(!see(&conn, &dm(), &[("f", 4), ("f", 9)]), "9 is not held");
}

#[test]
fn a_shared_id_names_only_its_authors_message() {
    let conn = seeded();
    message(&conn, "channel", "ann", 10, (1, 1));
    message(&conn, "channel", "bea", 20, (1, 1));
    see(&conn, &channel(), &[("bea", 1)]);
    let position = load(&conn, OWNER, &channel()).unwrap();
    let first = StreamPlace {
        epoch: Epoch::restored(1),
        seq: 1,
    };
    assert!(position.covers("bea", first) && !position.covers("ann", first));
}

/// Our receipt says that everything before it was read.
#[test]
fn what_was_read_through_stops_before_the_first_unread() {
    let conn = seeded();
    for seq in 1..=4 {
        message(&conn, "dm", "f", seq * 10, (1, seq));
    }
    let through = || read_through(&conn, OWNER, "f").unwrap().map(|at| at.seq);
    assert_eq!(through(), None);
    see(&conn, &dm(), &[("f", 1), ("f", 2), ("f", 4)]);
    assert_eq!(through(), Some(2));
    see(&conn, &dm(), &[("f", 3)]);
    assert_eq!(through(), Some(4));
}

#[test]
fn marking_unread_takes_the_message_and_those_after_it() {
    let conn = seeded();
    for seq in 1..=3 {
        message(&conn, "dm", "f", seq * 10, (1, seq));
    }
    see_everything(&conn, &dm());
    let begun = Epoch::restored(7);
    let mark = |seq| mark_unread(&conn, OWNER, &dm(), &named("f", seq), begun).unwrap();
    assert!(!mark(9), "it is not held");
    assert_eq!(count(&conn, &dm()), 0);
    assert!(mark(2));
    assert_eq!(count(&conn, &dm()), 2);
    assert_eq!(load(&conn, OWNER, &dm()).unwrap().epoch(), Some(begun));
}

#[test]
fn a_mention_counts_once_and_goes_with_its_message() {
    let conn = seeded();
    message(&conn, "channel", "ann", 10, (1, 1));
    message(&conn, "channel", "ann", 20, (1, 2));
    conn.execute(
        "UPDATE messages SET mentions_me = 1 WHERE stream_seq = 2",
        [],
    )
    .unwrap();
    let held = unread(&conn, OWNER, &channel()).unwrap();
    assert_eq!((held.messages, held.mentions), (1, 1));
    conn.execute(
        "UPDATE messages SET body = '', deleted_at = 1 WHERE stream_seq = 2",
        [],
    )
    .unwrap();
    let left = unread(&conn, OWNER, &channel()).unwrap();
    assert_eq!((left.messages, left.mentions), (1, 0));
}

/// A member of one community can reuse the thread id of another's.
#[test]
fn the_same_thread_id_in_two_communities_is_two_threads() {
    let conn = seeded();
    for community in ["c", "d"] {
        conn.execute(
            "INSERT INTO thread_messages (owner_key, community_id, thread_id, message_id, \
             sender_pseudonym, timestamp, tick, stream_epoch, stream_seq) \
             VALUES (?1, ?2, 't', 'm1', 'ann', 10, 0, 1, 1)",
            params![OWNER, community],
        )
        .unwrap();
    }
    // A reply is named as a thread's history names it.
    let reply = MessageRef {
        author: "ann".into(),
        message_id: rekindle_types::thread::thread_reply_key("ann", "m1"),
    };
    assert!(mark_read(&conn, OWNER, &thread("c"), &Seen::Messages(vec![reply])).unwrap());
    assert_eq!(count(&conn, &thread("c")), 0);
    assert_eq!(count(&conn, &thread("d")), 1);
    conn.execute("UPDATE thread_messages SET mentions_me = 1", [])
        .unwrap();
    let held = unread(&conn, OWNER, &thread("d")).unwrap();
    assert_eq!((held.messages, held.mentions), (0, 1));
}

#[test]
fn another_devices_position_is_joined_and_every_one_is_listed() {
    let conn = seeded();
    message(&conn, "dm", "f", 10, (1, 1));
    let mut phone = ReadPosition::default();
    let seen = StreamPlace {
        epoch: Epoch::restored(1),
        seq: 1,
    };
    phone.read([("f", seen)]).unwrap();
    assert!(join(&conn, OWNER, &dm(), &phone).unwrap());
    assert!(!join(&conn, OWNER, &dm(), &phone).unwrap());
    assert_eq!(count(&conn, &dm()), 0);
    assert_eq!(all(&conn, OWNER).unwrap(), [(dm(), phone.clone())]);

    let stranger = ConversationRef::dm("gone");
    assert!(!join(&conn, OWNER, &stranger, &phone).unwrap(), "not held");
}

#[test]
fn a_position_goes_with_the_row_it_belongs_to() {
    let conn = seeded();
    message(&conn, "channel", "ann", 10, (1, 1));
    see_everything(&conn, &channel());
    conn.execute("DELETE FROM communities WHERE id = 'c'", [])
        .unwrap();
    assert_eq!(all(&conn, OWNER).unwrap().len(), 0);
    let runs: i64 = conn
        .query_row("SELECT COUNT(*) FROM read_runs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(runs, 0);
}
