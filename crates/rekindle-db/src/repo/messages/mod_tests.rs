use super::*;
use crate::repo::channels::{self, StoredChannel};
use crate::repo::communities::{self, NewCommunity};
use crate::repo::fixture::{self, OWNER};
use crate::repo::history_gap;

fn seed(conn: &Connection) {
    communities::insert(
        conn,
        OWNER,
        &NewCommunity {
            id: "c1",
            name: "C",
            joined_at: 1,
            my_pseudonym_key: "p",
            mek_generation: 1,
            member_registry_key: None,
            my_subkey_index: None,
        },
    )
    .unwrap();
    channels::insert(
        conn,
        OWNER,
        "c1",
        &StoredChannel {
            id: "ch1",
            name: "general",
            channel_type: "text",
            category_id: None,
            topic: "",
            slowmode_seconds: 0,
            nsfw: false,
            mek_generation: 1,
            parent_voice_channel_id: None,
        },
    )
    .unwrap();
}

/// The newest `limit` messages with Bob before `before`.
fn with_bob(conn: &Connection, limit: u32, before: Option<&HistoryPlace>) -> Vec<DmRow> {
    let bob = ConversationContext::Dm {
        peer_key: "bob".into(),
    };
    direct_history(conn, OWNER, &bob, limit, before).unwrap()
}

/// Mark `writer`'s gap through `seq` in `conversation` (a DM or a group) at
/// `ms`.
fn gap(
    conn: &Connection,
    conversation: &ConversationContext,
    writer: &str,
    seq: u64,
    ms: u64,
) -> rusqlite::Result<HistoryPlace> {
    let at = (conversation.id(), conversation.kind());
    let placed = (&TimeScope::from(conversation), HybridTime::unordered(ms));
    history_gap::insert(conn, OWNER, at, writer, seq, placed)
}

/// A message `body` with client id `id`.
fn dm<'a>(
    peer: &'a str,
    sender: &'a str,
    ts: u64,
    (body, id): (&'a str, &'a str),
    reply_to: Option<&'a str>,
) -> NewDm<'a> {
    NewDm {
        owner_key: OWNER,
        peer_key: peer,
        conversation_type: rekindle_types::message::ConversationType::Dm,
        expire_seconds: 0,
        expire_at: None,
        sender_key: sender,
        body,
        time: HybridTime::unordered(ts),
        message_id: id,
        reply_to,
        stream_place: None,
        send_state: if sender == OWNER {
            SendState::Queued
        } else {
            SendState::Delivered
        },
    }
}

