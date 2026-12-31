//! `workspaces`: the user's sessions, each with the last good copy before the
//! current one. The state is stored as JSON; its type is the caller's
//! (`rekindle_workspace::workspace::Workspace`), and what does not read back
//! as one is damaged.

use rusqlite::{params, Connection, OptionalExtension as _};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::chain_entries::sql_seq;

const CURRENT: i64 = 0;
const PREVIOUS: i64 = 1;

/// A session to store.
#[derive(Debug, Clone, Copy)]
pub struct NewCopy<'a, T> {
    pub session_id: &'a str,
    pub revision: u64,
    pub state: &'a T,
    /// When it was deleted (ms), while it can still be opened again.
    pub closed_at: Option<u64>,
}

/// A session as it was read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded<T> {
    pub state: T,
    /// The current copy was damaged, and this is the one before it.
    pub recovered: bool,
}

/// A stored session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored<T> {
    pub session_id: String,
    /// `None` when neither copy can be read.
    pub loaded: Option<Loaded<T>>,
    /// When it was deleted (ms), while it can still be opened again.
    pub closed_at: Option<u64>,
}

/// Store `new` as the current copy of its session. The one it replaces is
/// kept as the one before, unless it is damaged: a good copy is never lost to
/// a bad one. All or nothing.
///
/// # Errors
/// The state cannot be written as JSON, or a write failed.
pub fn save<T: Serialize + DeserializeOwned>(
    conn: &Connection,
    owner_key: &str,
    new: &NewCopy<'_, T>,
    now_ms: u64,
) -> rusqlite::Result<()> {
    let json = serde_json::to_string(new.state)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    let now = sql_seq(now_ms)?;
    let tx = conn.unchecked_transaction()?;
    let current = copy_of::<T>(&tx, owner_key, new.session_id, CURRENT)?;
    let created_at = current.as_ref().map_or(now, |copy| copy.created_at);
    if current.is_some_and(|copy| copy.state.is_some()) {
        tx.execute(
            "DELETE FROM workspaces WHERE owner_key = ?1 AND session_id = ?2 AND generation = ?3",
            params![owner_key, new.session_id, PREVIOUS],
        )?;
        tx.execute(
            "UPDATE workspaces SET generation = ?3 \
             WHERE owner_key = ?1 AND session_id = ?2 AND generation = ?4",
            params![owner_key, new.session_id, PREVIOUS, CURRENT],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO workspaces (owner_key, session_id, generation, revision, \
         state_json, created_at, saved_at, closed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            owner_key,
            new.session_id,
            CURRENT,
            sql_seq(new.revision)?,
            json,
            created_at,
            now,
            new.closed_at.map(sql_seq).transpose()?
        ],
    )?;
    tx.commit()
}

struct Copy<T> {
    state: Option<T>,
    created_at: i64,
}

fn copy_of<T: DeserializeOwned>(
    conn: &Connection,
    owner_key: &str,
    session_id: &str,
    generation: i64,
) -> rusqlite::Result<Option<Copy<T>>> {
    conn.prepare_cached(
        "SELECT state_json, created_at FROM workspaces \
         WHERE owner_key = ?1 AND session_id = ?2 AND generation = ?3",
    )?
    .query_row(params![owner_key, session_id, generation], |row| {
        let json: String = row.get(0)?;
        Ok(Copy {
            state: serde_json::from_str(&json).ok(),
            created_at: row.get(1)?,
        })
    })
    .optional()
}

/// Every stored session, oldest first, the deleted ones among them.
///
/// # Errors
/// A query failed.
pub fn all<T: DeserializeOwned>(
    conn: &Connection,
    owner_key: &str,
) -> rusqlite::Result<Vec<Stored<T>>> {
    let named = conn
        .prepare(
            "SELECT session_id, closed_at FROM workspaces \
             WHERE owner_key = ?1 AND generation = ?2 ORDER BY created_at, session_id",
        )?
        .query_map(params![owner_key, CURRENT], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?.map(i64::cast_unsigned),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    named
        .into_iter()
        .map(|(session_id, closed_at)| {
            let read = |generation| -> rusqlite::Result<Option<T>> {
                Ok(copy_of(conn, owner_key, &session_id, generation)?.and_then(|copy| copy.state))
            };
            let loaded = match read(CURRENT)? {
                Some(state) => Some(Loaded {
                    state,
                    recovered: false,
                }),
                None => read(PREVIOUS)?.map(|state| Loaded {
                    state,
                    recovered: true,
                }),
            };
            Ok(Stored {
                session_id,
                loaded,
                closed_at,
            })
        })
        .collect()
}

/// Forget `session_id`, both copies.
///
/// # Errors
/// The write failed.
pub fn remove(conn: &Connection, owner_key: &str, session_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM workspaces WHERE owner_key = ?1 AND session_id = ?2",
        params![owner_key, session_id],
    )?;
    Ok(())
}

/// Forget the sessions deleted before `before_ms`. Only the current copy says
/// whether a session is deleted: the one before it is older than a reopening.
///
/// # Errors
/// The write failed.
pub fn forget_closed(conn: &Connection, owner_key: &str, before_ms: u64) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM workspaces WHERE owner_key = ?1 AND session_id IN ( \
           SELECT session_id FROM workspaces \
           WHERE owner_key = ?1 AND generation = ?2 AND closed_at < ?3)",
        params![owner_key, CURRENT, sql_seq(before_ms)?],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "workspaces_tests.rs"]
mod tests;
