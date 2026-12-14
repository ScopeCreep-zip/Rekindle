//! Inspect durable group ring state in integration tests.

use rusqlite::Connection;

/// Count signaling stream cursors held for an owner.
///
/// # Errors
/// The cursor count could not be read.
pub fn count_cursors(conn: &Connection, owner: &str) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT COUNT(*) FROM outbox_streams WHERE owner_key = ?1 AND stream LIKE 'signaling:%'",
        [owner],
        |row| row.get(0),
    )
}

/// Reject a second cancel insert after the first one has written.
///
/// # Errors
/// The fault trigger could not be installed.
pub fn reject_second_cancel(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TEMP TRIGGER reject_second_cancel BEFORE INSERT ON outbox
         WHEN NEW.client_id LIKE 'ring:cancel:%'
          AND EXISTS (SELECT 1 FROM outbox WHERE client_id LIKE 'ring:cancel:%')
         BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
    )
}

/// Remove the injected failure.
///
/// # Errors
/// The fault trigger could not be removed.
pub fn clear_cancel_rejection(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("DROP TRIGGER reject_second_cancel")
}

/// Make the block list unreadable on this test connection.
/// # Errors
/// The fault could not be installed.
pub fn make_block_list_unreadable(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("CREATE TEMP TABLE blocked_users (broken INTEGER)")
}

/// Count stored suppressed legs for this call, including expired rows.
/// # Errors
/// The count could not be read.
pub fn count_suppressed(conn: &Connection, owner: &str, call: &str) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT COUNT(*) FROM group_ring_suppressed WHERE owner_key = ?1 AND call_id = ?2",
        [owner, call],
        |row| row.get(0),
    )
}

/// Count authenticated ring offers waiting for the Host to apply them.
/// # Errors
/// The count could not be read.
pub fn count_unprocessed_offers(
    conn: &Connection,
    owner: &str,
    peer: &str,
    kind: u16,
) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT COUNT(*) FROM unprocessed WHERE owner_key = ?1 AND peer_identity = ?2 AND type_id = ?3",
        rusqlite::params![owner, peer, kind],
        |row| row.get(0),
    )
}

/// Fault the durable presentation update on the test connection.
///
/// # Errors
/// The fault could not be installed.
pub fn reject_presentation(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TEMP TRIGGER reject_ring_presentation
         BEFORE UPDATE OF presented ON group_ring_replay
         BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
    )
}

/// Restore presentation writes on the test connection.
///
/// # Errors
/// The fault could not be removed.
pub fn restore_presentation(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("DROP TRIGGER reject_ring_presentation")
}

/// Read the durable presentation mark for a test call.
///
/// # Errors
/// The claim could not be read.
pub fn is_presented(conn: &Connection, owner: &str, call: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT presented FROM group_ring_replay WHERE owner_key = ?1 AND call_id = ?2",
        [owner, call],
        |row| row.get(0),
    )
}