#[test]
fn a_reply_points_at_its_parent_and_a_replayed_message_is_stored_once() {
    let conn = fixture::conn();
    let parent = insert_dm(&conn, &dm("bob", "bob", 1, ("m1", "id1"), None))
        .unwrap()
        .id;
    let reply = insert_dm(&conn, &dm("bob", OWNER, 2, ("m2", "id2"), Some("id1")))
        .unwrap()
        .id;
    let orphan = insert_dm(&conn, &dm("bob", "bob", 3, ("m3", "id3"), Some("gone")))
        .unwrap()
        .id;
    let reply_to = |id: i64| -> Option<i64> {
        conn.query_row(
            "SELECT reply_to_id FROM messages WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(reply_to(reply), Some(parent));
    assert_eq!(reply_to(orphan), None);
    assert_eq!(
        insert_dm(&conn, &dm("bob", "bob", 1, ("m1", "id1"), None)).unwrap(),
        StoredDm {
            id: parent,
            inserted: false
        }
    );
    assert_eq!(with_bob(&conn, 10, None).len(), 3);
}

/// Audit D-2: messages are not deduplicated by time. Two inbound and
/// two outbound DMs in the same millisecond are four rows, and a peer's
/// message reusing our client id is a row of its own.
#[test]
fn messages_in_one_millisecond_are_all_stored() {
    let conn = fixture::conn();
    for (sender, id) in [
        ("bob", "in1"),
        ("bob", "in2"),
        (OWNER, "out1"),
        (OWNER, "out2"),
    ] {
        assert!(
            insert_dm(&conn, &dm("bob", sender, 7, ("same ms", id), None))
                .unwrap()
                .inserted
        );
    }
    let ours = insert_dm(&conn, &dm("bob", OWNER, 8, ("mine", "dup"), None)).unwrap();
    let theirs = insert_dm(&conn, &dm("bob", "bob", 8, ("theirs", "dup"), None)).unwrap();
    assert!(theirs.inserted);
    assert_ne!(ours.id, theirs.id);
    let history = with_bob(&conn, 10, None);
    assert_eq!(history.len(), 6);
    assert_eq!(history.iter().filter(|m| m.time.wall_ms == 7).count(), 4);
    assert_eq!(
        history.iter().find(|m| m.id == ours.id).unwrap().body,
        "mine"
    );
}

#[test]
fn dm_history_pages_back_and_the_inbox_shows_each_conversation_once() {
    let conn = fixture::conn();
    conn.execute(
        "INSERT INTO friends (owner_key, public_key, added_at, friendship_state) \
         VALUES (?1, 'bob', 0, 'accepted')",
        [OWNER],
    )
    .unwrap();
    for (peer, sender, ts, text) in [
        ("bob", "bob", 1, ("m1", "id1")),
        ("bob", OWNER, 2, ("m2", "id2")),
        ("bob", "bob", 3, ("m3", "id3")),
        ("carol", "carol", 5, ("hey", "id5")),
    ] {
        let row = NewDm {
            stream_place: Some(StreamPlace {
                epoch: rekindle_types::epoch::Epoch::restored(1),
                seq: ts,
            }),
            ..dm(peer, sender, ts, text, None)
        };
        insert_dm(&conn, &row).unwrap();
    }
    let newest = with_bob(&conn, 2, None);
    let times: Vec<u64> = newest.iter().map(|m| m.time.wall_ms).collect();
    assert_eq!(times, [2, 3]);
    let older = with_bob(&conn, 2, Some(&newest[0].place()));
    assert_eq!(older.len(), 1);
    assert_eq!(older[0].body, "m1");
    assert!(!older[0].is_read);
    let bob = rekindle_types::subscription_events::ConversationRef::dm("bob");
    let all = rekindle_types::read_position::Seen::Everything;
    crate::repo::read_positions::mark_read(&conn, OWNER, &bob, &all).unwrap();
    assert!(with_bob(&conn, 10, None).iter().all(|m| m.is_read));
    let inbox = |peer, limit| -> Vec<(String, String)> {
        dm_inbox(&conn, OWNER, peer, limit)
            .unwrap()
            .into_iter()
            .map(|m| (m.peer_key, m.body))
            .collect()
    };
    assert_eq!(
        inbox(None, 10),
        [("carol".into(), "hey".into()), ("bob".into(), "m3".into())]
    );
    assert_eq!(inbox(Some("bob"), 1), [("bob".into(), "m3".into())]);
}

/// Pages of every size show each message once, though all of them share one
/// millisecond and one author begins again at 1 in a later epoch.
#[test]
fn a_page_that_ends_inside_a_millisecond_drops_nothing() {
    let conn = fixture::conn();
    let numbered = [("a", 1, 1), ("b", 1, 2), ("c", 2, 1), ("d", 2, 2)];
    for (id, epoch, seq) in numbered {
        let row = NewDm {
            stream_place: Some(StreamPlace {
                epoch: rekindle_types::epoch::Epoch::restored(epoch),
                seq,
            }),
            ..dm("bob", "bob", 7, (id, id), None)
        };
        insert_dm(&conn, &row).unwrap();
    }
    insert_dm(&conn, &dm("bob", "zoe", 7, ("e", "e"), None)).unwrap();
    let whole: Vec<String> = (with_bob(&conn, 10, None).into_iter())
        .map(|m| m.body)
        .collect();
    assert_eq!(whole, ["a", "b", "c", "d", "e"]);
    for limit in 1..=5 {
        let mut shown = Vec::new();
        let mut before = None;
        loop {
            let page = with_bob(&conn, limit, before.as_ref());
            let Some(oldest) = page.first() else { break };
            before = Some(oldest.place());
            shown.splice(0..0, page.into_iter().map(|m| m.body));
        }
        assert_eq!(shown, whole, "pages of {limit}");
    }
}

/// D23: a history gap is a local row of the conversation, stored once
/// per `(peer, through_seq)`, read in history and kept off the inbox.
#[test]
fn a_history_gap_is_stored_once_and_read_back_in_history() {
    let conn = fixture::conn();
    insert_dm(&conn, &dm("bob", "bob", 1, ("m1", "id1"), None)).unwrap();
    let bob = ConversationContext::Dm {
        peer_key: "bob".into(),
    };
    let first = gap(&conn, &bob, "bob", 4, 2).unwrap();
    assert_eq!(gap(&conn, &bob, "bob", 4, 3).unwrap(), first);
    assert_ne!(gap(&conn, &bob, "bob", 9, 3).unwrap(), first);
    assert!(gap(&conn, &bob, "bob", 0, 3).is_err());
    let history = with_bob(&conn, 10, None);
    assert_eq!(history.len(), 3);
    let marker = history.iter().find(|m| m.place() == first).unwrap();
    assert_eq!(marker.history_gap_through, Some(4));
    assert_eq!(
        (marker.sender_key.as_str(), marker.body.as_str()),
        ("bob", "")
    );
    assert!(marker.is_read && marker.send_state == SendState::Delivered);
    assert_eq!(history[0].history_gap_through, None);
    let inbox = dm_inbox(&conn, OWNER, None, 10).unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].body, "m1");
}

