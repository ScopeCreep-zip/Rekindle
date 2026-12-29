use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::hybrid_time::HybridTime;

use super::*;
use crate::repo::fixture::{self, OWNER};
use crate::repo::threads::{insert_message, ThreadMessageRow};

fn seeded() -> Connection {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    conn
}

fn put(conn: &Connection, thread: &str, decision: Decision) -> bool {
    decide(conn, OWNER, ("c", thread), decision, 5).unwrap()
}

/// `author`'s reply number `seq` in `thread`, written at `wall_ms`.
fn reply(conn: &Connection, thread: &str, author: &str, wall_ms: u64, seq: u64) {
    store(conn, (thread, false), author, wall_ms, seq, false);
}

/// [`reply`], in a thread that concerns us or not.
fn store(
    conn: &Connection,
    (thread, concerns_me): (&str, bool),
    author: &str,
    wall_ms: u64,
    seq: u64,
    mentions_me: bool,
) {
    let row = ThreadMessageRow {
        thread_id: thread,
        message_id: &format!("{thread}-{seq}"),
        sender_pseudonym: author,
        body: "b",
        time: HybridTime { wall_ms, tick: 0 },
        stream_place: StreamPlace {
            epoch: Epoch::restored(1),
            seq,
        },
        reply_to_id: None,
        mentions_me,
        concerns_me,
    };
    insert_message(conn, OWNER, "c", &row).unwrap();
}

/// A community where we are "me".
fn joined() -> Connection {
    let conn = seeded();
    conn.execute("UPDATE communities SET my_pseudonym_key = 'me'", [])
        .unwrap();
    conn
}

#[test]
fn a_reply_to_our_thread_follows_it_until_we_say_otherwise() {
    let conn = joined();
    let followed = || is_followed(&conn, OWNER, "c", "t").unwrap();
    let ours = ("t", true);
    store(&conn, ours, "ann", 10, 1, false);
    assert!(followed());
    put(&conn, "t", Decision::Unfollow);
    store(&conn, ours, "ann", 20, 2, false);
    assert!(!followed(), "our own choice stands");
    store(&conn, ours, "ann", 30, 3, true);
    assert!(followed(), "they mentioned us");
    put(&conn, "t", Decision::Unfollow);
    reply(&conn, "t", "me", 40, 1);
    assert!(followed(), "we replied");
}

#[test]
fn a_thread_between_others_is_not_followed() {
    let conn = joined();
    reply(&conn, "t", "ann", 10, 1);
    assert!(!is_followed(&conn, OWNER, "c", "t").unwrap());
}

#[test]
fn a_thread_that_concerns_us_gives_way_to_our_own_choice() {
    let conn = seeded();
    let followed = || is_followed(&conn, OWNER, "c", "t").unwrap();
    assert!(!followed());
    assert!(put(&conn, "t", Decision::Concerned) && followed());
    assert!(put(&conn, "t", Decision::Unfollow) && !followed());
    assert!(!put(&conn, "t", Decision::Concerned) && !followed());
    assert!(put(&conn, "t", Decision::Follow) && followed());
    assert!(!put(&conn, "t", Decision::Follow), "nothing changed");
}

/// Mattermost pages by the time of the last reply alone and loses one of
/// these two at the end of a page.
#[test]
fn threads_whose_last_replies_share_a_millisecond_are_each_listed_once() {
    let conn = seeded();
    for (thread, author) in [("t1", "ann"), ("t2", "bea"), ("t3", "cal")] {
        put(&conn, thread, Decision::Follow);
        reply(&conn, thread, author, 10, 1);
        reply(&conn, thread, author, 20, 2);
    }
    put(&conn, "quiet", Decision::Follow);
    put(&conn, "t3", Decision::Unfollow);

    let mut listed = Vec::new();
    let mut before = None;
    loop {
        let found = page(&conn, OWNER, before.as_ref(), 1).unwrap();
        let Some(last) = found.into_iter().next() else {
            break;
        };
        assert_eq!(last.last_reply.time.wall_ms, 20);
        before = Some(last.last_reply);
        listed.push(last.thread);
    }
    let thread = |thread: &str| ConversationRef::thread("c", thread);
    assert_eq!(listed, [thread("t2"), thread("t1")]);
}
