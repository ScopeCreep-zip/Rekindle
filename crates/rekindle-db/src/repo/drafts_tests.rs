use super::*;
use crate::repo::fixture::{self, OWNER};

fn dm() -> ConversationRef {
    ConversationRef::dm("f")
}

fn thread(community: &str) -> ConversationRef {
    ConversationRef::thread(community, "t")
}

fn text(text: &str) -> Draft {
    Draft {
        text: text.into(),
        caret: 1,
        reply_to: None,
    }
}

/// Save `body`, which must be stored; the draft it leaves.
fn put_text(
    conn: &Connection,
    conversation: &ConversationRef,
    body: &str,
    now: u64,
) -> StoredDraft {
    let from = load(conn, OWNER, conversation).unwrap().revision;
    let saved = save(conn, OWNER, conversation, from, &text(body), now).unwrap();
    assert_eq!(saved, DraftSaved::At(from + 1));
    load(conn, OWNER, conversation).unwrap()
}

fn body(conn: &Connection, conversation: &ConversationRef) -> String {
    load(conn, OWNER, conversation).unwrap().draft.text
}

#[test]
fn a_save_from_an_older_copy_is_refused_and_told_what_is_there() {
    let conn = fixture::conn();
    let held = put_text(&conn, &dm(), "from the laptop", 5);
    let desk = save(&conn, OWNER, &dm(), 0, &text("from the desk"), 6).unwrap();
    assert_eq!(desk, DraftSaved::Stale(held));
}

#[test]
fn a_draft_is_sent_once() {
    let conn = fixture::conn();
    let sent = SentDraft {
        conversation: dm(),
        sent: put_text(&conn, &dm(), "hi", 5),
    };
    assert!(take(&conn, OWNER, &sent, 6).unwrap());
    assert_eq!(conversations(&conn, OWNER).unwrap(), Vec::new());
    assert!(!take(&conn, OWNER, &sent, 7).unwrap(), "a repeat");

    // Typed again after it, the same words are another draft.
    put_text(&conn, &dm(), "hi", 8);
    assert!(!take(&conn, OWNER, &sent, 9).unwrap());
    assert_eq!(body(&conn, &dm()), "hi");
}

/// Leaving a community is the user's own act. A friend who goes is not.
#[test]
fn only_leaving_a_community_takes_typed_text() {
    let conn = fixture::conn();
    for community in ["c", "d"] {
        fixture::community(&conn, community);
        put_text(&conn, &thread(community), community, 5);
    }
    put_text(&conn, &dm(), "hi", 6);
    conn.execute("DELETE FROM communities WHERE id = 'c'", [])
        .unwrap();
    let left = conversations(&conn, OWNER).unwrap();
    assert_eq!(left, [dm(), thread("d")], "the last saved first");
}

#[test]
fn a_friends_draft_follows_their_key() {
    let conn = fixture::conn();
    let moved = ConversationRef::dm("g");
    let before = SentDraft {
        conversation: moved.clone(),
        sent: put_text(&conn, &moved, "hi", 4),
    };
    assert!(take(&conn, OWNER, &before, 4).unwrap());
    put_text(&conn, &dm(), "hi", 5);
    rekey_peer(&conn, OWNER, "f", "g").unwrap();
    assert_eq!(body(&conn, &moved), "hi");
    assert!(!take(&conn, OWNER, &before, 6).unwrap(), "a repeat");

    put_text(&conn, &dm(), "to the old key", 6);
    rekey_peer(&conn, OWNER, "f", "g").unwrap();
    assert_eq!(body(&conn, &moved), "hi");
    assert_eq!(body(&conn, &dm()), "to the old key");
}
