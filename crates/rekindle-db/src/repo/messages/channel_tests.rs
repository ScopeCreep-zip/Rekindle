use super::*;
use crate::repo::fixture::{self, OWNER};

fn at(wall_ms: u64, tick: u32) -> HybridTime {
    HybridTime { wall_ms, tick }
}

/// Message `id` of alice, number `seq` of her stream, written at `wall_ms`.
fn row(id: &str, wall_ms: u64, seq: u64) -> ChannelMessageInsert<'_> {
    ChannelMessageInsert {
        owner_key: OWNER,
        community_id: "c",
        channel_id: "ch",
        sender_key: "alice",
        body: id,
        time: at(wall_ms, 0),
        stream_place: Some(StreamPlace {
            epoch: rekindle_types::epoch::Epoch::restored(1),
            seq,
        }),
        mek_generation: Some(1),
        message_id: id,
        chain: None,
        automod_blurred: false,
        forwarded_from_author: None,
        broadcast_of: None,
        flags: 0,
        attachment_json: None,
        send_state: SendState::Delivered,
        mentions_me: false,
        reply_to: None,
    }
}

fn shown(conn: &Connection) -> Vec<String> {
    (page(conn, OWNER, "ch", None, 10).unwrap().into_iter())
        .map(|m| m.body)
        .collect()
}

#[test]
fn page_is_oldest_first_and_before_bounds_it() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    for (id, ts, seq) in [("a", 10, 1), ("b", 20, 2), ("c", 30, 3)] {
        insert(&conn, &row(id, ts, seq)).unwrap();
    }
    assert_eq!(shown(&conn), ["a", "b", "c"]);
    let newest = page(&conn, OWNER, "ch", None, 1).unwrap();
    let older = page(&conn, OWNER, "ch", Some(&newest[0].place()), 10).unwrap();
    let bodies: Vec<&str> = older.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(bodies, ["a", "b"]);
    assert_eq!(
        find_by_message_id(&conn, OWNER, "ch", "b")
            .unwrap()
            .unwrap()
            .body,
        "b"
    );
}

#[test]
fn a_broadcast_reply_names_its_thread_after_a_reload() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    let reply = ThreadReplyRef {
        thread_id: "0a".repeat(16),
        message_id: "tmsg_1".into(),
    };
    let shown = ChannelMessageInsert {
        broadcast_of: Some(&reply),
        ..row("copy", 10, 1)
    };
    insert(&conn, &shown).unwrap();
    insert(&conn, &row("plain", 20, 2)).unwrap();
    let read = page(&conn, OWNER, "ch", None, 10).unwrap();
    assert_eq!(read[0].broadcast_of, Some(reply));
    assert_eq!(read[1].broadcast_of, None);
}

/// A member's stream numbers say nothing about another member's: a
/// newcomer's first post is shown when it was written, not among the oldest.
#[test]
fn a_newcomers_first_post_is_shown_when_it_was_written() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    insert(&conn, &row("the 500th", 10, 500)).unwrap();
    let newcomer = ChannelMessageInsert {
        sender_key: "bob",
        ..row("the first", 20, 1)
    };
    insert(&conn, &newcomer).unwrap();
    assert_eq!(shown(&conn), ["the 500th", "the first"]);
}

/// Time, then tick, then sender, then the sender's stream, whatever order
/// the messages arrived in.
#[test]
fn one_order_whatever_the_arrival() {
    let order = [
        ("t9", "bob", at(9, 0), 9),
        ("t10", "bob", at(10, 0), 1),
        ("t10.1 alice 3", "alice", at(10, 1), 3),
        ("t10.1 alice 4", "alice", at(10, 1), 4),
        ("t10.1 bob", "bob", at(10, 1), 2),
    ];
    let bodies = order.map(|(id, ..)| id);
    let mut arrivals = [order; 2];
    arrivals[1].reverse();
    for arrival in arrivals {
        let conn = fixture::conn();
        fixture::community(&conn, "c");
        for (id, sender_key, time, seq) in arrival {
            let message = ChannelMessageInsert {
                sender_key,
                time,
                ..row(id, 0, seq)
            };
            insert(&conn, &message).unwrap();
        }
        assert_eq!(shown(&conn), bodies);
    }
}

#[test]
fn a_stored_message_raises_the_floor_of_its_community() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    insert(&conn, &row("new", 30, 2)).unwrap();
    insert(&conn, &row("late", 10, 1)).unwrap();
    let floor = crate::repo::time_floors::Floor {
        time: at(30, 0),
        epoch: None,
    };
    assert_eq!(
        crate::repo::time_floors::all(&conn, OWNER).unwrap(),
        [(TimeScope::Community("c".into()), floor)]
    );
}

