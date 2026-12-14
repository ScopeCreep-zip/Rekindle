//! Inspect durable group ring state in integration tests.

use rusqlite::Connection;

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
