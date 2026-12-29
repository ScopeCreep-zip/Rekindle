//! `Db`: the handle every query goes through.

use std::sync::{atomic::AtomicBool, Arc};

use crate::session_permits::SessionPermits;

use rekindle_asql::Connection;

/// A database handle: the connection's background thread, plus a liveness
/// token whose count says how many clones are still held (plan C6 checks
/// it before closing at logout). Cheap to clone.
#[derive(Clone)]
pub struct Db {
    conn: Connection,
    live: Arc<()>,
    pub(crate) session_permits: Arc<SessionPermits>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db")
            .field("handles", &self.handles())
            .finish_non_exhaustive()
    }
}

impl From<Connection> for Db {
    fn from(conn: Connection) -> Self {
        Self {
            conn,
            live: Arc::new(()),
            session_permits: Arc::default(),
        }
    }
}

/// After a call on the database thread: when its outermost commit erased
/// key material, queue the WAL truncation behind the calls already
/// waiting, never inside the call that erased (`crate::erase`, I14).
fn after_erase(queue: &Connection, conn: &rusqlite::Connection) {
    if crate::erase::take_committed(conn)
        && queue
            .call_detached(|conn| crate::erase::truncate_wal(conn))
            .is_err()
    {
        tracing::debug!("database closing; its close checkpoints the erased frames");
    }
}

impl Db {
    /// Run `function` on the database thread and return its result.
    ///
    /// # Errors
    /// The connection is closed, or `function` failed.
    pub async fn call<F, R>(&self, function: F) -> rekindle_asql::Result<R>
    where
        F: FnOnce(&mut rusqlite::Connection) -> Result<R, rusqlite::Error> + 'static + Send,
        R: Send + 'static,
    {
        let after = self.conn.clone();
        self.conn
            .call(move |conn| {
                let result = function(conn);
                after_erase(&after, conn);
                result
            })
            .await
    }

    /// Queue `function` on the database thread without waiting for it; it
    /// runs in order with every other call.
    ///
    /// # Errors
    /// The connection is closed.
    pub fn call_detached<F>(&self, function: F) -> rekindle_asql::Result<()>
    where
        F: FnOnce(&mut rusqlite::Connection) + Send + 'static,
    {
        let after = self.conn.clone();
        self.conn.call_detached(move |conn| {
            function(conn);
            after_erase(&after, conn);
        })
    }

    /// Fire-and-forget write: queued in order, a failure is logged.
    pub fn fire<F>(&self, context: &'static str, function: F)
    where
        F: FnOnce(&mut rusqlite::Connection) -> Result<(), rusqlite::Error> + Send + 'static,
    {
        let after = self.conn.clone();
        let queued = self.conn.call_detached(move |conn| {
            if let Err(e) = function(conn) {
                tracing::warn!(context, error = %e, "fire-and-forget DB operation failed");
            }
            after_erase(&after, conn);
        });
        if queued.is_err() {
            tracing::warn!(
                context,
                "fire-and-forget DB operation dropped: database closed"
            );
        }
    }

    /// Associate a pending dispatch with the peer's current session.
    pub fn bind_session_dispatch(&self, peer: &str, permit: &Arc<AtomicBool>) {
        self.session_permits.register(peer, permit);
    }

    /// Check dispatch permission at the serialization point for binding changes.
    #[must_use]
    pub fn session_dispatch_allowed(&self, permit: &AtomicBool) -> bool {
        self.session_permits.allowed(permit)
    }

    /// Consume a dispatch permit only if its binding is still current.
    #[must_use]
    pub fn complete_session_dispatch(&self, permit: &AtomicBool) -> bool {
        self.session_permits.complete(permit)
    }

    /// Move a friend's identity and revoke dispatches for their old binding.
    ///
    /// # Errors
    /// The identity move could not be committed.
    pub async fn rotate_friend_identity(
        &self,
        owner: [u8; 32],
        old: [u8; 32],
        new: [u8; 32],
        now: i64,
    ) -> rekindle_asql::Result<bool> {
        let permits = Arc::clone(&self.session_permits);
        self.call(move |conn| {
            permits.change(&crate::repo::identity_text(&old), |_| {
                let moved = crate::repo::peer_rekey::rotate_peer(conn, &owner, &old, &new, now)?;
                Ok((moved, moved))
            })
        })
        .await
    }

    /// Encrypt the open database at `path` again, under `to`, because the key
    /// it hangs on was replaced. It runs in order with every other call, and
    /// is believed only once a second connection has read the file under
    /// `to`.
    ///
    /// # Errors
    /// The rekey failed or the file does not read under `to`: the caller
    /// stops using this database, and [`crate::open_rekeying`] finishes the
    /// change at the next open.
    pub async fn rekey(
        &self,
        path: &std::path::Path,
        to: zeroize::Zeroizing<[u8; 32]>,
    ) -> Result<(), crate::DbError> {
        // Done before, and stopped after it: nothing to do twice.
        if crate::open::reads_under(path, &to).is_ok() {
            return Ok(());
        }
        let key = to.clone();
        self.call(move |conn| crate::open::encrypt_pages(conn, &key))
            .await
            .map_err(|e| crate::DbError::Closed(e.to_string()))?;
        crate::open::reads_under(path, &to)
    }

    /// Close the connection: queued calls finish, later calls on any other
    /// handle fail with `ConnectionClosed`.
    ///
    /// # Errors
    /// SQLite refused to close.
    pub async fn close(self) -> rekindle_asql::Result<()> {
        self.conn.close().await
    }

    /// How many handles to this database are alive, this one included.
    #[must_use]
    pub fn handles(&self) -> usize {
        Arc::strong_count(&self.live)
    }
}
