use super::*;
use crate::repo::fixture::{self, OWNER};

const G: &str = "0123456789abcdef0123456789abcdef";
const S: &str = "group_dm:0123456789abcdef0123456789abcdef";

fn member(n: char) -> GroupDmRosterMember {
    GroupDmRosterMember {
        membership_generation: [1; 16],
        identity: n.to_string().repeat(64),
        profile_record_key: format!("VLD0:{}", "P".repeat(43)),
        display_name: format!("member {n}"),
    }
}

fn group() -> GroupDmRow {
    GroupDmRow {
        group_id: G.to_string(),
        name: "raid night".to_string(),
        roster: vec![member('a'), member('b'), member('c')],
        epoch: 0,
        created_at: 5,
        origin_peer: None,
        favourite: false,
    }
}

#[test]
fn a_group_is_stored_listed_updated_and_deleted() {
    let conn = fixture::conn();
    insert(&conn, OWNER, &group()).unwrap();
    assert!(insert(&conn, OWNER, &group()).is_err(), "held once");
    assert_eq!(get(&conn, OWNER, G).unwrap(), Some(group()));
    assert_eq!(list(&conn, OWNER).unwrap(), vec![group()]);
    assert_eq!(
        call_roster(&conn, OWNER, G, 0).unwrap(),
        rekindle_types::group_dm::GroupCallRoster::Held(group().roster)
    );
    let roster = vec![member('a'), member('b')];
    assert!(update_roster_epoch(&conn, OWNER, G, &roster, 1).unwrap());
    let held = get(&conn, OWNER, G).unwrap().unwrap();
    assert_eq!((held.roster, held.epoch), (roster, 1));
    assert!(!update_roster_epoch(&conn, OWNER, "ff", &[], 1).unwrap());
    assert!(delete(&conn, OWNER, G).unwrap());
    assert_eq!(get(&conn, OWNER, G).unwrap(), None);
    assert!(!delete(&conn, OWNER, G).unwrap());
}

#[test]
fn a_rename_changes_the_name_once_and_only_a_held_group() {
    let conn = fixture::conn();
    insert(&conn, OWNER, &group()).unwrap();
    assert!(set_name(&conn, OWNER, G, "raid night II").unwrap());
    assert_eq!(get(&conn, OWNER, G).unwrap().unwrap().name, "raid night II");
    assert!(
        !set_name(&conn, OWNER, G, "raid night II").unwrap(),
        "unchanged"
    );
    assert!(!set_name(&conn, OWNER, "ff", "x").unwrap(), "not held");
}

#[test]
fn a_corrupt_roster_or_id_is_refused() {
    let conn = fixture::conn();
    let mut bad = group();
    bad.group_id = "short".to_string();
    assert!(insert(&conn, OWNER, &bad).is_err());
    insert(&conn, OWNER, &group()).unwrap();
    conn.execute("UPDATE group_dms SET roster = '[1]'", [])
        .unwrap();
    assert!(get(&conn, OWNER, G).is_err(), "a roster entry is a member");
}

#[test]
fn chains_are_kept_by_member_and_go_with_the_group() {
    let conn = fixture::conn();
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    assert!(
        put_chain(&conn, OWNER, G, &a, "VLD0:x", S).is_err(),
        "no such group"
    );
    insert(&conn, OWNER, &group()).unwrap();
    put_chain(&conn, OWNER, G, &a, "VLD0:x", S).unwrap();
    put_chain(&conn, OWNER, G, &a, "VLD0:y", S).unwrap();
    put_chain(&conn, OWNER, G, &b, "VLD0:z", S).unwrap();
    assert_eq!(
        chains(&conn, OWNER, G).unwrap(),
        vec![(a.clone(), "VLD0:y".into()), (b.clone(), "VLD0:z".into())]
    );
    assert_eq!(delete_chain(&conn, OWNER, G, &a).unwrap(), 1);
    delete(&conn, OWNER, G).unwrap();
    assert_eq!(chains(&conn, OWNER, G).unwrap().len(), 0, "cascade");
}

/// The cursor on a member belongs to the record it reads: a new chain
/// (a member added again after their removal deleted the row, or a
/// replaced announcement) is read from its start; the same record again
/// keeps it (the #113 rejoin defect).
#[test]
fn a_changed_chain_resets_the_cursor_on_its_member_and_the_same_one_keeps_it() {
    use crate::repo::stream_cursors;
    let conn = fixture::conn();
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    insert(&conn, OWNER, &group()).unwrap();
    assert!(put_chain(&conn, OWNER, G, &a, "VLD0:x", S).unwrap());
    stream_cursors::advance(&conn, OWNER, S, &a, 1, 1).unwrap();
    stream_cursors::advance(&conn, OWNER, S, &a, 2, 1).unwrap();
    stream_cursors::step(&conn, OWNER, S, &a, 5, 1).unwrap();
    stream_cursors::advance(&conn, OWNER, S, &b, 1, 1).unwrap();
    assert!(!put_chain(&conn, OWNER, G, &a, "VLD0:x", S).unwrap());
    assert_eq!(
        stream_cursors::get(&conn, OWNER, S, &a).unwrap(),
        2,
        "same record"
    );

    assert!(put_chain(&conn, OWNER, G, &a, "VLD0:y", S).unwrap());
    assert_eq!(
        stream_cursors::get(&conn, OWNER, S, &a).unwrap(),
        0,
        "a new chain"
    );
    let applied: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stream_applied WHERE owner_key = ?1 AND stream = ?2 AND writer = ?3",
            params![OWNER, S, a],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(applied, 0, "the seqs past its gaps go with it");
    assert_eq!(
        stream_cursors::get(&conn, OWNER, S, &b).unwrap(),
        1,
        "another member's stays"
    );

    stream_cursors::advance(&conn, OWNER, S, &a, 3, 1).unwrap();
    delete_chain(&conn, OWNER, G, &a).unwrap();
    assert!(put_chain(&conn, OWNER, G, &a, "VLD0:z", S).unwrap());
    assert_eq!(
        stream_cursors::get(&conn, OWNER, S, &a).unwrap(),
        0,
        "added again after the removal: none held is a change"
    );
}

