//! The prekey bookkeeping about peers (plan E2.4): the slots of their
//! records we initiated from (B2's `prekey_slots_used`), and the
//! `PreKeyRejected` notices we sent them (B5's `prekey_rejections`).

use rekindle_crypto::signal::prekey_record::{UsedIds, REJECTIONS_PER_WINDOW, REJECTION_WINDOW_MS};
use rusqlite::{params, Connection};

use crate::ratchet::{in_transaction, PeerAddress, RatchetError};
use crate::repo::identity_text;
use crate::Db;

/// Record that we initiated to `peer` from its slot `opk_id` (B2), inside
/// the initiate's transaction: the pick never chooses it again until the
/// row is swept by age ([`sweep_used_slots`]).
pub(crate) fn insert_slot_used(
    conn: &Connection,
    owner: &[u8; 32],
    peer: &PeerAddress,
    opk_id: u32,
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO prekey_slots_used (owner_key, peer, device_id, opk_id, used_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            identity_text(owner),
            identity_text(&peer.identity),
            peer.device,
            opk_id,
            now_ms
        ],
    )?;
    Ok(())
}

/// The slots of `peer`'s record we have used: B2's `UsedIds`.
///
/// # Errors
/// The database failed.
pub async fn used_slots(
    db: &Db,
    owner: &[u8; 32],
    peer: &PeerAddress,
) -> Result<UsedIds, RatchetError> {
    let (owner, identity, device) = (
        identity_text(owner),
        identity_text(&peer.identity),
        peer.device.clone(),
    );
    Ok(db
        .call(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT opk_id FROM prekey_slots_used \
                 WHERE owner_key = ?1 AND peer = ?2 AND device_id = ?3",
            )?;
            let ids = stmt
                .query_map(params![owner, identity, device], |row| row.get(0))?
                .collect();
            ids
        })
        .await?)
}

/// Forget the used slots of `peer` recorded before `before_ms`; how many
/// went. B2 reads one slot of a peer's record, not its whole listing
/// (R1-8), so a row is swept by age: the caller passes its clock less
/// `OPK_STALE_MS`, the most a slot stays listed after it was minted.
///
/// # Errors
/// The database failed.
pub async fn sweep_used_slots(
    db: &Db,
    owner: &[u8; 32],
    peer: &PeerAddress,
    before_ms: i64,
) -> Result<usize, RatchetError> {
    let (owner, identity, device) = (
        identity_text(owner),
        identity_text(&peer.identity),
        peer.device.clone(),
    );
    Ok(db
        .call(move |conn| {
            conn.execute(
                "DELETE FROM prekey_slots_used \
                 WHERE owner_key = ?1 AND peer = ?2 AND device_id = ?3 AND used_at < ?4",
                params![owner, identity, device, before_ms],
            )
        })
        .await?)
}

/// Whether a `PreKeyRejected` may go (B5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionVerdict {
    /// Send it; it is recorded.
    Send,
    /// One already went for this base key.
    AlreadySent,
    /// The sender had [`REJECTIONS_PER_WINDOW`] in the last
    /// [`REJECTION_WINDOW_MS`].
    RateLimited,
}

/// B5's limits for a rejection of `sender`'s init with this base-key hash
/// (the hash the notice carries): one per base key and
/// [`REJECTIONS_PER_WINDOW`] per sender per window, repeats
/// ([`admit_repeat`]) counted. A [`RejectionVerdict::Send`]
/// is recorded in the same transaction, so two concurrent checks cannot
/// both send.
///
/// # Errors
/// The database failed.
pub async fn admit_rejection(
    db: &Db,
    owner: &[u8; 32],
    sender: &[u8; 32],
    base_key_hash: [u8; 32],
    now_ms: i64,
) -> Result<RejectionVerdict, RatchetError> {
    let (owner, sender) = (identity_text(owner), identity_text(sender));
    in_transaction(db, move |conn| {
        let seen: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM prekey_rejections \
             WHERE owner_key = ?1 AND base_key_hash = ?2)",
            params![owner, base_key_hash.as_slice()],
            |row| row.get(0),
        )?;
        if seen {
            return Ok(RejectionVerdict::AlreadySent);
        }
        if sent_in_window(conn, &owner, &sender, now_ms)? >= REJECTIONS_PER_WINDOW {
            return Ok(RejectionVerdict::RateLimited);
        }
        conn.execute(
            "INSERT INTO prekey_rejections (owner_key, sender, base_key_hash, sent_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![owner, sender, base_key_hash.as_slice(), now_ms],
        )?;
        Ok(RejectionVerdict::Send)
    })
    .await
}

/// B5 for a call carrying an init whose rejection already went
/// ([`RejectionVerdict::AlreadySent`]): the caller is waiting on this call,
/// so its reply carries the rejection again, within the sender's
/// [`REJECTIONS_PER_WINDOW`] per window. Whether it may; a repeat is
/// counted on the rejection's own row (no row is added) and moves it into
/// the window, so a member replaying one init by call gets at most the
/// limit, however old the first rejection.
///
/// # Errors
/// The database failed.
pub async fn admit_repeat(
    db: &Db,
    owner: &[u8; 32],
    sender: &[u8; 32],
    base_key_hash: [u8; 32],
    now_ms: i64,
) -> Result<bool, RatchetError> {
    let (owner, sender) = (identity_text(owner), identity_text(sender));
    in_transaction(db, move |conn| {
        let ours: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM prekey_rejections \
             WHERE owner_key = ?1 AND base_key_hash = ?2 AND sender = ?3)",
            params![owner, base_key_hash.as_slice(), sender],
            |row| row.get(0),
        )?;
        if !ours || sent_in_window(conn, &owner, &sender, now_ms)? >= REJECTIONS_PER_WINDOW {
            return Ok(false);
        }
        conn.execute(
            "UPDATE prekey_rejections SET repeats = repeats + 1, sent_at = ?3 \
             WHERE owner_key = ?1 AND base_key_hash = ?2",
            params![owner, base_key_hash.as_slice(), now_ms],
        )?;
        Ok(true)
    })
    .await
}

/// The rejections sent to `sender` in the window ending at `now_ms`, each
/// row's repeats counted.
fn sent_in_window(
    conn: &Connection,
    owner: &str,
    sender: &str,
    now_ms: i64,
) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT COALESCE(SUM(1 + repeats), 0) FROM prekey_rejections \
         WHERE owner_key = ?1 AND sender = ?2 AND sent_at > ?3",
        params![owner, sender, now_ms - REJECTION_WINDOW_MS],
        |row| row.get(0),
    )
}
