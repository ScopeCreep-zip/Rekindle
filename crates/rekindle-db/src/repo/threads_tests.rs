use rekindle_types::search::{MessageSearch, SearchFilters, SearchSort};

use super::{
    insert_message, message_rows, Connection, HybridTime, StreamPlace, ThreadMessageRow, TimeScope,
};
use crate::repo::fixture::{self, OWNER};
use crate::repo::search::search;

const COMMUNITY: &str = "community";
const THREAD: &str = "thread";

fn at(wall_ms: u64) -> HybridTime {
    HybridTime { wall_ms, tick: 0 }
}

/// Number `seq` of an author's first stream.
fn numbered(seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: rekindle_types::epoch::Epoch::restored(1),
        seq,
    }
}

fn seeded() -> Connection {
    let conn = fixture::conn();
    fixture::community(&conn, COMMUNITY);
    conn
}

#[test]
fn thread_reply_id_is_scoped_to_its_verified_author() {
    let conn = seeded();
    let mut reply = ThreadMessageRow {
        thread_id: THREAD,
        message_id: "tmsg_shared",
        sender_pseudonym: "aa11",
        body: "first reply",
        time: at(2_000),
        stream_place: numbered(1),
        reply_to_id: None,
        mentions_me: false,
        concerns_me: false,
    };
    insert_message(&conn, OWNER, COMMUNITY, &reply).unwrap();
    reply.sender_pseudonym = "bb22";
    reply.body = "genuine reply";
    reply.time = at(3_000);
    insert_message(&conn, OWNER, COMMUNITY, &reply).unwrap();

    assert_eq!(message_rows(&conn, OWNER, COMMUNITY, THREAD).unwrap(), 2);
    let hits = search(
        &conn,
        OWNER,
        &MessageSearch {
            query: "reply".into(),
            filters: SearchFilters::default(),
            sort: SearchSort::Oldest,
            limit: 10,
            offset: 0,
        },
    )
    .unwrap();
    let replies: Vec<_> = hits
        .iter()
        .map(|hit| (&*hit.sender_key, hit.message_id.as_deref(), &*hit.body))
        .collect();
    assert_eq!(
        replies,
        [
            ("aa11", Some("aa11:tmsg_shared"), "first reply"),
            ("bb22", Some("bb22:tmsg_shared"), "genuine reply"),
        ],
    );
}

#[test]
fn a_repeated_thread_reply_notification_stores_one_row() {
    let conn = seeded();
    let reply = ThreadMessageRow {
        thread_id: THREAD,
        message_id: "tmsg_repeat",
        sender_pseudonym: "aa11",
        body: "reply",
        time: at(2_000),
        stream_place: numbered(1),
        reply_to_id: None,
        mentions_me: false,
        concerns_me: false,
    };
    let stored = [(); 2].map(|()| insert_message(&conn, OWNER, COMMUNITY, &reply).unwrap().new);
    assert_eq!(stored, [true, false]);
    assert_eq!(message_rows(&conn, OWNER, COMMUNITY, THREAD).unwrap(), 1);
}

#[test]
fn a_reply_that_arrives_late_does_not_raise_the_floor() {
    let conn = seeded();
    let newest = ThreadMessageRow {
        thread_id: THREAD,
        message_id: "tmsg_new",
        sender_pseudonym: "aa11",
        body: "new",
        time: at(9_000),
        stream_place: numbered(2),
        reply_to_id: None,
        mentions_me: false,
        concerns_me: false,
    };
    insert_message(&conn, OWNER, COMMUNITY, &newest).unwrap();
    let late = ThreadMessageRow {
        message_id: "tmsg_late",
        body: "late",
        time: at(4_000),
        stream_place: numbered(1),
        ..newest
    };
    insert_message(&conn, OWNER, COMMUNITY, &late).unwrap();
    let floor = crate::repo::time_floors::Floor {
        time: at(9_000),
        epoch: None,
    };
    assert_eq!(
        crate::repo::time_floors::all(&conn, OWNER).unwrap(),
        [(TimeScope::Community(COMMUNITY.into()), floor)]
    );
}
