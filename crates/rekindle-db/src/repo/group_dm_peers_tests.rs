use rusqlite::params;

use super::*;
use crate::repo::fixture::{self, OWNER};

fn befriend(conn: &Connection, peer: &str) {
    conn.execute(
        "INSERT INTO friends (owner_key, public_key, added_at, friendship_state) \
         VALUES (?1, ?2, 0, 'pending_out')",
        params![OWNER, peer],
    )
    .unwrap();
}

#[test]
fn a_group_peer_is_marked_once_and_a_friend_never() {
    let conn = fixture::conn();
    let (bea, cat) = ("b".repeat(64), "c".repeat(64));
    mark(&conn, OWNER, &bea).unwrap();
    mark(&conn, OWNER, &bea).unwrap();
    befriend(&conn, &cat);
    mark(&conn, OWNER, &cat).unwrap();
    assert_eq!(
        all(&conn, OWNER).unwrap(),
        vec![bea],
        "a friend is never marked"
    );
}

#[test]
fn befriending_a_marked_peer_deletes_the_mark() {
    let conn = fixture::conn();
    let bea = "b".repeat(64);
    mark(&conn, OWNER, &bea).unwrap();
    befriend(&conn, &bea);
    conn.execute(
        "DELETE FROM friends WHERE owner_key = ?1 AND public_key = ?2",
        params![OWNER, bea],
    )
    .unwrap();
    assert!(
        all(&conn, OWNER).unwrap().is_empty(),
        "who was a friend stays unmarked after the friendship ends"
    );
}
