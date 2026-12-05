//! Peer confirmation of a membership. The provisional membership row
//! already holds the slot and member record so it can recover after a
//! restart. The receipt identifies which member record a peer admitted.

use rusqlite::{params, Connection};

use crate::repo::outbox;

/// Whether a peer confirmed the current membership of `community`.
///
/// # Errors
/// The query failed.
pub fn confirmed(conn: &Connection, owner: &str, community: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM communities c JOIN received r
         ON r.owner_key = c.owner_key AND r.stream = 'bootstrap:' || c.id
         AND r.client_id = c.my_member_record
         WHERE c.owner_key = ?1 AND c.id = ?2)",
        params![owner, community],
        |row| row.get(0),
    )
}

/// Confirm the membership and remove its bootstrap retry in one
/// transaction. A reply for a replaced or ended membership changes nothing.
///
/// # Errors
/// The transaction failed.
pub fn confirm(
    conn: &mut Connection,
    owner: &str,
    community: &str,
    member_record: &str,
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    let current = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM communities WHERE owner_key = ?1 AND id = ?2
         AND my_member_record = ?3 AND departing = 0 AND removed_by_name IS NULL)",
        params![owner, community, member_record],
        |row| row.get::<_, bool>(0),
    )?;
    if current {
        let stream = format!("bootstrap:{community}");
        outbox::mark_received(&tx, owner, &stream, member_record)?;
        tx.execute(
            "DELETE FROM outbox WHERE owner_key = ?1 AND stream = ?2",
            params![owner, stream],
        )?;
    }
    tx.commit()
}
