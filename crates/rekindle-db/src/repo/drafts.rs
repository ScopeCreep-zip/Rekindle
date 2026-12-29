//! `drafts`: the unsent text of each conversation, one for every terminal and
//! window that shows it. A cleared or sent draft leaves its row, empty, so that
//! its revision goes on: a repeated request names one that is past.

use rekindle_types::draft::{Draft, DraftSaved, SentDraft, StoredDraft};
use rekindle_types::message::ConversationType;
use rekindle_types::subscription_events::ConversationRef;
use rusqlite::{params, Connection, OptionalExtension as _};

use super::chain_entries::sql_seq;
use super::conversation_key::{conversation_in, Key};

/// The draft of `conversation`; an empty one at revision 0 when it never had
/// one.
///
/// # Errors
/// The query failed.
pub fn load(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
) -> rusqlite::Result<StoredDraft> {
    let key = Key::of(conversation);
    conn.prepare_cached(
        "SELECT body, caret, reply_to, revision FROM drafts WHERE owner_key = ?1 AND kind = ?2 \
         AND conversation_id = ?3 AND community_id IS ?4",
    )?
    .query_row(params![owner_key, key.kind, key.id, key.community], |row| {
        Ok(StoredDraft {
            draft: Draft {
                text: row.get(0)?,
                caret: row.get(1)?,
                reply_to: row.get(2)?,
            },
            revision: crate::row::get_u64(row, 3)?,
        })
    })
    .optional()
    .map(Option::unwrap_or_default)
}

/// The conversations that have unsent text, the last saved first.
///
/// # Errors
/// The query failed, or a row is malformed.
pub fn conversations(conn: &Connection, owner_key: &str) -> rusqlite::Result<Vec<ConversationRef>> {
    conn.prepare(
        "SELECT kind, conversation_id, community_id FROM drafts \
         WHERE owner_key = ?1 AND (body <> '' OR reply_to IS NOT NULL) \
         ORDER BY saved_at DESC, id",
    )?
    .query_map([owner_key], conversation_in)?
    .collect()
}

/// Store `draft`, made from the copy at revision `from`. A save made from
/// another copy than the one held writes nothing, so neither of two texts typed
/// at once is lost.
///
/// # Errors
/// A read or the write failed; nothing changed.
pub fn save(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
    from: u64,
    draft: &Draft,
    now_ms: u64,
) -> rusqlite::Result<DraftSaved> {
    let tx = conn.unchecked_transaction()?;
    let held = load(&tx, owner_key, conversation)?;
    if held.revision != from {
        return Ok(DraftSaved::Stale(held));
    }
    if held.draft == *draft {
        return Ok(DraftSaved::At(from));
    }
    let revision = put(&tx, owner_key, conversation, from, draft, now_ms)?;
    tx.commit()?;
    Ok(DraftSaved::At(revision))
}

/// Empty the draft of `conversation`, whose text `sent` becomes a message:
/// called in the transaction that queues it, so that the text is in one of the
/// two and never in both. The draft's revision is then one higher. `false` when
/// the draft held is not the one sent: it was sent, cleared or changed before,
/// and the transaction must not go on.
///
/// # Errors
/// A read or the write failed.
pub fn take(
    tx: &Connection,
    owner_key: &str,
    SentDraft { conversation, sent }: &SentDraft,
    now_ms: u64,
) -> rusqlite::Result<bool> {
    let held = load(tx, owner_key, conversation)?;
    if held.revision != sent.revision || !held.draft.says_the_same(&sent.draft) {
        return Ok(false);
    }
    put(
        tx,
        owner_key,
        conversation,
        sent.revision,
        &Draft::default(),
        now_ms,
    )?;
    Ok(true)
}

/// Replace the draft at `from` with `draft`; its revision.
fn put(
    tx: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
    from: u64,
    draft: &Draft,
    now_ms: u64,
) -> rusqlite::Result<u64> {
    let key = Key::of(conversation);
    let revision = from.saturating_add(1);
    tx.execute(
        "DELETE FROM drafts WHERE owner_key = ?1 AND kind = ?2 \
         AND conversation_id = ?3 AND community_id IS ?4",
        params![owner_key, key.kind, key.id, key.community],
    )?;
    tx.execute(
        "INSERT INTO drafts (owner_key, kind, conversation_id, community_id, revision, \
         body, caret, reply_to, saved_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            owner_key,
            key.kind,
            key.id,
            key.community,
            sql_seq(revision)?,
            draft.text,
            draft.caret,
            draft.reply_to,
            sql_seq(now_ms)?
        ],
    )?;
    Ok(revision)
}

/// A friend's draft goes on under their new key. One already typed to the new
/// key stays, and so does the old one: neither text is lost, and the friend's
/// rotation never fails for a draft.
///
/// # Errors
/// The write failed.
pub fn rekey_peer(conn: &Connection, owner: &str, old: &str, new: &str) -> rusqlite::Result<()> {
    let kind = ConversationType::Dm.as_str();
    // The draft goes on past every revision the new key had.
    conn.execute(
        "UPDATE drafts SET revision = MAX(revision, COALESCE((SELECT held.revision \
         FROM drafts held WHERE held.owner_key = ?1 AND held.kind = ?4 \
         AND held.conversation_id = ?3), 0)) \
         WHERE owner_key = ?1 AND kind = ?4 AND conversation_id = ?2",
        params![owner, old, new, kind],
    )?;
    // An empty row under the new key holds no text to keep.
    conn.execute(
        "DELETE FROM drafts WHERE owner_key = ?1 AND kind = ?3 AND conversation_id = ?2 \
         AND body = '' AND reply_to IS NULL",
        params![owner, new, kind],
    )?;
    conn.execute(
        "UPDATE drafts SET conversation_id = ?3 \
         WHERE owner_key = ?1 AND kind = ?4 AND conversation_id = ?2 \
         AND NOT EXISTS (SELECT 1 FROM drafts held WHERE held.owner_key = ?1 \
                         AND held.kind = ?4 AND held.conversation_id = ?3)",
        params![owner, old, new, kind],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "drafts_tests.rs"]
mod tests;
