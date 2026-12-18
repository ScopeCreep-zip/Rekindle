//! A row whose hint never left (defect 175), as the store keeps it.

use rekindle_db::repo::outbox as repo;
use rekindle_outbox::OutboxError;

use super::{storage, HostOutbox};

/// [`rekindle_outbox::OutboxDeps::mark_hint_waiting`] over the store.
pub(super) async fn mark(
    outbox: &HostOutbox,
    client_id: &str,
    waiting: bool,
) -> Result<(), OutboxError> {
    let (db, owner) = outbox.db()?;
    let id = client_id.to_owned();
    db.call(move |c| repo::mark_hint_waiting(c, &owner, &id, waiting))
        .await
        .map(drop)
        .map_err(|e| storage(&e))
}

/// [`rekindle_outbox::OutboxDeps::bring_hint_forward`] over the store.
pub(super) async fn bring_forward(
    outbox: &HostOutbox,
    stream: &str,
    now: i64,
) -> Result<usize, OutboxError> {
    let (db, owner) = outbox.db()?;
    let stream = stream.to_owned();
    db.call(move |c| repo::bring_hint_forward(c, &owner, &stream, now))
        .await
        .map_err(|e| storage(&e))
}