#[test]
fn a_channel_post_row_projects_its_settle_onto_the_post() {
    let conn = fixture::conn();
    seed(&conn);
    let row = super::super::outbox::NewRow {
        owner_key: OWNER,
        stream: "channel_post:rk:4",
        client_id: "m1",
        kind: "channel_post",
        payload: b"{}",
        next_at: 0,
        deadline: i64::MAX,
        depends_on: None,
        epoch: Some(rekindle_types::epoch::Epoch::restored(6)),
    };
    let post = channel::ChannelMessageInsert {
        owner_key: OWNER,
        community_id: "c1",
        channel_id: "ch1",
        sender_key: "p",
        body: "hi",
        time: HybridTime::unordered(1),
        stream_place: None,
        mek_generation: None,
        message_id: "m1",
        chain: None,
        automod_blurred: false,
        forwarded_from_author: None,
        broadcast_of: None,
        flags: 0,
        attachment_json: None,
        send_state: SendState::Queued,
        reply_to: None,
        mentions_me: false,
    };
    let place =
        super::super::outbox::enqueue_post(&conn, &row, Some(&post), SendState::Queued).unwrap();
    let rows = super::super::outbox::stream_rows(&conn, OWNER, "channel_post:rk:4").unwrap();
    assert_eq!(rows.len(), 1);
    // The echo has the row's place in our stream, as its readers store it.
    let placed: (Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT stream_epoch, stream_seq FROM messages WHERE message_id = 'm1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(placed, (Some(6), i64::try_from(place.seq).ok()));
    assert_eq!(place.epoch.get(), 6);
    super::super::outbox::settle(&conn, OWNER, "m1", SendState::Sent).unwrap();
    assert_eq!(
        super::super::outbox::stream_rows(&conn, OWNER, "channel_post:rk:4")
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        send_state(&conn, OWNER, "m1").unwrap(),
        Some(SendState::Sent)
    );
    assert!(conn
        .execute(
            "UPDATE messages SET send_state = 'lost' WHERE message_id = 'm1'",
            [],
        )
        .is_err());
}

#[test]
fn a_message_names_its_conversation_and_type() {
    use rekindle_types::message::ConversationType;
    let conn = fixture::conn();
    insert_dm(&conn, &dm("bob", "bob", 1, ("m1", "id1"), None)).unwrap();
    assert_eq!(
        super::conversation_of(&conn, OWNER, "id1").unwrap(),
        Some(("bob".to_string(), ConversationType::Dm))
    );
    conn.execute(
        "INSERT INTO messages (owner_key, conversation_id, conversation_type, sender_key, \
         body, timestamp, message_id) VALUES (?1, 'g', 'group_dm', 's', 'b', 0, 'id2')",
        [OWNER],
    )
    .unwrap();
    assert_eq!(
        super::conversation_of(&conn, OWNER, "id2").unwrap(),
        Some(("g".to_string(), ConversationType::GroupDm))
    );
    assert_eq!(super::conversation_of(&conn, OWNER, "none").unwrap(), None);
}

/// G4: a retired stretch is held only when every stream seq strictly
/// between the cursor's and the next entry's is a stored message of the
/// writer in the conversation; a gap marker or another writer's row
/// never counts, and a next at or below the cursor's holds nothing.
#[test]
fn a_retired_stretch_is_held_only_when_every_stream_seq_is_stored() {
    let conn = fixture::conn();
    let group = ("g", rekindle_types::message::ConversationType::GroupDm);
    let at = |epoch, seq| StreamPlace {
        epoch: rekindle_types::epoch::Epoch::restored(epoch),
        seq,
    };
    let stored = |sender: &str, seq: u64, id: &str| {
        let mut row = dm("g", sender, seq, ("hi", id), None);
        row.conversation_type = group.1;
        row.stream_place = Some(at(1, seq));
        insert_dm(&conn, &row).unwrap();
    };
    stored("ann", 3, "a3");
    stored("ann", 4, "a4");
    stored("bea", 5, "b5");
    let conversation = ConversationContext::GroupDm {
        group_id: "g".into(),
    };
    gap(&conn, &conversation, "ann", 5, 1).unwrap();
    let held_from =
        |after, next| history_gap::stretch_held(&conn, OWNER, group, "ann", (after, next));
    let held = |after, next| held_from(Some(at(1, after)), at(1, next));
    assert!(!held_from(None, at(1, 5)).unwrap(), "1 and 2 are missing");
    assert!(held_from(None, at(2, 1)).unwrap(), "a stream's first");
    assert!(
        !held_from(Some(at(1, 4)), at(2, 5)).unwrap(),
        "nothing says where the first epoch ended"
    );
    assert!(held(2, 5).unwrap(), "3 and 4 are stored");
    assert!(held(4, 5).unwrap(), "nothing between");
    assert!(!held(1, 5).unwrap(), "2 is missing");
    assert!(!held(2, 6).unwrap(), "5 is another writer's");
    assert!(!held(5, 5).unwrap(), "a next at the cursor's holds nothing");
    assert!(!held(6, 5).unwrap(), "nor one below it");
}