#[test]
fn a_failed_posts_reason_is_kept_for_the_reload() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    let sent = ChannelMessageInsert {
        sender_key: OWNER,
        send_state: SendState::Sent,
        ..row("ours", 10, 1)
    };
    insert(&conn, &sent).unwrap();
    insert(&conn, &row("theirs", 20, 2)).unwrap();
    let reason = "Not delivered: you were removed from the community";
    assert!(fail_own_post(&conn, OWNER, "ours", reason).unwrap());
    // A received message has no send to fail.
    assert!(!fail_own_post(&conn, OWNER, "theirs", reason).unwrap());
    let read = page(&conn, OWNER, "ch", None, 10).unwrap();
    assert_eq!(read[0].send_state, SendState::Failed);
    assert_eq!(read[0].failure_reason.as_deref(), Some(reason));
    assert_eq!(read[1].send_state, SendState::Delivered);
    assert_eq!(read[1].failure_reason, None);
}

#[test]
fn the_notification_gate_reads_the_stored_mention_and_flags() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    let mention = ChannelMessageInsert {
        mentions_me: true,
        flags: 4,
        ..row("ping", 10, 1)
    };
    insert(&conn, &mention).unwrap();
    insert(&conn, &row("plain", 20, 2)).unwrap();
    assert_eq!(
        notify_fields(&conn, OWNER, "ping").unwrap(),
        Some((true, 4))
    );
    assert_eq!(
        notify_fields(&conn, OWNER, "plain").unwrap(),
        Some((false, 0))
    );
    assert_eq!(notify_fields(&conn, OWNER, "absent").unwrap(), None);
}

#[test]
fn history_ranges_span_each_channels_messages() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    conn.execute(
        "INSERT INTO channels (owner_key, id, community_id, name, channel_type) \
         VALUES (?1, ?2, 'c', 'general', 'text')",
        params![OWNER, "05".repeat(16)],
    )
    .unwrap();
    let channel = "05".repeat(16);
    for (id, ts, seq) in [("a", 10, 4), ("b", 30, 9), ("c", 20, 1)] {
        let message = ChannelMessageInsert {
            channel_id: &channel,
            ..row(id, ts, seq)
        };
        insert(&conn, &message).unwrap();
    }
    assert_eq!(
        history_ranges(&conn, OWNER, "c").unwrap(),
        vec![HistoryRange {
            channel_id: ChannelId([5; 16]),
            oldest_ms: 10,
            newest_ms: 30,
        }]
    );
    assert_eq!(history_ranges(&conn, OWNER, "other").unwrap().len(), 0);
}

/// A departure's head names a seq of the author's chain. The posts read
/// from that chain past it are dropped; those at or below it, and those
/// read from another record of the same author, are kept; a second pass
/// drops nothing; and with no head, nothing read from the chain is kept.
#[test]
fn posts_read_past_a_departures_head_are_dropped_once() {
    let conn = fixture::conn();
    fixture::community(&conn, "c");
    let read = [
        ("kept", 10, "rec", 1),
        ("past", 20, "rec", 2),
        ("later", 30, "rec", 3),
        ("rejoined", 40, "rec2", 5),
    ];
    for (id, ts, record, seq) in read {
        let message = ChannelMessageInsert {
            chain: Some(ChainPlace { record, seq }),
            ..row(id, ts, seq)
        };
        insert(&conn, &message).unwrap();
    }
    let dropped = drop_past_head(&conn, OWNER, "alice", "rec", 1, 99).unwrap();
    let ids: Vec<&str> = dropped.iter().map(|post| post.message.as_str()).collect();
    assert_eq!(ids, ["later", "past"]);
    assert!(dropped.iter().all(|post| post.channel == "ch"));
    assert_eq!(shown(&conn), ["kept", "rejoined"]);
    assert_eq!(
        drop_past_head(&conn, OWNER, "alice", "rec", 1, 99).unwrap(),
        Vec::<PostKey>::new()
    );
    let unheaded = drop_past_head(&conn, OWNER, "alice", "rec", 0, 99).unwrap();
    assert_eq!(
        unheaded.len(),
        1,
        "with no head, the post at seq 1 goes too"
    );
    assert_eq!(shown(&conn), ["rejoined"]);
}
