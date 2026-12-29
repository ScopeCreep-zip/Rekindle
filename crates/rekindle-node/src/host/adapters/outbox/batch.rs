//! Batch insertion of outbox rows with the local state they publish.

use std::sync::Arc;

use rekindle_db::repo::outbox as repo;
use rekindle_db::rusqlite::{self, Connection};
use rekindle_outbox::{NewOutboxRow, OutboxError, StateChange};
use rekindle_types::epoch::StreamPlace;
use rekindle_types::message::SendState;

use super::{new_row::new_row, storage, HostOutbox};

impl HostOutbox {
    /// Store `rows` in one transaction (all or none), publish each as
    /// `queued`; the caller wakes the engine (review RV4 M3). Returns each
    /// row's place, `None` on a stream whose numbers never leave this device.
    ///
    /// # Errors
    /// The storage failed; nothing was stored.
    pub(super) async fn insert_all(
        &self,
        rows: Vec<(NewOutboxRow, Option<String>)>,
        additional_writes: impl FnOnce(&Connection, &str) -> rusqlite::Result<()> + Send + 'static,
    ) -> Result<Vec<Option<StreamPlace>>, OutboxError> {
        let (db, owner) = self.db()?;
        let changes = self.changes.clone();
        let clock = Arc::clone(&self.clock);
        db.call(move |conn| {
            let new = rows
                .iter()
                .map(|(row, dep)| new_row(conn, &clock, &owner, row, dep.as_deref()))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let seqs = repo::enqueue_all(conn, &new, |tx| additional_writes(tx, &owner))?;
            let mut places = Vec::with_capacity(seqs.len());
            for ((row, _), stream_seq) in rows.into_iter().zip(seqs) {
                let epoch = repo::stream_epoch(conn, &owner, &row.stream)?;
                places.push(epoch.and_then(|epoch| {
                    let seq = u64::try_from(stream_seq).ok()?;
                    Some(StreamPlace { epoch, seq })
                }));
                let _ = changes.send(StateChange {
                    stream: row.stream,
                    stream_seq,
                    client_id: row.client_id,
                    kind: row.kind,
                    state: SendState::Queued,
                    wedge_reason: None,
                    retry: None,
                });
            }
            Ok(places)
        })
        .await
        .map_err(|e| storage(&e))
    }
}