/// A reset cursor reads a chain again from its start; an entry already
/// stored comes back under the same author and message id and is not
/// stored (or shown, or counted unread) twice: the group sink publishes
/// only an inserted row.
#[test]
fn an_entry_read_again_after_a_reset_is_not_stored_twice() {
    use crate::repo::messages::NewDm;
    use rekindle_types::message::{ConversationType, SendState};
    let conn = fixture::conn();
    let a = "a".repeat(64);
    insert(&conn, OWNER, &group()).unwrap();
    put_chain(&conn, OWNER, G, &a, "VLD0:x", S).unwrap();
    let dm = NewDm {
        owner_key: OWNER,
        peer_key: G,
        conversation_type: ConversationType::GroupDm,
        sender_key: &a,
        body: "hello",
        time: rekindle_types::hybrid_time::HybridTime::unordered(10),
        message_id: "m-1",
        reply_to: None,
        send_state: SendState::Delivered,
        stream_place: Some(rekindle_types::epoch::StreamPlace {
            epoch: rekindle_types::epoch::Epoch::restored(1),
            seq: 1,
        }),
        expire_seconds: 0,
        expire_at: None,
    };
    let (first, _) = crate::repo::received_dm::insert_received(&conn, &dm).unwrap();
    assert!(first.inserted);
    assert!(put_chain(&conn, OWNER, G, &a, "VLD0:y", S).unwrap());
    let (again, _) = crate::repo::received_dm::insert_received(&conn, &dm).unwrap();
    assert!(!again.inserted, "the same author and message id");
    assert_eq!(again.id, first.id);
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE owner_key = ?1 AND sender_key = ?2",
            params![OWNER, a],
            |r| r.get(0),
        )
        .unwrap();
    let group = rekindle_types::subscription_events::ConversationRef::group(G);
    let unread = crate::repo::read_positions::unread(&conn, OWNER, &group).unwrap();
    assert_eq!((rows, unread.direct), (1, 1), "one row, unread once");
}

#[test]
fn sender_keys_are_kept_by_member_and_epoch() {
    let conn = fixture::conn();
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    assert!(
        put_sender_key(&conn, OWNER, G, &a, 0, &[1; 32]).is_err(),
        "no such group"
    );
    insert(&conn, OWNER, &group()).unwrap();
    put_sender_key(&conn, OWNER, G, &a, 0, &[1; 32]).unwrap();
    put_sender_key(&conn, OWNER, G, &a, 1, &[2; 32]).unwrap();
    put_sender_key(&conn, OWNER, G, &b, 0, &[3; 32]).unwrap();
    assert_eq!(sender_key(&conn, OWNER, G, &a, 0).unwrap(), Some([1; 32]));
    assert_eq!(sender_key(&conn, OWNER, G, &a, 2).unwrap(), None);
    assert_eq!(
        latest_sender_key(&conn, OWNER, G, &a).unwrap(),
        Some((1, [2; 32]))
    );
    assert_eq!(delete_member_keys(&conn, OWNER, G, &a).unwrap(), 2);
    assert_eq!(latest_sender_key(&conn, OWNER, G, &a).unwrap(), None);
    assert!(conn
        .execute(
            "INSERT INTO group_dm_sender_keys VALUES (?1, ?2, ?3, 5, x'00')",
            params![OWNER, G, b],
        )
        .is_err());
    delete(&conn, OWNER, G).unwrap();
    assert_eq!(
        latest_sender_key(&conn, OWNER, G, &b).unwrap(),
        None,
        "cascade"
    );
}

#[test]
fn the_attached_room_is_the_latest_created_from_that_chat() {
    let conn = fixture::conn();
    let peer = "b".repeat(64);
    assert_eq!(attached(&conn, OWNER, &peer).unwrap(), None);
    let mut older = group();
    older.created_at = 1;
    insert(&conn, OWNER, &older).unwrap();
    assert!(set_origin_peer(&conn, OWNER, G, &peer).unwrap());
    let mut newer = group();
    newer.group_id = "f".repeat(32);
    newer.created_at = 2;
    newer.origin_peer = Some(peer.clone());
    insert(&conn, OWNER, &newer).unwrap();
    assert_eq!(attached(&conn, OWNER, &peer).unwrap(), Some("f".repeat(32)));
    assert_eq!(
        get(&conn, OWNER, G).unwrap().unwrap().origin_peer,
        Some(peer)
    );
    assert!(!set_origin_peer(&conn, OWNER, &"e".repeat(32), &"c".repeat(64)).unwrap());
}
